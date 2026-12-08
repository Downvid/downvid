//! 组装 yt-dlp 命令行。
//!
//! 对应 `app/internal/download/ytdlp_args.go`。这是**逐字契约**：参数的顺序、
//! 取值、模板字符串都被下游（yt-dlp 本身、进度解析器、前端）依赖，改坏不会
//! 报错，只会让下载变慢或拿不到想要的格式。
//!
//! 完整参数表见 `docs/dev/dependency-parameters.md`；这里只在「为什么不能改」
//! 的地方留注释。

use std::path::{Path, PathBuf};

/// 进度输出前缀，前端按前缀分流。
pub const PROGRESS_PREFIX: &str = "[dvp]";
pub const POSTPROCESS_PREFIX: &str = "[dvpp]";
pub const FILE_PREFIX: &str = "[dvfile]";
pub const SUBS_PREFIX: &str = "[dvsubs]";

/// `--http-chunk-size` 的取值。
///
/// 下载速度的关键：CDN 会对长连接限速。同一个 17.6MB 文件实测单连接 109 秒
/// （0.16 MB/s），加上本参数后 3–5 秒（约 5 MB/s）。
/// `--concurrent-fragments` 解决不了：它只作用于 HLS/DASH 分片，而那些站点
/// 给的往往是单个 mp4 直链。
pub const HTTP_CHUNK_SIZE: &str = "10M";

/// 进度模板。**字段顺序是契约**：前端按 `|` 切分后按下标取值。
pub const PROGRESS_TEMPLATE: &str = concat!(
    "download:",
    "[dvp]",
    "%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|",
    "%(progress.speed)s|%(progress.eta)s|%(progress.fragment_index)s|%(progress.fragment_count)s"
);

pub const POSTPROCESS_TEMPLATE: &str =
    "postprocess:[dvpp]%(progress.postprocessor)s|%(progress.status)s";

/// 默认文件名模板，与设置里的 `DEFAULT_SETTINGS.filenameTemplate` 逐字一致。
pub const DEFAULT_FILENAME_TEMPLATE: &str = "%(title)s.%(ext)s";

/// 自动追加的清晰度后缀。
///
/// 用 `%(height,format_id)s` 而不是 `%(height)sp`：高度可能不存在（纯音频、
/// 直链），后者会渲染成 `[NAp]` 写进文件名。
const QUALITY_SUFFIX: &str = " [%(height,format_id)s]";

/// 默认连接数与上限，与 `shared/acceleration.ts` 一致。
pub const DEFAULT_MAX_CONNECTIONS: i64 = 8;
pub const MAX_CONNECTIONS_LIMIT: i64 = 16;

/// YouTube 上有效的并发连接上限。超过后 googlevideo 会限流，整体反而更慢。
pub const YOUTUBE_MAX_CONNECTIONS: i64 = 8;

/// 被选中的音轨（YouTube 多音轨）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioTrack {
    pub format_id: String,
    pub language: String,
    /// m3u8 音轨不能走 `bestaudio` 选择器，必须直接用 format id。
    pub is_m3u8: bool,
}

/// 加速设置。`enabled` 用 `Option<bool>`：只有显式 `false` 才算关闭。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Acceleration {
    pub enabled: Option<bool>,
    pub max_connections: i64,
}

/// 一次下载的参数。
#[derive(Debug, Clone, Default)]
pub struct Options {
    pub task_id: String,
    pub url: String,
    pub format_id: String,
    /// `video` / `audio` / `subtitle`
    pub download_mode: String,
    pub has_audio: bool,
    pub audio_track: Option<AudioTrack>,
    pub subtitles: Vec<String>,
    /// 自动字幕与人工字幕**必须分开**：yt-dlp 用两个不同开关，
    /// 混用会静默跳过其中一类而退出码仍是 0。
    pub auto_subtitles: Vec<String>,
    pub proxy: String,
    pub filename_template: String,
    pub acceleration: Option<Acceleration>,
}

impl Options {
    pub fn new(url: impl Into<String>, format_id: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            format_id: format_id.into(),
            download_mode: "video".to_string(),
            ..Self::default()
        }
    }
}

