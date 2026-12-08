//! 把 yt-dlp 的 info JSON 组装成界面的解析结果。
//!
//! 对应 `app/internal/parse/parse.go` 的 `buildInfo` 及其子构建函数。
//!
//! # 为什么单独一层
//!
//! 「解析」有两半：**跑进程拿 JSON**（I/O，见 [`crate::parse_run`]）与
//! **把 JSON 变成界面要的东西**（纯逻辑）。拆开之后纯逻辑那半可以用手写 JSON
//! 覆盖边界情况，不必每次都起子进程。

use crate::parse_errors::{is_douyin, is_kuaishou, is_youtube};
use crate::parse_formats::{FmtInfo, RawFormat, build_video_formats_with_manifests};

/// yt-dlp 的 JSON 里大量字段会是 `null`。
///
/// **这是跑真实链接才发现的**：手写 fixture 里字段总是有值，而线上
/// `"vcodec": null`、`"filesize": null`、`"subtitles": null` 随处可见。
/// Go 的 `encoding/json` 把 null 解成零值，Rust 的 serde 会直接报错——
/// 于是「解析成功但界面报 JSON 无法解析」。
///
/// 这些小函数就是那层兼容：null 与缺失一律当零值。
mod null_as_default {
    use serde::Deserialize;

    pub fn string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
        Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
    }

    pub fn i32<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i32, D::Error> {
        Ok(Option::<i32>::deserialize(d)?.unwrap_or_default())
    }

    pub fn i64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
        Ok(Option::<i64>::deserialize(d)?.unwrap_or_default())
    }

    pub fn f64<'de, D: serde::Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
        Ok(Option::<f64>::deserialize(d)?.unwrap_or_default())
    }

    pub fn vec<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
    where
        D: serde::Deserializer<'de>,
        T: Deserialize<'de>,
    {
        Ok(Option::<Vec<T>>::deserialize(d)?.unwrap_or_default())
    }

    pub fn map<'de, D, V>(d: D) -> Result<std::collections::BTreeMap<String, V>, D::Error>
    where
        D: serde::Deserializer<'de>,
        V: Deserialize<'de>,
    {
        Ok(Option::<std::collections::BTreeMap<String, V>>::deserialize(d)?.unwrap_or_default())
    }
}

/// yt-dlp 的 info JSON（只取用到的字段）。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct RawInfo {
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub id: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub title: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub description: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub thumbnail: String,
    #[serde(default, deserialize_with = "null_as_default::f64")]
    pub duration: f64,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub uploader: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub webpage_url: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub ext: String,
    #[serde(default, deserialize_with = "null_as_default::vec")]
    pub formats: Vec<RawFormatEntry>,
    #[serde(default, deserialize_with = "null_as_default::map")]
    pub subtitles: std::collections::BTreeMap<String, RawSubtitle>,
    /// **自动生成**的字幕。
    ///
    /// 与 `subtitles` 分开：自动字幕是机器转录，可能不准，且几乎每个 YouTube
    /// 视频都有几十种语言。混在一起会让真正人工校对的字幕被一百多条机器翻译
    /// 挤到看不见。
    #[serde(default, deserialize_with = "null_as_default::map")]
    pub automatic_captions: std::collections::BTreeMap<String, RawSubtitle>,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub track: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub artist: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub album: String,
    #[serde(default, deserialize_with = "null_as_default::i32")]
    pub release_year: i32,
    /// `is_live` / `is_upcoming` / `not_live`。
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub live_status: String,
}

/// `formats` 的单项。
///
/// 比 [`RawFormat`] 少几个展示字段、多 `language` / `audio_ext`：
/// 音轨与音频格式要靠它们区分。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct RawFormatEntry {
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub format_id: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub format_note: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub ext: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub audio_ext: String,
    // `"vcodec": null` 在线上随处可见（直链、纯音频）。Go 解成零值，
    // serde 默认会报错——这个 bug 是跑真实链接时才暴露的。
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub vcodec: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub acodec: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub protocol: String,
    #[serde(default, deserialize_with = "null_as_default::string")]
    pub language: String,
    #[serde(default, deserialize_with = "null_as_default::i32")]
    pub height: i32,
    #[serde(default, deserialize_with = "null_as_default::i32")]
    pub width: i32,
    #[serde(default, deserialize_with = "null_as_default::f64")]
    pub fps: f64,
    #[serde(default, deserialize_with = "null_as_default::f64")]
    pub abr: f64,
    #[serde(default, deserialize_with = "null_as_default::f64")]
    pub tbr: f64,
    #[serde(default, deserialize_with = "null_as_default::i64")]
    pub filesize: i64,
    #[serde(default, deserialize_with = "null_as_default::i64")]
    pub filesize_approx: i64,
}

