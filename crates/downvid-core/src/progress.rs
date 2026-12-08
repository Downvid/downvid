//! 解析 yt-dlp / aria2 的输出行，换算成进度事件。
//!
//! 对应 `app/internal/download/progress_line.go`、`aria2_progress.go`。
//!
//! # 三条不能动的性质
//!
//! 1. **字段顺序是契约**。`[dvp]` 行的 7 个字段由 `--progress-template` 决定，
//!    按下标取值。字段不足时**不要猜**——猜错的表现是进度条乱跳，比不动更难查。
//! 2. **切流判定要保守**。视频与音频是两条流，各自从 0% 开始。只看「回退」会把
//!    网络抖动（80% → 60%）误判成换流，进度条突然掉一半。
//! 3. **半行必须容忍**。管道的分块边界不保证与行对齐，一次读取可能拿到半行；
//!    调用方负责按行缓冲，这里只处理完整行。

use std::collections::BTreeMap;

use crate::download_args::{FILE_PREFIX, POSTPROCESS_PREFIX, PROGRESS_PREFIX, SUBS_PREFIX};

/// 进度模板的字段数。与 `PROGRESS_TEMPLATE` 一一对应。
const PROGRESS_FIELD_COUNT: usize = 7;

/// 上一次进度到过 30% 以上、这一次又落到 5% 以内，才算换了下一条流。
const STREAM_RESTART_FROM: f64 = 30.0;
const STREAM_RESTART_TO: f64 = 5.0;

/// 一条事件。
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// 下载进度。
    Progress {
        /// 当前流的百分比 0..100。
        percent: f64,
        /// 整次下载的百分比（按流数与流序号换算）。
        overall_percent: f64,
        stream_index: i64,
        stream_count: i64,
        total_bytes: i64,
        bytes_done: i64,
        /// 人类可读的总大小，例如「74.4 MB」。
        total_size: String,
        /// 人类可读的速度，例如「3.2 MB/s」。未知时为空。
        speed: String,
        /// 人类可读的剩余时间。未知时为空。
        eta: String,
        eta_sec: f64,
        speed_bps: f64,
    },
    /// 后处理（合并音视频 / 转音频）。
    Merging { message: MergingKind },
    /// 产物最终路径。
    File { path: String },
    /// 与进度无关的行。
    Ignored,
}

/// 后处理类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergingKind {
    AudioVideo,
    ExtractAudio,
}

impl MergingKind {
    pub fn message_zh(self) -> &'static str {
        match self {
            Self::AudioVideo => "正在合并音视频…",
            Self::ExtractAudio => "正在转换音频…",
        }
    }
}

/// 解析状态。跨行保留，因为换流判定依赖上一帧。
#[derive(Debug, Clone, Default)]
pub struct LineState {
    /// 预估的流数。0 表示调用方没给，按单流处理。
    pub streams: i64,
    stream_index: i64,
    last_percent: f64,
    has_last: bool,
    /// 是否已经看到过进度（用于区分「没开始就失败」）。
    pub started: bool,
}

impl LineState {
    pub fn new(streams: i64) -> Self {
        Self {
            streams: streams.max(1),
            ..Self::default()
        }
    }

    /// 百分比从高位回到接近 0 时切到下一条流。
    fn advance_stream(&mut self, percent: f64) {
        if self.has_last && self.last_percent >= STREAM_RESTART_FROM && percent <= STREAM_RESTART_TO
        {
            self.stream_index += 1;
            if self.streams > 0 && self.stream_index > self.streams - 1 {
                // 实际流数比预估多（例如回落到 bv*+ba）：以真实发生的为准，
                // 否则进度会被压死在错误的分母上
                self.streams = self.stream_index + 1;
            }
        }
        self.last_percent = percent;
        self.has_last = true;
    }