/// 组装参数时用到的外部状态（都由调用方解析好后传入，让 [`build_args`] 保持纯函数）。
#[derive(Debug, Clone, Default)]
pub struct BuildContext {
    /// 空字符串表示未发现 aria2。
    pub aria2_path: String,
    /// 空字符串表示不需要（字幕模式或未解析到）。
    pub ffmpeg_location: String,
    /// `(kind, path)`，kind 是 `node` / `deno`。
    pub js_runtime: Option<(String, String)>,
    pub extractor_args: Vec<String>,
}

/// 复刻 `normalizeAcceleration`。
///
/// 三条规则逐条对应：未设置 = 开启 + 8 连接；只有显式 false 才关闭；
/// 连接数 clamp 到 [1, 16]。
pub fn normalize_acceleration(value: Option<&Acceleration>) -> Acceleration {
    let mut out = Acceleration {
        enabled: Some(true),
        max_connections: DEFAULT_MAX_CONNECTIONS,
    };
    let Some(raw) = value else {
        return out;
    };
    out.enabled = Some(raw.enabled.unwrap_or(true));
    if raw.max_connections > 0 {
        out.max_connections = raw.max_connections.min(MAX_CONNECTIONS_LIMIT);
    }
    out
}

/// 实际使用的连接数。关闭加速时**恒为 1**：调用方据此判断是否启用 aria2。
pub fn acceleration_connections(value: Option<&Acceleration>) -> i64 {
    let normalized = normalize_acceleration(value);
    if normalized.enabled == Some(false) {
        1
    } else {
        normalized.max_connections
    }
}

/// 一次下载会产生几条独立的流。
///
/// 视频与音频分开下载时是两条流，各自从 0% 开始；界面必须用整体百分比，
/// 否则视频下完就卡在 99%，音频那一段完全没有进度。
pub fn expected_streams(options: &Options) -> i64 {
    if options.download_mode == "audio" || options.download_mode == "subtitle" {
        return 1;
    }
    if options.has_audio {
        return 1;
    }
    if options.audio_track.as_ref().is_some_and(|t| t.is_m3u8) {
        return 1;
    }
    2
}

/// 组装 format selector。
pub fn build_format_selector(options: &Options) -> String {
    if options.download_mode == "audio" {
        return options.format_id.clone();
    }
    if let Some(track) = options.audio_track.as_ref().filter(|t| t.is_m3u8) {
        return track.format_id.clone();
    }
    if options.has_audio {
        return format!("{}/bv*+ba/b", options.format_id);
    }
    let audio = match options
        .audio_track
        .as_ref()
        .map(|t| t.language.as_str())
        .filter(|lang| !lang.is_empty())
    {
        Some(lang) => format!("bestaudio[language^={lang}]"),
        // 旧逻辑在无 m4a 音轨时退化成 `bestaudio`，只下载到纯音频
        None => "bestaudio[ext=m4a]".to_string(),
    };
    format!(
        "{0}+{1}/{0}+bestaudio/{0}/bv*+ba/b",
        options.format_id, audio
    )
}

/// 模板里是否已有区分清晰度的字段。
///
/// 三个来源任一命中就不该再追加，否则产物名会变成
/// `标题 [1080p] [NAp].mp4`。
fn has_quality_field(template: &str) -> bool {
    const FIELDS: [&str; 5] = [
        "%(height)",
        "%(resolution)",
        "%(format_id)",
        "%(format)",
        "%(quality)",
    ];
    if FIELDS.iter().any(|field| template.contains(field)) {
        return true;
    }
    literal_quality_suffix(template)
}

/// 匹配已经写死的清晰度后缀：`[1080p]`、`[144p60]`、`[1080p60-137]`。
///
/// 必须接受三种形态——前端 `qualityTag()` 会写这三种。
/// 只认第一种时，前端加过的后缀不算数，这里会再追加一遍。
fn literal_quality_suffix(template: &str) -> bool {
    let bytes = template.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'[' {
            i += 1;
            continue;
        }
        // [ 后面至少 3 位数字
        let mut j = i + 1;
        let digits_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        let digits = j - digits_start;
        if !(3..=4).contains(&digits) {
            i += 1;
            continue;
        }
        // 紧跟 p
        if j >= bytes.len() || bytes[j] != b'p' {
            i += 1;
            continue;
        }
        j += 1;
        // 可选帧率数字
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        // 可选的 -后缀
        if j < bytes.len() && bytes[j] == b'-' {
            j += 1;
            while j < bytes.len()
                && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_' || bytes[j] == b'-')
            {
                j += 1;
            }
        }
        if j < bytes.len() && bytes[j] == b']' {
            return true;
        }
        i += 1;
    }
    false
}