/// 一条字幕。
///
/// yt-dlp 给的是 `{lang: [{ext, url, name}, ...]}` —— **数组**，每种格式一项；
/// 个别站点给对象。两种都接受，取第一项的可读字段。
#[derive(Debug, Clone, Default)]
pub struct RawSubtitle {
    pub name: String,
    pub url: String,
}

impl<'de> serde::Deserialize<'de> for RawSubtitle {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        use serde::de::Error as _;

        // Value 的 deserialize 由 trait 提供，这里显式用全路径，
        // 免得再引入一个只有一行作用域的 use
        let value = <serde_json::Value as serde::Deserialize>::deserialize(deserializer)?;
        // 取第一项：数组取首元素，对象直接用
        let object = match value {
            serde_json::Value::Object(map) => map,
            serde_json::Value::Array(mut items) => {
                if items.is_empty() {
                    return Ok(Self::default());
                }
                match items.remove(0) {
                    serde_json::Value::Object(map) => map,
                    _ => return Ok(Self::default()),
                }
            }
            serde_json::Value::Null => return Ok(Self::default()),
            other => {
                return Err(D::Error::custom(format!(
                    "字幕字段既不是对象也不是数组：{other}"
                )));
            }
        };

        let pick = |key: &str| -> String {
            object
                .get(key)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        };
        Ok(Self {
            name: pick("name"),
            url: pick("url"),
        })
    }
}

/// 界面上的解析结果。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub id: String,
    pub title: String,
    pub description: String,
    pub thumbnail: String,
    pub duration: f64,
    pub uploader: String,
    pub webpage_url: String,
    pub formats: Vec<crate::parse_formats::Format>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub audio_tracks: Vec<AudioTrack>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<Subtitle>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub audio_formats: Vec<AudioFormat>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub automatic_captions: Vec<Subtitle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub music: Option<MusicInfo>,
    pub is_youtube: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parse_notice: String,
}

/// YouTube 的多音轨。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioTrack {
    pub id: String,
    pub name: String,
    pub language: String,
    /// 该音轨对应的 format id。**必须带**：下载时靠它拼选择器，
    /// 少了它用户选的语言完全不起作用，而且没有任何提示。
    pub format_id: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_m3u8: bool,
}

/// 一条字幕。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Subtitle {
    pub language: String,
    pub name: String,
    pub url: String,
}

/// 纯音频格式。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioFormat {
    pub format_id: String,
    pub quality: String,
    pub ext: String,
    pub filesize: i64,
    pub abr: f64,
    pub acodec: String,
}

/// 「这是一首歌」的识别结果。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicInfo {
    pub is_music: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub track: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub artist: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub album: String,
    #[serde(skip_serializing_if = "is_zero")]
    pub year: i32,
}

fn is_zero(value: &i32) -> bool {
    *value == 0
}

