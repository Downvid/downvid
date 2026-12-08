//! 把 yt-dlp 的 info JSON 转成界面可选的格式列表。
//!
//! 对应 `app/internal/parse/formats.go`。这里是**纯函数**：不联网、不起进程，
//! 输入是解析出的 JSON 字段子集，输出是界面直接渲染的列表。
//!
//! # 三条容易改坏的规则
//!
//! 1. **帧率必须归一化**。bilibili 同一清晰度给三种编码，fps 是浮点——
//!    29.969 与 29.97 其实是同一个 30fps 档位，但两个数字不相等。去重键带上
//!    原始 fps 时它们成了两个键，界面于是显示**两个 1080P**。
//! 2. **同清晰度优先留兼容性最好的编码**，不是码率最高的。AVC 所有播放器都能解，
//!    HEVC 省带宽但老设备可能不支持，AV1 支持面最窄。按码率排只是「碰巧对」。
//! 3. **纯音频站点不要走「最佳画质」兜底**。SoundCloud 的格式 height 全为 0，
//!    会被过滤干净，然后兜底造出一条叫「最佳画质」的音频——界面上看着像视频。

use std::collections::HashMap;

/// 界面上的一个可选项。
///
/// 字段名与前端 result 的键**逐字一致**（`formatId` / `quality` / `ext` …），
/// 改名不会有类型错误，只会让界面显示空白。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Format {
    pub format_id: String,
    pub quality: String,
    pub ext: String,
    pub filesize: i64,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub has_audio: bool,
    /// 内部排序用，输出前去掉。
    #[serde(skip)]
    tbr: f64,
    #[serde(skip)]
    codec_rank: i32,
}

/// info JSON 里本模块用到的字段子集。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct FmtInfo {
    #[serde(default)]
    pub formats: Vec<RawFormat>,
    #[serde(default)]
    pub duration: f64,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub filesize: i64,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub fps: f64,
    #[serde(default)]
    pub url: String,
}

/// `info.formats` 的单项。
///
/// `acodec` 用 `Option<String>`：TS / Go 侧靠「字段缺失」判断音视频一体
/// （渐进式 mp4 通常如此），而字符串 `"none"` 才表示无音轨。用 `String`
/// 会丢掉这个区别，导致所有无 `acodec` 的格式都被当成没有音轨。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct RawFormat {
    #[serde(default)]
    pub format_id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub vcodec: String,
    #[serde(default)]
    pub acodec: Option<String>,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub width: i32,
    #[serde(default)]
    pub fps: f64,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub video_ext: String,
    #[serde(default)]
    pub protocol: String,
    #[serde(default)]
    pub filesize: i64,
    #[serde(default)]
    pub filesize_approx: i64,
    #[serde(default)]
    pub tbr: f64,
    #[serde(default)]
    pub vbr: f64,
    #[serde(default)]
    pub abr: f64,
    #[serde(default)]
    pub quality_label: String,
    #[serde(default)]
    pub format_note: String,
}

/// 常见帧率档位。归一化到这个集合，避免浮点抖动把同一档位拆成两个。
const COMMON_FPS: [f64; 8] = [24.0, 25.0, 30.0, 48.0, 50.0, 60.0, 120.0, 144.0];

/// 把浮点帧率归到常见档位。
///
/// 用「取整到常见档位」而不是简单四舍五入：23.976→24、29.97→30、59.94→60，
/// 既保留「30fps 与 60fps 是两个不同选项」的能力，又不会因小数点抖动而分裂。
pub fn normalize_fps(fps: f64) -> i32 {
    if fps <= 0.0 {
        return 0;
    }
    for target in COMMON_FPS {
        // 容差 1：29.969 与 30 差 0.031
        if (fps - target).abs() <= 1.0 {
            return target as i32;
        }
    }
    fps.round() as i32
}

/// 编码兼容性排序：越小越优先。
pub fn codec_rank(vcodec: &str) -> i32 {
    let codec = vcodec.to_ascii_lowercase();
    if codec.starts_with("avc") || codec.starts_with("h264") {
        0
    } else if codec.starts_with("hev") || codec.starts_with("hvc") || codec.starts_with("h265") {
        1
    } else if codec.starts_with("av01") || codec.starts_with("av1") {
        2
    } else if codec.starts_with("vp9") || codec.starts_with("vp09") {
        3
    } else if codec.starts_with("vp8") {
        4
    } else {
        5
    }
}