    /// 把「第几条流 + 该流百分比」换算成整次下载的百分比。
    fn overall(&self, percent: f64) -> f64 {
        let streams = self.streams.max(1);
        let index = self.stream_index.clamp(0, streams - 1);
        let value = (index as f64 + percent / 100.0) / streams as f64 * 100.0;
        if value > 99.9 && index < streams - 1 {
            // 还有流没下：绝不能显示 100%
            return 99.0;
        }
        value.clamp(0.0, 100.0)
    }
}

/// 解析数值字段：空 / `NA` / 非法一律 0。
fn num(raw: &str) -> f64 {
    match raw.trim() {
        "" | "NA" => 0.0,
        text => text
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or(0.0),
    }
}

/// 解析可能未知的数值：空 / `NA` / 非法一律 -1。
fn unknown_if_na(raw: &str) -> f64 {
    match raw.trim() {
        "" | "NA" => -1.0,
        text => text
            .parse::<f64>()
            .ok()
            .filter(|v| !v.is_nan())
            .unwrap_or(-1.0),
    }
}

/// 字节数 → 展示字符串。0 或负数返回空串（「0 KB」比不显示更糟）。
pub fn format_bytes(bytes: i64) -> String {
    if bytes <= 0 {
        return String::new();
    }
    if bytes >= 1 << 30 {
        format!("{} GB", fmt2(bytes as f64 / (1u64 << 30) as f64))
    } else if bytes >= 1 << 20 {
        format!("{} MB", fmt1(bytes as f64 / (1u64 << 20) as f64))
    } else {
        // 四舍五入而不是截断：999 字节应显示「1 KB」而不是「0 KB」
        format!("{} KB", (bytes as f64 / 1024.0).round() as i64)
    }
}

/// 秒数 → `mm:ss` / `h:mm:ss`。负数或非有限值返回空串。
pub fn format_eta(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return String::new();
    }
    let total = seconds.round() as i64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{:02}:{:02}", m, s)
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn fmt1(value: f64) -> String {
    format!("{:.1}", (value * 10.0).round() / 10.0)
}

fn fmt2(value: f64) -> String {
    format!("{:.2}", (value * 100.0).round() / 100.0)
}

/// 解析 `[dvp]done|total|estimate|speed|eta|fragIdx|fragCount`。
fn parse_progress(body: &str, state: &mut LineState) -> Event {
    let fields: Vec<&str> = body.split('|').collect();
    if fields.len() < PROGRESS_FIELD_COUNT {
        // 模板与解析不同步——不要猜
        return Event::Ignored;
    }

    let done = num(fields[0]);
    let mut total = num(fields[1]);
    if total == 0.0 {
        total = num(fields[2]);
    }
    let frag_index = num(fields[5]);
    let frag_count = num(fields[6]);
    let speed = unknown_if_na(fields[3]);

    let mut percent = if total > 0.0 {
        done / total * 100.0
    } else if frag_count > 0.0 {
        frag_index / frag_count * 100.0
    } else {
        0.0
    };
    if percent > 100.0 {
        percent = 100.0;
    }

    state.started = true;
    state.advance_stream(percent);

    let eta_sec = unknown_if_na(fields[4]);
    Event::Progress {
        percent,
        overall_percent: state.overall(percent),
        stream_index: state.stream_index,
        stream_count: state.streams.max(1),
        total_bytes: total as i64,
        bytes_done: done as i64,
        total_size: format_bytes(total as i64),
        speed: if speed > 0.0 {
            format!("{}/s", format_bytes(speed as i64))
        } else {
            String::new()
        },
        eta: if eta_sec >= 0.0 {
            format_eta(eta_sec)
        } else {
            String::new()
        },
        eta_sec,
        speed_bps: speed.max(-1.0),
    }
}