/// 是否 YouTube 链接（只用来决定是否加 JS 运行时，不解析 URL）。
pub fn is_youtube(url: &str) -> bool {
    url.contains("youtube.com") || url.contains("youtu.be")
}

/// 按任务隔离的 aria2 临时目录。
pub fn temp_dir_for(output_dir: &Path, task_id: &str) -> PathBuf {
    let safe: String = task_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = if safe.is_empty() {
        "task".to_string()
    } else {
        safe
    };
    output_dir.join(".downvid-aria2").join(safe)
}

fn append_subtitle_args(args: &mut Vec<String>, options: &Options) {
    if !options.subtitles.is_empty() {
        args.push("--write-subs".into());
        args.push("--sub-langs".into());
        args.push(options.subtitles.join(","));
    }
    if !options.auto_subtitles.is_empty() {
        args.push("--write-auto-subs".into());
        args.push("--sub-langs".into());
        args.push(options.auto_subtitles.join(","));
    }
}

/// 组装 yt-dlp 参数。
///
/// **不拼 URL**：URL 由调用方在 spawn 时拼在 cookie 参数之后。
pub fn build_args(options: &Options, output_dir: &Path, ctx: &BuildContext) -> Vec<String> {
    let is_subtitle_only = options.download_mode == "subtitle";
    let is_audio_only = options.download_mode == "audio";
    let is_youtube = is_youtube(&options.url);

    let mut connections = acceleration_connections(options.acceleration.as_ref());
    if is_youtube && connections > YOUTUBE_MAX_CONNECTIONS {
        // 实测：超过 8 后速度不再上涨，反而更容易触发限流
        connections = YOUTUBE_MAX_CONNECTIONS;
    }

    let user_template = if options.filename_template.is_empty() {
        DEFAULT_FILENAME_TEMPLATE.to_string()
    } else {
        options.filename_template.clone()
    };
    let mut complete_template = user_template.clone();
    if !user_template.contains("%(ext)") {
        complete_template.push_str(".%(ext)s");
    }

    // 只在模板里没有任何区分清晰度的字段时补一个 [height]：
    // 默认模板下同一视频的 1080P 与 4K 会算成同一个文件名，先下的会被跳过
    // 或覆盖，用户只看到「下载了，但拿到的还是原来那个」。
    //
    // 不用 `--force-overwrites`：它与 `--no-continue` 等价，会把暂停续传一起关掉。
    if !has_quality_field(&complete_template) {
        if let Some(idx) = complete_template.rfind(".%(ext)s") {
            complete_template.insert_str(idx, QUALITY_SUFFIX);
        } else {
            complete_template.push_str(QUALITY_SUFFIX);
        }
    }

    // 启用 aria2 时输出模板不带目录：目录交给 --paths 分开指定。
    // 这是稀疏片段隔离的一部分，改动会导致续传失败。
    let use_aria2 = !is_subtitle_only && connections > 1 && !ctx.aria2_path.is_empty();
    let output_template = if use_aria2 {
        complete_template.clone()
    } else {
        output_dir
            .join(&complete_template)
            .to_string_lossy()
            .to_string()
    };

    let print_spec = if is_subtitle_only {
        // 字幕模式没有视频文件，改为输出字幕信息
        format!("after_move:{SUBS_PREFIX}%(requested_subtitles)j")
    } else {
        format!("after_move:{FILE_PREFIX}%(filepath)s")
    };

    let mut args: Vec<String> = vec![
        "-o".into(),
        output_template,
        "--no-playlist".into(),
        "--playlist-items".into(),
        "1".into(),
        "--encoding".into(),
        "utf-8".into(),
        "--continue".into(),
        "--retries".into(),
        "3".into(),
        "--fragment-retries".into(),
        "3".into(),
        // --print 隐含 --quiet，用 --progress 保留进度输出
        "--newline".into(),
        "--progress".into(),
        "--progress-template".into(),
        PROGRESS_TEMPLATE.into(),
        "--progress-template".into(),
        POSTPROCESS_TEMPLATE.into(),
        "--print".into(),
        print_spec,
        "--concurrent-fragments".into(),
        connections.to_string(),
        "--http-chunk-size".into(),
        HTTP_CHUNK_SIZE.into(),
    ];

    // 传目录而不是文件路径：yt-dlp 会在该目录里同时找 ffmpeg 与 ffprobe
    if !ctx.ffmpeg_location.is_empty() {
        args.push("--ffmpeg-location".into());
        args.push(ctx.ffmpeg_location.clone());
    }

    if is_subtitle_only {
        args.push("--skip-download".into());
        args.push("--convert-subs".into());
        args.push("srt".into());
        append_subtitle_args(&mut args, options);
    } else {
        // -f 必须排在最前面
        let mut head = vec!["-f".to_string(), build_format_selector(options)];
        head.extend(args);
        args = head;

        if is_audio_only {
            args.extend(
                [
                    "-x",
                    "--audio-format",
                    "mp3",
                    "--audio-quality",
                    "0",
                    // 写 id3v1：部分车载/老播放器读不到 id3v2
                    "--postprocessor-args",
                    "FFmpegMetadata:-write_id3v1 1",
                    "--postprocessor-args",
                    "FFmpegExtractAudio:-threads 0",
                ]
                .iter()
                .map(|s| s.to_string()),
            );
        } else {
            args.push("--merge-output-format".into());
            args.push("mp4".into());
        }

        if !options.subtitles.is_empty() || !options.auto_subtitles.is_empty() {
            args.push("--convert-subs".into());
            args.push("srt".into());
            append_subtitle_args(&mut args, options);
        }
    }

    if !options.proxy.is_empty() {
        args.push("--proxy".into());
        args.push(options.proxy.clone());
    }

    if use_aria2 {
        // 仅 HTTP 使用 aria2；直播/HLS/DASH 仍由 yt-dlp 处理鉴权、分片和合并
        args.push("--downloader".into());
        args.push(format!("http:{}", ctx.aria2_path));
        args.push("--downloader".into());
        args.push("dash,m3u8:native".into());
        args.push("--downloader-args".into());
        args.push(format!(
            "aria2c:--no-conf=true --continue=true --auto-file-renaming=false --allow-overwrite=true \
             --max-connection-per-server={0} --split={0} --min-split-size=1M \
             --file-allocation=none --max-tries=3 --retry-wait=1 --connect-timeout=10 --timeout=15 \
             --lowest-speed-limit=10K --auto-save-interval=1 --check-certificate=true --enable-color=false \
             --human-readable=false --truncate-console-readout=false --summary-interval=1",
            connections
        ));
        // 按任务隔离稀疏片段：完成后只删本任务那一个目录
        args.push("--paths".into());
        args.push(format!("home:{}", output_dir.display()));
        args.push("--paths".into());
        args.push(format!(
            "temp:{}",
            temp_dir_for(output_dir, &options.task_id).display()
        ));
    }

    if is_youtube {
        if let Some((kind, path)) = &ctx.js_runtime {
            // 用显式 kind 而不是从路径猜：Electron 的路径里没有 "node"
            args.push("--js-runtimes".into());
            args.push(format!("{kind}:{path}"));
        }
    }

    args.extend(ctx.extractor_args.iter().cloned());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir() -> PathBuf {
        PathBuf::from("/out")
    }

    fn args_for(options: &Options, ctx: &BuildContext) -> Vec<String> {
        build_args(options, &dir(), ctx)
    }

    fn contains(args: &[String], value: &str) -> bool {
        args.iter().any(|a| a == value)
    }

    fn value_after(args: &[String], flag: &str) -> Option<String> {
        let idx = args.iter().position(|a| a == flag)?;
        args.get(idx + 1).cloned()
    }

    /// 同一个 flag 出现多次时取**全部**值（例如两个 `--paths`）。
    fn values_of(args: &[String], flag: &str) -> Vec<String> {
        args.iter()
            .enumerate()
            .filter(|(_, value)| value.as_str() == flag)
            .filter_map(|(idx, _)| args.get(idx + 1).cloned())
            .collect()
    }

    #[test]
    fn chunk_size_and_progress_template_are_always_present() {
        // 这两条是下载速度与进度的命脉，任何分支都不能丢
        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &BuildContext::default());
        assert_eq!(
            value_after(&args, "--http-chunk-size").as_deref(),
            Some("10M")
        );
        assert_eq!(
            value_after(&args, "--progress-template").as_deref(),
            Some(PROGRESS_TEMPLATE)
        );
        // 后处理模板必须同时存在（--print 隐含 --quiet，两个 template 一起给）
        assert_eq!(
            args.iter().filter(|a| *a == "--progress-template").count(),
            2
        );
    }

    #[test]
    fn progress_template_field_order_is_a_contract() {
        // 前端按 | 下标取值：顺序变了会静默拿到错误数字
        let fields: Vec<&str> = PROGRESS_TEMPLATE.split('|').collect();
        assert_eq!(fields.len(), 7);
        assert!(fields[0].contains("downloaded_bytes"));
        assert!(fields[3].contains("speed"));
        assert!(fields[6].contains("fragment_count"));
    }

    #[test]
    fn format_flag_comes_first() {
        // -f 必须在所有参数之前，否则 yt-dlp 会把后面的值当成格式
        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &BuildContext::default());
        assert_eq!(args[0], "-f");
        assert_eq!(args[1], "137+bestaudio[ext=m4a]/137+bestaudio/137/bv*+ba/b");
    }

    #[test]
    fn quality_suffix_is_appended_only_when_missing() {
        // 默认模板没有清晰度字段 → 必须补，否则不同清晰度撞文件名
        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &BuildContext::default());
        let template = value_after(&args, "-o").unwrap();
        assert!(template.contains("[%(height,format_id)s]"), "{template}");

        // 用户模板已含清晰度字段 → 不补
        let mut custom = Options::new("https://example.com/v", "137");
        custom.filename_template = "%(title)s-%(height)sp.%(ext)s".into();
        let args = args_for(&custom, &BuildContext::default());
        let template = value_after(&args, "-o").unwrap();
        assert!(!template.contains("[%(height,format_id)s]"), "{template}");
    }

    #[test]
    fn literal_quality_suffix_is_recognized() {
        // 前端写死的三种形态都要认，否则会追加两次
        for tag in ["[1080p]", "[144p60]", "[1080p60-137]"] {
            let mut options = Options::new("https://example.com/v", "137");
            options.filename_template = format!("%(title)s {tag}.%(ext)s");
            let args = args_for(&options, &BuildContext::default());
            let template = value_after(&args, "-o").unwrap();
            assert!(
                !template.contains("[%(height,format_id)s]"),
                "{tag} 没被识别：{template}"
            );
        }
        // 三位/四位是分辨率；两位不该命中
        assert!(!literal_quality_suffix("%(title)s [10p].%(ext)s"));
    }

    #[test]
    fn missing_ext_is_appended() {
        let mut options = Options::new("https://example.com/v", "137");
        options.filename_template = "%(title)s".into();
        let args = args_for(&options, &BuildContext::default());
        let template = value_after(&args, "-o").unwrap();
        assert!(template.ends_with(".%(ext)s"), "{template}");
    }

    #[test]
    fn audio_mode_converts_to_mp3_with_id3v1() {
        let mut options = Options::new("https://example.com/v", "140");
        options.download_mode = "audio".into();
        let args = args_for(&options, &BuildContext::default());
        assert_eq!(args[1], "140", "音频模式直接用 format id");
        assert!(contains(&args, "-x"));
        assert_eq!(value_after(&args, "--audio-format").as_deref(), Some("mp3"));
        assert_eq!(value_after(&args, "--audio-quality").as_deref(), Some("0"));
        let pp = values_of(&args, "--postprocessor-args");
        assert!(pp.iter().any(|v| v.contains("-write_id3v1 1")));
        assert!(pp.iter().any(|v| v.contains("-threads 0")));
        // 音频模式不该出现视频合并
        assert!(!contains(&args, "--merge-output-format"));
    }

    #[test]
    fn video_mode_merges_to_mp4_by_default() {
        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &BuildContext::default());
        assert_eq!(
            value_after(&args, "--merge-output-format").as_deref(),
            Some("mp4")
        );
    }

    #[test]
    fn subtitle_mode_skips_download_and_prints_subs() {
        let mut options = Options::new("https://example.com/v", "");
        options.download_mode = "subtitle".into();
        options.subtitles = vec!["zh-Hans".into(), "en".into()];
        let args = args_for(&options, &BuildContext::default());
        assert!(contains(&args, "--skip-download"));
        assert_eq!(value_after(&args, "--convert-subs").as_deref(), Some("srt"));
        assert_eq!(
            value_after(&args, "--print").as_deref(),
            Some("after_move:[dvsubs]%(requested_subtitles)j")
        );
        // 字幕模式没有视频文件，不该有 -f
        assert!(!contains(&args, "-f"));
    }

    #[test]
    fn manual_and_auto_subtitles_use_separate_flags() {
        let mut options = Options::new("https://example.com/v", "137");
        options.subtitles = vec!["zh-Hans".into()];
        options.auto_subtitles = vec!["en".into()];
        let args = args_for(&options, &BuildContext::default());
        assert!(contains(&args, "--write-subs"));
        assert!(contains(&args, "--write-auto-subs"));
        // 两个 --sub-langs，各自对应一类
        assert_eq!(args.iter().filter(|a| *a == "--sub-langs").count(), 2);
    }

    #[test]
    fn proxy_only_when_set() {
        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &BuildContext::default());
        assert!(!contains(&args, "--proxy"));

        let mut with_proxy = Options::new("https://example.com/v", "137");
        with_proxy.proxy = "http://127.0.0.1:7890".into();
        let args = args_for(&with_proxy, &BuildContext::default());
        assert_eq!(
            value_after(&args, "--proxy").as_deref(),
            Some("http://127.0.0.1:7890")
        );
    }

    #[test]
    fn aria2_used_only_for_http_and_only_when_connected() {
        let ctx = BuildContext {
            aria2_path: "/opt/aria2c".into(),
            ..BuildContext::default()
        };

        // 默认 8 连接 → 启用
        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &ctx);
        assert_eq!(
            value_after(&args, "--downloader").as_deref(),
            Some("http:/opt/aria2c")
        );
        assert!(args.iter().any(|a| a == "dash,m3u8:native"));
        let downloader_args = args
            .iter()
            .find(|a| a.starts_with("aria2c:--no-conf=true"))
            .expect("缺少 aria2 参数串");
        assert!(downloader_args.contains("--split=8"));
        assert!(downloader_args.contains("--max-connection-per-server=8"));

        // 关闭加速 → 不启用，也传 1 条连接给 yt-dlp
        let mut disabled = Options::new("https://example.com/v", "137");
        disabled.acceleration = Some(Acceleration {
            enabled: Some(false),
            max_connections: 16,
        });
        let args = args_for(&disabled, &ctx);
        assert!(!contains(&args, "--downloader"));
        assert_eq!(
            value_after(&args, "--concurrent-fragments").as_deref(),
            Some("1")
        );

        // 字幕模式不用 aria2
        let mut subs = Options::new("https://example.com/v", "");
        subs.download_mode = "subtitle".into();
        let args = args_for(&subs, &ctx);
        assert!(!contains(&args, "--downloader"));
    }

    #[test]
    fn aria2_paths_isolate_temp_per_task() {
        let ctx = BuildContext {
            aria2_path: "/opt/aria2c".into(),
            ..BuildContext::default()
        };
        let mut options = Options::new("https://example.com/v", "137");
        options.task_id = "abc/def".into();
        let args = args_for(&options, &ctx);

        let paths = values_of(&args, "--paths");
        assert_eq!(paths.len(), 2);
        // 任务 id 里的斜杠必须被替换，否则会拼出子目录
        assert!(paths[1].contains("abc_def"), "{:?}", paths);
        assert!(paths[0].starts_with("home:"));
    }

    #[test]
    fn youtube_caps_connections_at_eight() {
        // 超过 8 会触发 googlevideo 限流，表现为「跑几秒掉速」
        let ctx = BuildContext {
            aria2_path: "/opt/aria2c".into(),
            ..BuildContext::default()
        };
        let mut options = Options::new("https://www.youtube.com/watch?v=x", "137");
        options.acceleration = Some(Acceleration {
            enabled: Some(true),
            max_connections: 16,
        });
        let args = args_for(&options, &ctx);
        assert_eq!(
            value_after(&args, "--concurrent-fragments").as_deref(),
            Some("8")
        );

        // 非 YouTube 不设限
        let mut other = Options::new("https://example.com/v", "137");
        other.acceleration = Some(Acceleration {
            enabled: Some(true),
            max_connections: 16,
        });
        let args = args_for(&other, &ctx);
        assert_eq!(
            value_after(&args, "--concurrent-fragments").as_deref(),
            Some("16")
        );
    }

    #[test]
    fn js_runtime_uses_explicit_kind_for_youtube_only() {
        let ctx = BuildContext {
            js_runtime: Some((
                "node".into(),
                "/Applications/DownVid.app/Contents/MacOS/DownVid".into(),
            )),
            ..BuildContext::default()
        };
        let options = Options::new("https://youtu.be/abc", "137");
        let args = args_for(&options, &ctx);
        let runtime = value_after(&args, "--js-runtimes").expect("YouTube 应带 JS 运行时");
        // kind 前缀必须在：靠路径猜会把 Electron 当成 deno
        assert!(runtime.starts_with("node:"), "{runtime}");

        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &ctx);
        assert!(!contains(&args, "--js-runtimes"));
    }

    #[test]
    fn ffmpeg_location_is_a_directory() {
        let ctx = BuildContext {
            ffmpeg_location: "/home/u/.downvid/runtime/bin".into(),
            ..BuildContext::default()
        };
        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &ctx);
        assert_eq!(
            value_after(&args, "--ffmpeg-location").as_deref(),
            Some("/home/u/.downvid/runtime/bin")
        );
    }

    #[test]
    fn output_template_has_no_directory_when_aria2_is_used() {
        // 目录交给 --paths：模板里再带目录会让 aria2 的稀疏片段散落在错误位置
        let ctx = BuildContext {
            aria2_path: "/opt/aria2c".into(),
            ..BuildContext::default()
        };
        let options = Options::new("https://example.com/v", "137");
        let args = args_for(&options, &ctx);
        let template = value_after(&args, "-o").unwrap();
        assert!(!template.starts_with("/out"), "{template}");

        // 不用 aria2 时必须带完整目录
        let args = args_for(&options, &BuildContext::default());
        let template = value_after(&args, "-o").unwrap();
        assert!(template.starts_with("/out"), "{template}");
    }

    #[test]
    fn normalizes_acceleration_like_the_shared_module() {
        // 未设置 = 开启 + 8
        let normalized = normalize_acceleration(None);
        assert_eq!(normalized.enabled, Some(true));
        assert_eq!(normalized.max_connections, 8);

        // 显式 false 才关闭
        let normalized = normalize_acceleration(Some(&Acceleration {
            enabled: Some(false),
            max_connections: 4,
        }));
        assert_eq!(normalized.enabled, Some(false));

        // clamp 到 16
        let normalized = normalize_acceleration(Some(&Acceleration {
            enabled: Some(true),
            max_connections: 100,
        }));
        assert_eq!(normalized.max_connections, 16);

        // 非正数回默认
        let normalized = normalize_acceleration(Some(&Acceleration {
            enabled: Some(true),
            max_connections: 0,
        }));
        assert_eq!(normalized.max_connections, 8);
    }

    #[test]
    fn expected_streams_matches_download_shape() {
        let mut options = Options::new("https://example.com/v", "137");
        assert_eq!(expected_streams(&options), 2, "视频+音频两条流");

        options.has_audio = true;
        assert_eq!(expected_streams(&options), 1);

        let mut audio = Options::new("https://example.com/v", "140");
        audio.download_mode = "audio".into();
        assert_eq!(expected_streams(&audio), 1);

        let mut subs = Options::new("https://example.com/v", "");
        subs.download_mode = "subtitle".into();
        assert_eq!(expected_streams(&subs), 1);
    }

    #[test]
    fn m3u8_audio_track_uses_its_own_format_id() {
        // m3u8 音轨不能走 bestaudio 选择器
        let mut options = Options::new("https://example.com/v", "137");
        options.audio_track = Some(AudioTrack {
            format_id: "251-1".into(),
            language: "en".into(),
            is_m3u8: true,
        });
        assert_eq!(build_format_selector(&options), "251-1");
    }

    #[test]
    fn language_track_pins_audio_language() {
        let mut options = Options::new("https://example.com/v", "137");
        options.audio_track = Some(AudioTrack {
            format_id: "251".into(),
            language: "ja".into(),
            is_m3u8: false,
        });
        let selector = build_format_selector(&options);
        assert!(selector.contains("bestaudio[language^=ja]"), "{selector}");
    }
}