/// 把高度与帧率转成人看的标签。
pub fn resolution_label(height: i32, fps: f64) -> String {
    let mut label = match height {
        h if h >= 2160 => "4K".to_string(),
        h if h >= 1440 => "2K".to_string(),
        h if h >= 1080 => "1080P".to_string(),
        h if h >= 720 => "720P".to_string(),
        h if h >= 480 => "480P".to_string(),
        h if h >= 360 => "360P".to_string(),
        h if h >= 240 => "240P".to_string(),
        h => format!("{h}P"),
    };
    if fps > 30.0 {
        // 必须保留原始浮点（33.7 而不是 33）：quality 是给人看的标签，
        // 取整会让界面显示的 fps 与后端记录的对不上
        label.push_str(&format!(" {fps}fps"));
    }
    label
}

/// 清洗站点自报的 `quality_label` / `format_note`。
///
/// 只接受能解析出「高度 P」形态的文案；纯数字、纯 WxH 一律丢弃——
/// 它们对用户没有意义，而且会让同一清晰度出现两种写法。
pub fn clean_quality_label(raw: &str) -> String {
    let text = raw.trim();
    if text.is_empty() {
        return String::new();
    }
    // 纯数字 / 纯 WxH：丢弃
    if text.chars().all(|c| c.is_ascii_digit()) {
        return String::new();
    }
    if is_wxh(text) {
        return String::new();
    }

    let Some(height) = parse_height(text) else {
        return String::new();
    };
    let fps = parse_fps(text).unwrap_or(0);

    let mut label = if height >= 2160 {
        "4K".to_string()
    } else if height >= 1440 {
        "2K".to_string()
    } else {
        format!("{height}P")
    };
    if fps > 30 {
        label.push_str(&format!(" {fps}fps"));
    }
    label
}

/// `1080x1920` 这种纯尺寸串。
fn is_wxh(text: &str) -> bool {
    let Some((w, h)) = text.split_once('x') else {
        return false;
    };
    let digits = |s: &str| (3..=4).contains(&s.len()) && s.chars().all(|c| c.is_ascii_digit());
    digits(w) && digits(h)
}

/// 从文案里找 `1080p` 形态的高度。
fn parse_height(text: &str) -> Option<i32> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let digits = &lower[start..i];
        if !(3..=4).contains(&digits.len()) {
            continue;
        }
        // 允许中间有空格，然后必须是 p
        let mut j = i;
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        if j < bytes.len() && bytes[j] == b'p' {
            return digits.parse().ok();
        }
    }
    None
}

/// 从文案里找 `1080p60` 形态的帧率。
fn parse_fps(text: &str) -> Option<i32> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'p' {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        // `_` 与空格都可能出现在 p 与帧率之间
        while j < bytes.len() && (bytes[j] == b'_' || bytes[j] == b' ') {
            j += 1;
        }
        let start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > start {
            // 后面可以跟 `fps`
            let digits = &lower[start..j];
            return digits.parse().ok();
        }
        i += 1;
    }
    None
}

/// 是否存在可选的纯音频格式。
///
/// 判据必须与音频列表的过滤条件**逐字一致**：两处不一致会出现
/// 「界面说没有音频、兜底又造了一条视频」的自相矛盾。
fn has_audio_only_format(formats: &[RawFormat]) -> bool {
    formats.iter().any(|f| {
        (f.vcodec == "none" || f.vcodec.is_empty())
            && f.acodec
                .as_deref()
                .is_some_and(|codec| !codec.is_empty() && codec != "none")
    })
}

/// 把 info JSON 转成界面可选的视频格式列表。
///
/// `is_youtube`：YouTube 只在流格式回退时才放开仅有的 m3u8 清晰度。
pub fn build_video_formats(info: &FmtInfo, is_youtube: bool) -> Vec<Format> {
    build_video_formats_with_manifests(info, is_youtube, false)
}