/// 解析 `[dvpp]processor|status`。
///
/// 只在 **started** 时发一次：后处理会刷很多行，每次都发会让界面闪。
fn parse_postprocess(body: &str) -> Event {
    let Some((processor, status)) = body.split_once('|') else {
        return Event::Ignored;
    };
    if status.trim() != "started" {
        return Event::Ignored;
    }
    let lower = processor.to_ascii_lowercase();
    if lower.contains("merger") {
        Event::Merging {
            message: MergingKind::AudioVideo,
        }
    } else if lower.contains("extractaudio") {
        Event::Merging {
            message: MergingKind::ExtractAudio,
        }
    } else {
        Event::Ignored
    }
}

/// 解析 `[dvsubs]{lang: {filepath: ...}}`。
///
/// 优先取用户要的语言。Go 版在没有匹配时**遍历 map**（顺序随机），
/// 多条字幕时选哪条不确定；这里用 `BTreeMap` 保证按语言码字典序取第一条——
/// 同一份输入永远得到同一个结果，对拍与复现才有意义。
fn parse_subs(body: &str, want: &[String]) -> Event {
    let Ok(subs) = serde_json::from_str::<BTreeMap<String, SubEntry>>(body) else {
        return Event::Ignored;
    };
    for lang in want {
        if let Some(entry) = subs.get(lang).filter(|e| !e.filepath.is_empty()) {
            return Event::File {
                path: resolve_path(&entry.filepath),
            };
        }
    }
    subs.values()
        .find(|entry| !entry.filepath.is_empty())
        .map(|entry| Event::File {
            path: resolve_path(&entry.filepath),
        })
        .unwrap_or(Event::Ignored)
}

#[derive(Debug, serde::Deserialize)]
struct SubEntry {
    #[serde(default)]
    filepath: String,
}

/// 相对路径转绝对路径（yt-dlp 的输出可能带相对路径）。
fn resolve_path(path: &str) -> String {
    let candidate = std::path::Path::new(path);
    if candidate.is_absolute() {
        return path.to_string();
    }
    std::env::current_dir()
        .map(|cwd| cwd.join(candidate).to_string_lossy().to_string())
        .unwrap_or_else(|_| path.to_string())
}

/// aria2 的一行进度。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Aria2Progress {
    pub downloaded: i64,
    pub total: i64,
    pub speed: i64,
}

/// 安全整数上限（TS 的 `Number.isSafeInteger`）。
///
/// aria2 的输出来自外部进程，被截断或错位的行可能解出天文数字。JS 侧超过
/// 2^53 会静默失真，两边都拒绝才一致。
const MAX_SAFE_INT: i64 = (1 << 53) - 1;

/// 从一行输出里解析 aria2 进度。
///
/// 格式由 `--human-readable=false --enable-color=false` 固定：
/// `[#abc123 1000/4000(25%) CN:8 DL:2000 ETA:1s]`，数字后的 `B` 可选。
pub fn parse_aria2_progress(line: &str) -> Option<Aria2Progress> {
    let line = line.trim_start_matches(['\r', '\n']);
    let start = line.find("[#")?;
    let rest = &line[start + 2..];
    // token 必须以 \w 开头
    let token_len = rest
        .char_indices()
        .take_while(|(_, c)| c.is_alphanumeric() || *c == '_')
        .map(|(i, c)| i + c.len_utf8())
        .last()?;
    if token_len == 0 {
        return None;
    }
    let after_token = rest[token_len..].trim_start();

    // downloaded/total(percent)
    let slash = after_token.find('/')?;
    let downloaded = parse_safe_int(after_token[..slash].trim_end_matches('B'))?;
    let tail = &after_token[slash + 1..];
    let paren = tail.find('(')?;
    let total = parse_safe_int(tail[..paren].trim_end_matches('B'))?;
    let close = tail.find(')')?;
    // 百分数必须在括号里且以 % 结尾
    if !tail[paren + 1..close].trim().ends_with('%') {
        return None;
    }
    let after_percent = &tail[close + 1..];

    // CN:8 是必需字段，用来确认这不是别的行
    let cn = after_percent.find("CN:")?;
    let after_cn = &after_percent[cn + 3..];
    let digits = after_cn.len()
        - after_cn
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    if digits == 0 {
        return None;
    }

    let dl = after_percent.find("DL:")?;
    let after_dl = &after_percent[dl + 3..];
    let dl_digits = after_dl
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(after_dl.len());
    if dl_digits == 0 {
        return None;
    }
    let speed = parse_safe_int(&after_dl[..dl_digits])?;

    // 必须有收尾的 `]`：没有它说明这是被截断的半行，
    // 数字虽然能解析出来但不可信（Go 的正则以 `[^\]]*\]` 结尾，同样拒绝）
    if !after_dl[dl_digits..].contains(']') {
        return None;
    }

    // 已下载 > 总大小：aria2 在部分场景会输出 125%，不是可用进度
    if downloaded > total {
        return None;
    }
    Some(Aria2Progress {
        downloaded,
        total,
        speed,
    })
}