/// 组装结果。
///
/// `fallback_url` 是调用方传进来的原始链接（info 里没给 webpage_url 时用它）。
pub fn build_info(raw: &RawInfo, page_url: &str, allow_manifests: bool) -> VideoInfo {
    let youtube = is_youtube(page_url);

    // 格式列表走纯逻辑（与前端/Go 有对拍）
    let fmt_info = FmtInfo {
        formats: raw
            .formats
            .iter()
            .map(|f| RawFormat {
                format_id: f.format_id.clone(),
                vcodec: f.vcodec.clone(),
                // 空字符串与「缺失」在 formats 侧都表示「有音轨」，
                // 显式 "none" 才是无音轨
                acodec: Some(f.acodec.clone()),
                height: f.height,
                width: f.width,
                fps: f.fps,
                ext: f.ext.clone(),
                protocol: f.protocol.clone(),
                filesize: f.filesize,
                filesize_approx: f.filesize_approx,
                tbr: f.tbr,
                abr: f.abr,
                format_note: f.format_note.clone(),
                ..RawFormat::default()
            })
            .collect(),
        duration: raw.duration,
        ext: raw.ext.clone(),
        ..FmtInfo::default()
    };
    let formats = build_video_formats_with_manifests(&fmt_info, youtube, allow_manifests);

    let mut info = VideoInfo {
        id: raw.id.clone(),
        title: if raw.title.is_empty() {
            "未知标题".to_string()
        } else {
            raw.title.clone()
        },
        description: raw.description.clone(),
        thumbnail: raw.thumbnail.clone(),
        duration: raw.duration,
        uploader: raw.uploader.clone(),
        webpage_url: if raw.webpage_url.is_empty() {
            page_url.to_string()
        } else {
            raw.webpage_url.clone()
        },
        formats,
        is_youtube: youtube,
        ..VideoInfo::default()
    };

    if youtube {
        info.audio_tracks = build_audio_tracks(&raw.formats);
        info.audio_formats = build_audio_formats(&raw.formats);
    }
    // 非 YouTube 的纯音频站点（SoundCloud / Bandcamp / 音乐平台）也要能选音频。
    //
    // 修之前真实存在的问题：这里原本只有 `if youtube`，于是 SoundCloud 这类
    // **只有音频格式**的站点 —— 视频列表被过滤空、走兜底产出一条「最佳画质」
    // 的假视频，而 audioFormats 是空的：界面上既选不到音频，又把一首歌说成视频。
    if !youtube && info.audio_formats.is_empty() {
        info.audio_formats = build_audio_formats(&raw.formats);
    }

    info.subtitles = build_subtitles(&raw.subtitles);
    info.automatic_captions = build_subtitles(&raw.automatic_captions);
    // 音乐元数据要能覆盖「IsMusic=false 但有字段」的情形，
    // 所以先算再按 is_music 决定挂不挂
    info.music = build_music(raw);

    info
}

/// 判断一条链接是不是歌曲。
///
/// 两层判据，**先看站点元数据，再看格式形态**：
///
/// 1. yt-dlp 给出 `track` / `artist`（SoundCloud、Bandcamp、YouTube Music）——
///    站点自报的，最可信。
/// 2. 否则看格式：**全部**格式都没有视频流且至少有一条音频。排除直播——
///    否则「正在直播的音频电台」也会被算成歌曲。
///
/// 只凭扩展名判断（`ext == "m4a"`）不够：YouTube 的纯音频轨也是 m4a，
/// 但那条链接整体仍然是视频。
fn build_music(raw: &RawInfo) -> Option<MusicInfo> {
    if !raw.live_status.is_empty() && raw.live_status != "not_live" {
        return None;
    }

    let mut music = MusicInfo {
        is_music: false,
        track: raw.track.trim().to_string(),
        artist: raw.artist.trim().to_string(),
        album: raw.album.trim().to_string(),
        year: raw.release_year,
    };

    if !music.track.is_empty() || !music.artist.is_empty() {
        music.is_music = true;
        return Some(music);
    }

    let mut audio_only = false;
    for format in &raw.formats {
        match format.vcodec.as_str() {
            "none" | "" => {
                if !format.acodec.is_empty() && format.acodec != "none" {
                    audio_only = true;
                }
            }
            // 存在任何一条带视频流的格式 → 这是视频
            _ => return None,
        }
    }
    if !audio_only {
        return None;
    }
    music.is_music = true;
    // 站点没给曲名时退回标题，前端就不用为「有歌但没曲名」写分支
    music.track = raw.title.trim().to_string();
    Some(music)
}

/// 提取多音轨。
///
/// 两种形态：
/// * 多个语言的 m3u8 音轨 → 每种语言取最高分辨率那条
/// * 否则从纯音频格式里按语言取码率最高的
fn build_audio_tracks(formats: &[RawFormatEntry]) -> Vec<AudioTrack> {
    use std::collections::BTreeMap;

    let mut m3u8_best: BTreeMap<String, &RawFormatEntry> = BTreeMap::new();
    for format in formats {
        if !format.protocol.contains("m3u8") || format.language.is_empty() {
            continue;
        }
        m3u8_best
            .entry(format.language.clone())
            .and_modify(|current| {
                if format.height > current.height {
                    *current = format;
                }
            })
            .or_insert(format);
    }

    if m3u8_best.len() > 1 {
        // BTreeMap 已经按语言码排好：Go 版在这里显式排序，因为 map 迭代随机；
        // 否则界面每次刷新都会换顺序。
        return m3u8_best
            .into_iter()
            .map(|(lang, format)| AudioTrack {
                id: lang.clone(),
                name: lang_name(&lang),
                language: lang,
                format_id: format.format_id.clone(),
                is_m3u8: true,
            })
            .collect();
    }

    let mut lang_best: BTreeMap<String, &RawFormatEntry> = BTreeMap::new();
    for format in formats {
        if format.vcodec != "none" || format.acodec.is_empty() || format.acodec == "none" {
            continue;
        }
        if format.language.is_empty() {
            continue;
        }
        lang_best
            .entry(format.language.clone())
            .and_modify(|current| {
                if format.abr > current.abr {
                    *current = format;
                }
            })
            .or_insert(format);
    }
    lang_best
        .into_iter()
        .map(|(lang, format)| AudioTrack {
            id: lang.clone(),
            name: lang_name(&lang),
            language: lang,
            format_id: format.format_id.clone(),
            is_m3u8: false,
        })
        .collect()
}