/// 带 manifest 开关的完整版本。
pub fn build_video_formats_with_manifests(
    info: &FmtInfo,
    is_youtube: bool,
    allow_youtube_manifests: bool,
) -> Vec<Format> {
    let is_m3u8 = |f: &RawFormat| f.protocol.contains("m3u8");

    // 不要求 vcodec 字段存在：X/Twitter 的 mp4 直链不带编解码信息
    let video_formats: Vec<&RawFormat> = info
        .formats
        .iter()
        .filter(|f| f.vcodec != "none" && f.height > 0)
        .collect();

    // 同一高度有直链时去掉 m3u8（直链下载更快更稳）
    let mut direct_heights: HashMap<i32, bool> = HashMap::new();
    for f in &video_formats {
        if !is_m3u8(f) {
            direct_heights.insert(f.height, true);
        }
    }

    let mut formats: Vec<Format> = Vec::new();
    for f in &video_formats {
        let has_direct = direct_heights.get(&f.height).copied().unwrap_or(false);
        if is_m3u8(f) && !((!is_youtube || allow_youtube_manifests) && !has_direct) {
            continue;
        }

        let mut filesize = f.filesize;
        if filesize == 0 {
            filesize = f.filesize_approx;
        }
        if filesize == 0 && info.duration > 0.0 {
            // 没有大小就按码率 × 时长估算：界面显示「未知大小」比显示估算值更糟，
            // 用户会以为下载有问题
            let mut bitrate = f.tbr;
            if bitrate == 0.0 {
                let mut audio = f.abr;
                if audio == 0.0 && f.acodec.as_deref().is_some_and(|c| c != "none") {
                    audio = 128.0;
                }
                bitrate = f.vbr + audio;
            }
            if bitrate > 0.0 {
                filesize = (bitrate * 1000.0 * info.duration / 8.0).floor() as i64;
            }
        }

        let mut label = clean_quality_label(&f.quality_label);
        if label.is_empty() {
            label = clean_quality_label(&f.format_note);
        }
        if label.is_empty() {
            label = resolution_label(f.height, f.fps);
        }

        let ext = if !f.ext.is_empty() {
            f.ext.clone()
        } else if !f.video_ext.is_empty() {
            f.video_ext.clone()
        } else {
            "mp4".to_string()
        };

        // acodec 缺失视为音视频一体（渐进式 mp4 通常如此），下载时不再额外合并音轨
        let has_audio = f.acodec.as_deref() != Some("none");

        formats.push(Format {
            format_id: f.format_id.clone(),
            quality: label,
            ext,
            filesize,
            width: f.width,
            height: f.height,
            fps: normalize_fps(f.fps),
            has_audio,
            tbr: f.tbr,
            codec_rank: codec_rank(&f.vcodec),
        });
    }

    // 排序决定「同一清晰度留哪一个」：先分辨率/帧率降序（展示顺序），
    // 同档位内按编码兼容性升序（AVC 优先），最后才比码率
    formats.sort_by(|a, b| {
        b.height
            .cmp(&a.height)
            .then(b.fps.cmp(&a.fps))
            .then(a.codec_rank.cmp(&b.codec_rank))
            .then(
                b.tbr
                    .partial_cmp(&a.tbr)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });

    // 同一清晰度只留一个。去重键用 height + **归一化** fps，
    // 而不是 quality 字符串：后者是给人看的，同一 height 可能有多种写法
    let mut seen: HashMap<(i32, i32), bool> = HashMap::new();
    formats.retain(|f| seen.insert((f.height, f.fps), true).is_none());

    // 兜底：站点没给可识别的分辨率时，交给 yt-dlp 自动选最佳格式。
    //
    // **纯音频站点不要走这里**：SoundCloud 的格式 height 全为 0，会被上面的
    // 过滤刷掉，然后兜底出一条叫「最佳画质」的音频——界面上看着像视频。
    if formats.is_empty()
        && !has_audio_only_format(&info.formats)
        && (!info.formats.is_empty() || !info.url.is_empty())
    {
        formats.push(Format {
            format_id: "bv*+ba/b".to_string(),
            quality: "最佳画质".to_string(),
            ext: if info.ext.is_empty() {
                "mp4".to_string()
            } else {
                info.ext.clone()
            },
            filesize: info.filesize,
            width: info.width,
            height: info.height,
            fps: info.fps as i32,
            has_audio: true,
            tbr: 0.0,
            codec_rank: 0,
        });
    }

    formats
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(id: &str, height: i32, fps: f64, vcodec: &str, acodec: Option<&str>) -> RawFormat {
        RawFormat {
            format_id: id.to_string(),
            vcodec: vcodec.to_string(),
            acodec: acodec.map(|c| c.to_string()),
            height,
            fps,
            ext: "mp4".to_string(),
            ..RawFormat::default()
        }
    }

    #[test]
    fn fps_is_normalized_to_common_buckets() {
        // 29.969 与 29.97 必须落进同一个桶，否则界面出现两个 1080P
        assert_eq!(normalize_fps(29.969), 30);
        assert_eq!(normalize_fps(29.97), 30);
        assert_eq!(normalize_fps(23.976), 24);
        assert_eq!(normalize_fps(59.94), 60);
        assert_eq!(normalize_fps(0.0), 0);
        // 30 与 60 仍是两个不同选项
        assert_ne!(normalize_fps(30.0), normalize_fps(60.0));
        // 非常见帧率四舍五入
        assert_eq!(normalize_fps(33.4), 33);
    }

    #[test]
    fn codec_rank_prefers_compatibility() {
        // AVC 最兼容，越靠前
        assert!(codec_rank("avc1.640028") < codec_rank("hev1.1.6"));
        assert!(codec_rank("hev1.1.6") < codec_rank("av01.0.08M"));
        assert!(codec_rank("av01.0.08M") < codec_rank("vp9"));
        assert_eq!(codec_rank("unknown"), 5);
    }

    #[test]
    fn resolution_labels_match_the_go_side() {
        assert_eq!(resolution_label(2160, 60.0), "4K 60fps");
        assert_eq!(resolution_label(1440, 30.0), "2K");
        // fps > 30 才追加，且保留原始浮点
        assert_eq!(resolution_label(1080, 30.0), "1080P");
        assert_eq!(resolution_label(1080, 33.7), "1080P 33.7fps");
        assert_eq!(resolution_label(144, 0.0), "144P");
    }

    #[test]
    fn cleans_site_reported_labels() {
        assert_eq!(clean_quality_label("1080p"), "1080P");
        assert_eq!(clean_quality_label("1080p60"), "1080P 60fps");
        assert_eq!(clean_quality_label("2160p"), "4K");
        assert_eq!(clean_quality_label("1440p"), "2K");
        // 纯数字与纯尺寸丢弃
        assert_eq!(clean_quality_label("1080"), "");
        assert_eq!(clean_quality_label("1920x1080"), "");
        assert_eq!(clean_quality_label("medium"), "");
        assert_eq!(clean_quality_label(""), "");
    }

    #[test]
    fn same_height_keeps_only_the_most_compatible_codec() {
        // bilibili 场景：同一 1080P 给 AVC/HEVC/AV1 三种编码，
        // AVC 码率不是最高的，但兼容性最好
        let info = FmtInfo {
            formats: vec![
                {
                    let mut f = raw("av1", 1080, 30.0, "av01", Some("none"));
                    f.tbr = 2000.0;
                    f
                },
                {
                    let mut f = raw("avc", 1080, 30.0, "avc1", Some("none"));
                    f.tbr = 1500.0;
                    f
                },
                {
                    let mut f = raw("hevc", 1080, 30.0, "hev1", Some("none"));
                    f.tbr = 1800.0;
                    f
                },
            ],
            duration: 60.0,
            ..FmtInfo::default()
        };
        let formats = build_video_formats(&info, false);
        assert_eq!(formats.len(), 1, "同清晰度只留一个");
        assert_eq!(formats[0].format_id, "avc", "应留最兼容的编码");
    }

    #[test]
    fn dedupe_uses_normalized_fps() {
        // 29.969 与 29.97 的 1080P 不该变成两条
        let info = FmtInfo {
            formats: vec![
                raw("a", 1080, 29.969, "avc1", Some("none")),
                raw("b", 1080, 29.97, "avc1", Some("none")),
            ],
            ..FmtInfo::default()
        };
        let formats = build_video_formats(&info, false);
        assert_eq!(formats.len(), 1, "两个 1080P 的根因没修好");
    }

    #[test]
    fn different_fps_stays_separate() {
        let info = FmtInfo {
            formats: vec![
                raw("a", 1080, 30.0, "avc1", Some("none")),
                raw("b", 1080, 60.0, "avc1", Some("none")),
            ],
            ..FmtInfo::default()
        };
        let formats = build_video_formats(&info, false);
        assert_eq!(formats.len(), 2, "30 与 60 是两个不同选项");
        // 帧率高的排前面
        assert_eq!(formats[0].fps, 60);
    }

    #[test]
    fn absent_acodec_means_has_audio() {
        // 渐进式 mp4 常常没有 acodec 字段，那是「音视频一体」
        let info = FmtInfo {
            formats: vec![raw("progressive", 720, 30.0, "avc1", None)],
            ..FmtInfo::default()
        };
        let formats = build_video_formats(&info, false);
        assert_eq!(formats.len(), 1);
        assert!(formats[0].has_audio, "acodec 缺失应视为有音轨");

        // 显式 "none" 才是无音轨
        let info = FmtInfo {
            formats: vec![raw("videoonly", 720, 30.0, "avc1", Some("none"))],
            ..FmtInfo::default()
        };
        assert!(!build_video_formats(&info, false)[0].has_audio);
    }

    #[test]
    fn estimates_filesize_from_bitrate() {
        let info = FmtInfo {
            formats: vec![{
                let mut f = raw("a", 1080, 30.0, "avc1", Some("none"));
                f.tbr = 800.0;
                f
            }],
            duration: 100.0,
            ..FmtInfo::default()
        };
        let formats = build_video_formats(&info, false);
        // 800 kbps × 100 s / 8 = 10000 KB = 10,000,000 字节
        assert_eq!(formats[0].filesize, 10_000_000);
    }

    #[test]
    fn prefers_direct_url_over_m3u8_of_the_same_height() {
        let mut m3u8 = raw("m3u8", 720, 30.0, "avc1", Some("none"));
        m3u8.protocol = "m3u8_native".to_string();
        let info = FmtInfo {
            formats: vec![m3u8, raw("direct", 720, 30.0, "avc1", Some("none"))],
            ..FmtInfo::default()
        };
        let formats = build_video_formats(&info, false);
        assert_eq!(formats.len(), 1);
        assert_eq!(formats[0].format_id, "direct");
    }

    #[test]
    fn youtube_manifests_only_when_allowed_and_nothing_else() {
        let mut m3u8 = raw("m3u8", 720, 30.0, "avc1", Some("none"));
        m3u8.protocol = "m3u8_native".to_string();
        let info = FmtInfo {
            formats: vec![m3u8.clone()],
            ..FmtInfo::default()
        };

        // 默认不放开：m3u8 被过滤掉，只剩兜底的「最佳画质」一条
        // （与 Go 行为一致：过滤后为空且不是纯音频站点 → 兜底）
        let filtered = build_video_formats(&info, true);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].format_id, "bv*+ba/b");

        // 回退时放开：直接用那条 m3u8，不走兜底
        let allowed = build_video_formats_with_manifests(&info, true, true);
        assert_eq!(allowed.len(), 1);
        assert_eq!(allowed[0].format_id, "m3u8");
    }

    #[test]
    fn audio_only_sites_do_not_get_a_fake_best_quality() {
        // SoundCloud：height 全为 0，但有纯音频格式 → 视频列表应为空，
        // 由音频栏展示，而不是造一条叫「最佳画质」的音频
        let info = FmtInfo {
            formats: vec![RawFormat {
                format_id: "a".to_string(),
                vcodec: "none".to_string(),
                acodec: Some("mp4a".to_string()),
                ..RawFormat::default()
            }],
            duration: 180.0,
            ..FmtInfo::default()
        };
        assert!(
            build_video_formats(&info, false).is_empty(),
            "纯音频站点不该有视频选项"
        );
    }

    #[test]
    fn falls_back_to_best_quality_when_nothing_is_recognizable() {
        let info = FmtInfo {
            formats: vec![RawFormat {
                format_id: "x".to_string(),
                ..RawFormat::default()
            }],
            ..FmtInfo::default()
        };
        let formats = build_video_formats(&info, false);
        assert_eq!(formats.len(), 1);
        assert_eq!(formats[0].format_id, "bv*+ba/b");
        assert_eq!(formats[0].quality, "最佳画质");
    }

    #[test]
    fn empty_input_yields_empty_list_not_a_fallback() {
        // 完全没有格式、也没有 URL：不该凭空造一条
        let formats = build_video_formats(&FmtInfo::default(), false);
        assert!(formats.is_empty());
    }

    #[test]
    fn serializes_with_camel_case_keys() {
        // 前端直接读这些键，改成 snake_case 会让界面显示空白
        let info = FmtInfo {
            formats: vec![raw("a", 720, 30.0, "avc1", None)],
            ..FmtInfo::default()
        };
        let json = serde_json::to_string(&build_video_formats(&info, false)).unwrap();
        for key in [
            "\"formatId\"",
            "\"quality\"",
            "\"ext\"",
            "\"filesize\"",
            "\"hasAudio\"",
        ] {
            assert!(json.contains(key), "缺少 {key}：{json}");
        }
        // 内部排序字段不该出现在输出里
        assert!(!json.contains("tbr"));
        assert!(!json.contains("codecRank"));
    }
}