/// 只接受纯数字且在安全整数范围内。
fn parse_safe_int(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut value: i64 = 0;
    for byte in text.bytes() {
        let digit = i64::from(byte - b'0');
        if value > (MAX_SAFE_INT - digit) / 10 {
            return None;
        }
        value = value * 10 + digit;
    }
    Some(value)
}

/// 解析 yt-dlp / aria2 的一行输出。
pub fn parse_line(line: &str, state: &mut LineState, want_subtitles: &[String]) -> Event {
    let line = line.trim_end_matches('\r');

    // aria2 的进度行没有前缀，靠格式识别
    if let Some(progress) = parse_aria2_progress(line) {
        state.started = true;
        let percent = if progress.total > 0 {
            (progress.downloaded as f64 / progress.total as f64 * 100.0).min(99.0)
        } else {
            0.0
        };
        state.advance_stream(percent);
        let eta_sec = if progress.speed > 0 {
            (progress.total - progress.downloaded) as f64 / progress.speed as f64
        } else {
            -1.0
        };
        return Event::Progress {
            percent,
            overall_percent: state.overall(percent),
            stream_index: state.stream_index,
            stream_count: state.streams.max(1),
            total_bytes: progress.total,
            bytes_done: progress.downloaded,
            total_size: format_bytes(progress.total),
            speed: if progress.speed > 0 {
                format!("{}/s", format_bytes(progress.speed))
            } else {
                String::new()
            },
            eta: if eta_sec >= 0.0 {
                format_eta(eta_sec)
            } else {
                String::new()
            },
            eta_sec,
            speed_bps: progress.speed as f64,
        };
    }

    if let Some(body) = line.strip_prefix(PROGRESS_PREFIX) {
        return parse_progress(body, state);
    }
    if let Some(body) = line.strip_prefix(POSTPROCESS_PREFIX) {
        return parse_postprocess(body);
    }
    if let Some(body) = line.strip_prefix(FILE_PREFIX) {
        return Event::File {
            path: resolve_path(body.trim()),
        };
    }
    if let Some(body) = line.strip_prefix(SUBS_PREFIX) {
        return parse_subs(body, want_subtitles);
    }

    Event::Ignored
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress_event(line: &str, state: &mut LineState) -> (f64, f64) {
        match parse_line(line, state, &[]) {
            Event::Progress {
                percent,
                overall_percent,
                ..
            } => (percent, overall_percent),
            other => panic!("期望进度事件，实际 {other:?}"),
        }
    }

    #[test]
    fn formats_bytes_with_rounding() {
        // 999 字节四舍五入成 1 KB；截断会得到 0 KB
        assert_eq!(format_bytes(999), "1 KB");
        assert_eq!(format_bytes(1024), "1 KB");
        assert_eq!(format_bytes(0), "", "0 不该显示成 0 KB");
        assert_eq!(format_bytes(-5), "");
        assert_eq!(format_bytes(3 * 1024 * 1024), "3.0 MB");
        assert_eq!(format_bytes(1536 * 1024), "1.5 MB");
        assert_eq!(format_bytes(1024 * 1024 * 1024), "1.00 GB");
    }

    #[test]
    fn formats_eta() {
        assert_eq!(format_eta(0.0), "00:00");
        assert_eq!(format_eta(59.0), "00:59");
        assert_eq!(format_eta(61.0), "01:01");
        assert_eq!(format_eta(3661.0), "1:01:01");
        // 未知/负数不该渲染成 00:00
        assert_eq!(format_eta(-1.0), "");
        assert_eq!(format_eta(f64::NAN), "");
    }

    #[test]
    fn parses_download_progress() {
        let mut state = LineState::default();
        let (percent, overall) =
            progress_event("[dvp]5242880|10485760|NA|2097152|12|NA|NA", &mut state);
        assert!((percent - 50.0).abs() < 0.01, "percent={percent}");
        // 单流时整体百分比等于当前流
        assert!((overall - 50.0).abs() < 0.01);
        assert!(state.started);
    }

    #[test]
    fn falls_back_to_estimate_then_fragments() {
        // total 缺失时用 estimate
        let mut state = LineState::default();
        let (percent, _) = progress_event("[dvp]500|0|1000|NA|NA|NA|NA", &mut state);
        assert!((percent - 50.0).abs() < 0.01);

        // 两者都缺时退到分片进度（HLS/DASH）
        let mut state = LineState::default();
        let (percent, _) = progress_event("[dvp]NA|NA|NA|NA|NA|3|4", &mut state);
        assert!((percent - 75.0).abs() < 0.01);
    }

    #[test]
    fn ignores_short_field_list_instead_of_guessing() {
        // 字段不足说明模板与解析不同步：猜错会让进度条乱跳
        let mut state = LineState::default();
        assert_eq!(parse_line("[dvp]1|2|3", &mut state, &[]), Event::Ignored);
        assert!(!state.started, "被忽略的行不该标记为已开始");
    }

    #[test]
    fn second_stream_starts_from_zero_for_overall() {
        // 视频下完 100% → 音频从 0% 开始，整体要落在 50% 附近，
        // 否则界面会先跳到 100% 再掉回来
        let mut state = LineState::new(2);
        let (_, overall_first) = progress_event("[dvp]1000|1000|NA|NA|NA|NA|NA", &mut state);
        assert!((overall_first - 50.0).abs() < 0.01, "{overall_first}");

        let (_, overall_second) = progress_event("[dvp]0|1000|NA|NA|NA|NA|NA", &mut state);
        assert!((overall_second - 50.0).abs() < 0.01, "{overall_second}");

        let (_, overall_half) = progress_event("[dvp]500|1000|NA|NA|NA|NA|NA", &mut state);
        assert!((overall_half - 75.0).abs() < 0.01, "{overall_half}");
    }

    #[test]
    fn small_drop_is_not_treated_as_a_new_stream() {
        // 网络抖动（80% → 60%）不该被当成换流，否则进度条突然掉一半
        let mut state = LineState::new(2);
        progress_event("[dvp]800|1000|NA|NA|NA|NA|NA", &mut state);
        let (_, overall) = progress_event("[dvp]600|1000|NA|NA|NA|NA|NA", &mut state);
        assert!(overall < 50.0, "仍在第一条流：{overall}");
        assert_eq!(state.stream_index, 0);
    }

    #[test]
    fn never_reports_hundred_percent_before_the_last_stream() {
        let mut state = LineState::new(2);
        let (_, overall) = progress_event("[dvp]1000|1000|NA|NA|NA|NA|NA", &mut state);
        assert!(overall < 100.0, "还有流没下就不能显示 100%：{overall}");
    }

    #[test]
    fn unexpected_extra_streams_widen_the_denominator() {
        // 预估 1 条流，实际发生换流（bv*+ba 回落）：分母要跟着变大
        let mut state = LineState::new(1);
        progress_event("[dvp]1000|1000|NA|NA|NA|NA|NA", &mut state);
        // 必须真的回到 0%：50% 只是抖动，不算换流（见 small_drop 用例）
        let (_, overall) = progress_event("[dvp]0|1000|NA|NA|NA|NA|NA", &mut state);
        assert_eq!(state.streams, 2, "分母应扩到 2");
        assert!(overall < 55.0, "{overall}");
    }

    #[test]
    fn postprocess_emits_once_on_started() {
        assert_eq!(
            parse_line("[dvpp]Merger|started", &mut LineState::default(), &[]),
            Event::Merging {
                message: MergingKind::AudioVideo
            }
        );
        assert_eq!(
            parse_line("[dvpp]ExtractAudio|started", &mut LineState::default(), &[]),
            Event::Merging {
                message: MergingKind::ExtractAudio
            }
        );
        // 其余状态不该刷屏
        assert_eq!(
            parse_line("[dvpp]Merger|processing", &mut LineState::default(), &[]),
            Event::Ignored
        );
        // 未知处理器
        assert_eq!(
            parse_line("[dvpp]Something|started", &mut LineState::default(), &[]),
            Event::Ignored
        );
    }

    #[test]
    fn parses_aria2_progress_line() {
        let progress = parse_aria2_progress("[#abc123 1000/4000(25%) CN:8 DL:2000 ETA:1s]")
            .expect("应识别为 aria2 进度");
        assert_eq!(progress.downloaded, 1000);
        assert_eq!(progress.total, 4000);
        assert_eq!(progress.speed, 2000);

        // 带 \r 前缀（aria2 用回车刷新同一行）
        assert!(parse_aria2_progress("\r[#dead 1/2(50%) CN:1 DL:3 ETA:1s]").is_some());
        // 数字后的 B 可选
        assert!(parse_aria2_progress("[#a 1000B/4000B(25%) CN:8 DL:2000B ETA:1s]").is_some());
    }

    #[test]
    fn rejects_unusable_aria2_lines() {
        // 普通日志
        assert!(parse_aria2_progress("download completed").is_none());
        // 截断的半行
        assert!(parse_aria2_progress("[#abc123 1000/4000(25%) CN:8 DL:2000").is_none());
        // 已下载 > 总大小（aria2 会输出 125%）
        assert!(parse_aria2_progress("[#abc 5000/4000(125%) CN:8 DL:1 ETA:1s]").is_none());
        // 超出安全整数
        assert!(parse_aria2_progress("[#abc 9/90071992547409999(0%) CN:8 DL:1 ETA:1s]").is_none());
    }

    #[test]
    fn parses_file_and_subs_events() {
        match parse_line("[dvfile]/tmp/out/video.mp4", &mut LineState::default(), &[]) {
            Event::File { path } => assert_eq!(path, "/tmp/out/video.mp4"),
            other => panic!("{other:?}"),
        }

        // 优先取用户要的语言
        let body = r#"{"en":{"filepath":"/tmp/en.srt"},"zh-Hans":{"filepath":"/tmp/zh.srt"}}"#;
        match parse_line(
            &format!("[dvsubs]{body}"),
            &mut LineState::default(),
            &["zh-Hans".to_string()],
        ) {
            Event::File { path } => assert_eq!(path, "/tmp/zh.srt"),
            other => panic!("{other:?}"),
        }

        // 没有匹配时**确定性**地取第一条（Go 版遍历 map，顺序随机）
        match parse_line(&format!("[dvsubs]{body}"), &mut LineState::default(), &[]) {
            Event::File { path } => assert_eq!(path, "/tmp/en.srt"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn ignores_unrelated_lines() {
        for line in [
            "[youtube] Extracting URL",
            "WARNING: something",
            "",
            "[dvsubs]not-json",
        ] {
            assert_eq!(
                parse_line(line, &mut LineState::default(), &[]),
                Event::Ignored,
                "{line}"
            );
        }
    }
}