/// 提取纯音频格式（按码率降序，最多 6 条）。
fn build_audio_formats(formats: &[RawFormatEntry]) -> Vec<AudioFormat> {
    let mut out: Vec<AudioFormat> = Vec::new();
    // 同码率只留一条：同一码率不同编码对用户没有区别，重复项只会拉长列表
    let mut seen_abr: Vec<f64> = Vec::new();

    for format in formats {
        if format.vcodec != "none" || format.acodec.is_empty() || format.acodec == "none" {
            continue;
        }
        if seen_abr.contains(&format.abr) {
            continue;
        }
        seen_abr.push(format.abr);

        let quality = if format.abr > 0.0 {
            format!("{:.0}kbps", format.abr)
        } else {
            format.format_note.clone()
        };
        let ext = if !format.ext.is_empty() {
            format.ext.clone()
        } else if !format.audio_ext.is_empty() {
            format.audio_ext.clone()
        } else {
            "m4a".to_string()
        };
        let filesize = if format.filesize != 0 {
            format.filesize
        } else {
            format.filesize_approx
        };

        out.push(AudioFormat {
            format_id: format.format_id.clone(),
            quality,
            ext,
            filesize,
            abr: format.abr,
            acodec: format.acodec.clone(),
        });
    }

    // 降序 + 稳定（同码率保留原顺序）
    out.sort_by(|a, b| {
        b.abr
            .partial_cmp(&a.abr)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out.truncate(6);
    out
}

/// 把 yt-dlp 的 `subtitles` 对象转成列表。
fn build_subtitles(subs: &std::collections::BTreeMap<String, RawSubtitle>) -> Vec<Subtitle> {
    // BTreeMap 天然按语言码排序：Go 版显式排序，因为 map 迭代随机。
    subs.iter()
        // `live_chat` 不是字幕：直播录播里 yt-dlp 把聊天回放放在 subtitles 下，
        // 它是需要播放器渲染的 JSON，不是可读文本——列出来只会让用户下了个打不开的文件。
        .filter(|(lang, _)| lang.as_str() != "live_chat")
        .map(|(lang, sub)| Subtitle {
            language: lang.clone(),
            name: if sub.name.is_empty() {
                lang.clone()
            } else {
                sub.name.clone()
            },
            url: sub.url.clone(),
        })
        .collect()
}

/// 语言代码 → 可读名称。
///
/// 只覆盖常见语言；未命中时用大写代码——总比空白好。
pub fn lang_name(code: &str) -> String {
    let name = match code {
        "ja" => "日本語",
        "en" => "English",
        "zh" => "中文(原始)",
        "zh-Hans" => "中文(简体)",
        "zh-Hant" => "中文(繁體)",
        "zh-CN" => "中文(简体)",
        "zh-TW" => "中文(繁體)",
        "zh-HK" => "中文(香港)",
        "ko" => "한국어",
        "fr" => "Français",
        "de" => "Deutsch",
        "es" => "Español",
        "pt" => "Português",
        "ru" => "Русский",
        other => return other.to_uppercase(),
    };
    name.to_string()
}

/// 判断链接属于哪个平台（界面显示与解析分流都用）。
pub fn platform_of(url: &str) -> &'static str {
    if is_youtube(url) {
        "youtube"
    } else if is_douyin(url) {
        "douyin"
    } else if is_kuaishou(url) {
        "kuaishou"
    } else {
        "other"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> RawInfo {
        serde_json::from_str(json).expect("fixture 应是合法 info JSON")
    }

    #[test]
    fn parses_subtitles_in_both_shapes() {
        // yt-dlp 给数组：每种格式一项
        let raw = parse(
            r#"{"subtitles": {"en": [{"ext":"vtt","url":"https://x/en.vtt","name":"English"}]}}"#,
        );
        let subs = build_subtitles(&raw.subtitles);
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].language, "en");
        assert_eq!(subs[0].url, "https://x/en.vtt");

        // 个别站点给对象
        let raw = parse(r#"{"subtitles": {"ja": {"url":"https://x/ja.vtt","name":"日本語"}}}"#);
        let subs = build_subtitles(&raw.subtitles);
        assert_eq!(subs[0].url, "https://x/ja.vtt");
    }

    #[test]
    fn live_chat_is_not_a_subtitle() {
        // 聊天回放是给播放器渲染的 JSON，不是可读文本
        let raw = parse(
            r#"{"subtitles": {"live_chat": [{"url":"https://x/chat.json"}], "en": [{"url":"https://x/en.vtt"}]}}"#,
        );
        let subs = build_subtitles(&raw.subtitles);
        assert_eq!(subs.len(), 1);
        assert_eq!(subs[0].language, "en");
    }

    #[test]
    fn subtitles_are_sorted_by_language() {
        let raw = parse(
            r#"{"subtitles": {"zh-Hans": [{"url":"z"}], "en": [{"url":"e"}], "ja": [{"url":"j"}]}}"#,
        );
        let subs = build_subtitles(&raw.subtitles);
        let langs: Vec<_> = subs.iter().map(|s| s.language.as_str()).collect();
        // 顺序必须稳定：map 迭代随机会让界面每次刷新都换顺序
        assert_eq!(langs, ["en", "ja", "zh-Hans"]);
    }

    #[test]
    fn missing_subtitle_name_falls_back_to_code() {
        let raw = parse(r#"{"subtitles": {"ko": [{"url":"https://x/ko.vtt"}]}}"#);
        let subs = build_subtitles(&raw.subtitles);
        assert_eq!(subs[0].name, "ko");
    }

    #[test]
    fn audio_formats_are_sorted_deduped_and_capped() {
        let mut formats = Vec::new();
        for abr in [64.0, 128.0, 256.0, 320.0, 128.0, 48.0, 96.0] {
            formats.push(RawFormatEntry {
                format_id: format!("a{abr}"),
                vcodec: "none".to_string(),
                acodec: "mp4a".to_string(),
                abr,
                ext: "m4a".to_string(),
                ..RawFormatEntry::default()
            });
        }
        let out = build_audio_formats(&formats);
        // 最多 6 条
        assert!(out.len() <= 6, "{}", out.len());
        // 降序
        let abrs: Vec<f64> = out.iter().map(|a| a.abr).collect();
        let mut sorted = abrs.clone();
        sorted.sort_by(|a, b| b.partial_cmp(a).unwrap());
        assert_eq!(abrs, sorted);
        // 同码率只留一条
        assert_eq!(out.iter().filter(|a| a.abr == 128.0).count(), 1);
    }

    #[test]
    fn audio_format_quality_shows_kbps() {
        let formats = vec![RawFormatEntry {
            format_id: "a".to_string(),
            vcodec: "none".to_string(),
            acodec: "mp4a".to_string(),
            abr: 128.4,
            ..RawFormatEntry::default()
        }];
        let out = build_audio_formats(&formats);
        assert_eq!(out[0].quality, "128kbps");
        // 缺 ext 时退回 m4a
        assert_eq!(out[0].ext, "m4a");
    }

    #[test]
    fn music_detects_from_site_metadata() {
        let raw = parse(r#"{"track":"Song","artist":"Band","album":"LP","release_year":2020}"#);
        let music = build_music(&raw).expect("有 track/artist 就是歌曲");
        assert!(music.is_music);
        assert_eq!(music.track, "Song");
        assert_eq!(music.year, 2020);
    }

    #[test]
    fn music_detects_from_audio_only_formats() {
        // SoundCloud 这类：站点没给 track，全部格式都没有视频流
        let raw = parse(
            r#"{"title":"Some Song","formats":[{"vcodec":"none","acodec":"mp4a","abr":128}]}"#,
        );
        let music = build_music(&raw).expect("纯音频应识别为歌曲");
        assert!(music.is_music);
        // 没给曲名时退回标题
        assert_eq!(music.track, "Some Song");
    }

    #[test]
    fn video_with_any_video_stream_is_not_music() {
        let raw = parse(
            r#"{"title":"V","formats":[{"vcodec":"none","acodec":"mp4a"},{"vcodec":"avc1","acodec":"none","height":1080}]}"#,
        );
        assert!(build_music(&raw).is_none(), "存在视频流就是视频");
    }

    #[test]
    fn live_streams_are_not_music() {
        // 正在直播的音频电台不该被当成歌曲
        let raw =
            parse(r#"{"live_status":"is_live","formats":[{"vcodec":"none","acodec":"mp4a"}]}"#);
        assert!(build_music(&raw).is_none());
    }

    #[test]
    fn audio_tracks_pick_best_m3u8_per_language() {
        let raw = parse(
            r#"{"formats":[
                {"format_id":"a-low","protocol":"m3u8_native","language":"en","height":0},
                {"format_id":"a-high","protocol":"m3u8_native","language":"en","height":720},
                {"format_id":"j","protocol":"m3u8_native","language":"ja","height":480}
            ]}"#,
        );
        let tracks = build_audio_tracks(&raw.formats);
        assert_eq!(tracks.len(), 2);
        // 排序稳定（按语言码）
        assert_eq!(tracks[0].language, "en");
        // 每种语言取最高分辨率那条
        assert_eq!(tracks[0].format_id, "a-high");
        assert!(tracks[0].is_m3u8);
        assert_eq!(tracks[1].name, "日本語");
    }

    #[test]
    fn audio_tracks_fall_back_to_highest_bitrate() {
        let raw = parse(
            r#"{"formats":[
                {"format_id":"en-low","vcodec":"none","acodec":"mp4a","language":"en","abr":64},
                {"format_id":"en-high","vcodec":"none","acodec":"mp4a","language":"en","abr":192},
                {"format_id":"ja","vcodec":"none","acodec":"mp4a","language":"ja","abr":128}
            ]}"#,
        );
        let tracks = build_audio_tracks(&raw.formats);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].format_id, "en-high");
        assert!(!tracks[0].is_m3u8);
    }

    #[test]
    fn build_info_uses_fallback_url_and_title() {
        let raw = parse(r#"{"formats":[{"format_id":"a","vcodec":"avc1","height":720}]}"#);
        let info = build_info(&raw, "https://example.com/v", false);
        assert_eq!(info.title, "未知标题");
        assert_eq!(info.webpage_url, "https://example.com/v");
        assert!(!info.is_youtube);
    }

    #[test]
    fn non_youtube_audio_only_site_still_gets_audio_formats() {
        // 这是修过的真实问题：原来只有 YouTube 分支才填 audioFormats，
        // 于是 SoundCloud 既选不到音频、又被兜底成一条假视频
        let raw = parse(
            r#"{"title":"Song","formats":[{"format_id":"a","vcodec":"none","acodec":"mp4a","abr":128}]}"#,
        );
        let info = build_info(&raw, "https://soundcloud.com/x/y", false);
        assert!(!info.audio_formats.is_empty(), "纯音频站点必须有音频选项");
        assert!(info.music.is_some(), "且应识别为歌曲");
    }

    #[test]
    fn serializes_with_camel_case_keys() {
        let raw = parse(
            r#"{"id":"x","title":"T","formats":[{"format_id":"a","vcodec":"avc1","height":720}]}"#,
        );
        let info = build_info(&raw, "https://youtu.be/x", false);
        let json = serde_json::to_string(&info).unwrap();
        for key in ["\"webpageUrl\"", "\"isYoutube\"", "\"formats\""] {
            assert!(json.contains(key), "缺少 {key}：{json}");
        }
        // 空的可选字段不应出现
        assert!(!json.contains("audioTracks"), "{json}");
    }

    #[test]
    fn platform_detection_matches_the_parsers() {
        assert_eq!(platform_of("https://youtu.be/x"), "youtube");
        assert_eq!(platform_of("https://v.douyin.com/x"), "douyin");
        assert_eq!(platform_of("https://v.kuaishou.com/x"), "kuaishou");
        assert_eq!(platform_of("https://example.com/x"), "other");
    }

    #[test]
    fn lang_names_cover_common_codes_and_fall_back() {
        assert_eq!(lang_name("zh-Hans"), "中文(简体)");
        assert_eq!(lang_name("de"), "Deutsch");
        // 未命中：大写代码，总比空白好
        assert_eq!(lang_name("xx"), "XX");
    }
}
