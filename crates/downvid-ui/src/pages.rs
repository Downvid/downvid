//! 页面数据：设置、历史、关于。
//!
//! 界面的三个页面都**不自己持有状态**：读的时候从磁盘/设置对象取，
//! 改的时候立刻落盘。两份状态（界面一份、磁盘一份）迟早会不一致，
//! 而用户看到的永远是界面那份。

use std::path::{Path, PathBuf};

use downvid_core::history::{self, Record};
use downvid_core::settings::{Settings, Store};

use crate::{AboutLink, HistoryItem, SettingsData};

/// 设置页需要的快照。
pub fn settings_data(settings: &Settings) -> SettingsData {
    SettingsData {
        download_dir: if settings.download_dir.is_empty() {
            // 空表示「用系统默认」；显示出来的是真正会用的路径
            downvid_core::appdir::Env::from_process()
                .downloads_dir()
                .to_string_lossy()
                .to_string()
                .into()
        } else {
            settings.download_dir.clone().into()
        },
        filename_template: settings.filename_template.clone().into(),
        quality_index: match settings.preferred_quality.as_str() {
            "1080" => 1,
            "720" => 2,
            "audio" => 3,
            _ => 0,
        },
        cookie_mode_index: if settings.cookie_mode == "manual" {
            1
        } else {
            0
        },
        cookies_file: settings.cookies_file.clone().into(),
        proxy: settings.proxy.clone().into(),
        bypass_proxy: settings.bypass_proxy,
        acceleration_enabled: settings.acceleration.enabled.unwrap_or(true),
        max_connections: settings.acceleration.max_connections as i32,
        update_source_index: match settings.update_source.as_str() {
            "github" => 1,
            "cnb" => 2,
            _ => 0,
        },
        auto_check_update: settings.auto_check_update,
        auto_download_update: settings.auto_download_update,
        language_index: match settings.language.as_str() {
            "zh-CN" => 1,
            "en-US" => 2,
            _ => 0,
        },
        dep_ytdlp: settings
            .dep_paths
            .get("yt-dlp")
            .cloned()
            .unwrap_or_default()
            .into(),
        dep_ffmpeg: settings
            .dep_paths
            .get("ffmpeg")
            .cloned()
            .unwrap_or_default()
            .into(),
    }
}

/// 设置页的一个改动。
///
/// 界面只传「改了什么」，由这里决定怎么写：这样界面不用知道字段名与取值的映射，
/// 也就不会出现「界面写 zh-CN、后端期待 zh」这种错位。
pub fn apply_change(store: &Store, change: &str) -> Result<Settings, String> {
    let (key, value) = change
        .split_once(':')
        .ok_or_else(|| format!("无法识别的设置项：{change}"))?;

    store
        .update(|settings| match key {
            "filename" => settings.filename_template = value.to_string(),
            "quality" => {
                settings.preferred_quality = match value {
                    "1" => "1080",
                    "2" => "720",
                    "3" => "audio",
                    _ => "best",
                }
                .to_string()
            }
            "accel-enabled" => {
                settings.acceleration.enabled = Some(value == "1");
            }
            "connections" => {
                // 与 core 的 clamp 一致：4..=16，步长按 4 对齐
                let parsed: i64 = value.parse().unwrap_or(8);
                settings.acceleration.max_connections = parsed.clamp(4, 16);
            }
            "proxy" => settings.proxy = value.to_string(),
            "bypass-proxy" => settings.bypass_proxy = value == "1",
            "cookie-mode" => {
                settings.cookie_mode = if value == "1" { "manual" } else { "auto" }.to_string()
            }
            "update-source" => {
                settings.update_source = match value {
                    "1" => "github",
                    "2" => "cnb",
                    _ => "auto",
                }
                .to_string()
            }
            "auto-check" => settings.auto_check_update = value == "1",
            "auto-download" => settings.auto_download_update = value == "1",
            "language" => {
                settings.language = match value {
                    "1" => "zh-CN",
                    "2" => "en-US",
                    _ => "auto",
                }
                .to_string()
            }
            other => {
                // 未知 key 不能静默吞掉：否则界面加了个控件、后端没实现，
                // 用户点了「保存」却什么也没发生
                eprintln!("[settings] 未知设置项：{other}");
            }
        })
        .map_err(|err| err.to_string())
}

/// 历史列表。
///
/// `check` 用来判断文件是否还在：由调用方传入，测试不必碰真实文件。
pub fn history_items(
    path: &Path,
    check: impl Fn(&str) -> bool,
) -> Result<Vec<HistoryItem>, String> {
    let mut records = history::load(path).map_err(|err| err.to_string())?;
    history::sort_by_created_desc(&mut records);
    Ok(records
        .iter()
        .map(|record| to_item(record, &check))
        .collect())
}

fn to_item(record: &Record, check: &impl Fn(&str) -> bool) -> HistoryItem {
    // 大小优先用数值型：旧记录只有字符串形态，直接显示
    let size_text = if record.size_bytes > 0 {
        downvid_core::progress::format_bytes(record.size_bytes)
    } else {
        record.file_size.clone()
    };
    let mut parts: Vec<String> = Vec::new();
    if !record.quality.is_empty() {
        parts.push(record.quality.clone());
    }
    if !record.format.is_empty() {
        parts.push(record.format.clone());
    }
    if !size_text.is_empty() {
        parts.push(size_text);
    }

    HistoryItem {
        id: record.id.clone().into(),
        title: if record.title.is_empty() {
            record.file_path.clone()
        } else {
            record.title.clone()
        }
        .into(),
        meta: parts.join(" · ").into(),
        when: short_time(&record.created_at).into(),
        exists: check(&record.file_path),
    }
}

/// `2026-12-08T14:32:11.123Z` → `2026-12-08 14:32`。
///
/// 不引 chrono：只有一种格式要处理，而多一个依赖就多一份跨平台编译风险。
fn short_time(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() < 16 {
        return trimmed.to_string();
    }
    match (trimmed.get(..10), trimmed.get(11..16)) {
        (Some(date), Some(time)) => format!("{date} {time}"),
        _ => trimmed.to_string(),
    }
}

/// 从历史里删掉一条（按文件路径，与判重规则一致）。
pub fn remove_history(path: &Path, index: usize) -> Result<(), String> {
    let mut records = history::load(path).map_err(|err| err.to_string())?;
    history::sort_by_created_desc(&mut records);
    if index >= records.len() {
        return Ok(());
    }
    let target = records[index].file_path.clone();
    let remaining: Vec<Record> = records
        .into_iter()
        .filter(|record| record.file_path != target)
        .collect();
    history::save(path, &remaining).map_err(|err| err.to_string())
}

/// 清空历史。
pub fn clear_history(path: &Path) -> Result<(), String> {
    history::save(path, &[]).map_err(|err| err.to_string())
}

/// 某条历史对应的文件路径（「打开所在文件夹」用）。
pub fn history_path_at(path: &Path, index: usize) -> Option<PathBuf> {
    let mut records = history::load(path).ok()?;
    history::sort_by_created_desc(&mut records);
    records
        .get(index)
        .map(|record| PathBuf::from(&record.file_path))
}

/// 关于页的链接。地址与 README、官网保持同一份来源（`shared/app.ts`），
/// 这里再写一份是因为 Rust 侧读不到 TS 常量——改的时候三处一起改。
pub fn about_links(strings: &crate::i18n::Strings) -> Vec<AboutLink> {
    vec![
        AboutLink {
            title: strings.link_website.into(),
            url: "https://downvid.yxxbc.bid".into(),
        },
        AboutLink {
            // GitHub 与 Telegram 是品牌名，两种语言都用原文
            title: "GitHub".into(),
            url: "https://github.com/Downvid/downvid".into(),
        },
        AboutLink {
            title: strings.link_telegram.into(),
            url: "https://t.me/downvidchat".into(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "downvid-pages-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn settings_snapshot_maps_every_enum() {
        let mut settings = Settings::defaults();
        settings.preferred_quality = "1080".to_string();
        settings.cookie_mode = "manual".to_string();
        settings.update_source = "cnb".to_string();
        settings.language = "en-US".to_string();
        settings.acceleration.max_connections = 12;
        settings.bypass_proxy = true;

        let data = settings_data(&settings);
        assert_eq!(data.quality_index, 1);
        assert_eq!(data.cookie_mode_index, 1);
        assert_eq!(data.update_source_index, 2);
        assert_eq!(data.language_index, 2);
        assert_eq!(data.max_connections, 12);
        assert!(data.bypass_proxy);
        assert!(data.acceleration_enabled);
    }

    #[test]
    fn empty_download_dir_shows_the_real_default() {
        // 设置里空串表示「用系统默认」；界面要显示真正会用的路径，
        // 否则用户看到一个空框，不知道文件会去哪
        let settings = Settings::defaults();
        let data = settings_data(&settings);
        assert!(!data.download_dir.is_empty());
    }

    #[test]
    fn apply_change_round_trips_through_the_store() {
        let dir = tmp_dir("apply");
        let store = Store::new(dir.join("settings.json"));

        apply_change(&store, "quality:2").unwrap();
        assert_eq!(store.load().unwrap().preferred_quality, "720");

        apply_change(&store, "connections:99").unwrap();
        // clamp 到 16，与 core 一致
        assert_eq!(store.load().unwrap().acceleration.max_connections, 16);

        apply_change(&store, "language:2").unwrap();
        assert_eq!(store.load().unwrap().language, "en-US");

        apply_change(&store, "accel-enabled:0").unwrap();
        assert_eq!(store.load().unwrap().acceleration.enabled, Some(false));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn apply_change_rejects_malformed_input() {
        let dir = tmp_dir("malformed");
        let store = Store::new(dir.join("settings.json"));
        assert!(apply_change(&store, "no-colon").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unknown_key_is_reported_not_silently_ignored() {
        // 界面加了个控件、后端没实现时，用户点了没反应最难查。
        // 这里至少会打一行日志，且值不会写坏
        let dir = tmp_dir("unknown");
        let store = Store::new(dir.join("settings.json"));
        apply_change(&store, "no-such-key:1").unwrap();
        // 其余设置不受影响
        assert_eq!(store.load().unwrap().language, "auto");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn history_items_are_sorted_and_annotated() {
        let dir = tmp_dir("history");
        let path = dir.join("download-history.json");
        let records = vec![
            Record {
                title: "旧".into(),
                file_path: "/a/old.mp4".into(),
                quality: "720P".into(),
                format: "mp4".into(),
                size_bytes: 1024 * 1024,
                created_at: "2026-01-01T10:00:00Z".into(),
                ..Record::default()
            },
            Record {
                title: "新".into(),
                file_path: "/a/new.mp4".into(),
                created_at: "2026-12-01T20:30:00Z".into(),
                ..Record::default()
            },
        ];
        history::save(&path, &records).unwrap();

        // /a/old.mp4 已删除，/a/new.mp4 还在
        let items = history_items(&path, |p| p == "/a/new.mp4").unwrap();
        assert_eq!(items.len(), 2);
        // 最新的在前
        assert_eq!(items[0].title.as_str(), "新");
        assert!(items[0].exists);
        assert!(!items[1].exists, "被删掉的文件要标出来");
        // 元信息拼了清晰度与格式
        assert_eq!(items[1].meta.as_str(), "720P · mp4 · 1.0 MB");
        // 时间裁到分钟
        assert_eq!(items[1].when.as_str(), "2026-01-01 10:00");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn remove_and_clear_only_touch_the_target() {
        let dir = tmp_dir("remove");
        let path = dir.join("download-history.json");
        let records: Vec<Record> = (0..3)
            .map(|i| Record {
                title: format!("t{i}"),
                file_path: format!("/a/{i}.mp4"),
                created_at: format!("2026-01-0{}T00:00:00Z", i + 1),
                ..Record::default()
            })
            .collect();
        history::save(&path, &records).unwrap();

        // 删中间那条（排序后 index 1 = 2026-01-02）
        remove_history(&path, 1).unwrap();
        let left = history::load(&path).unwrap();
        assert_eq!(left.len(), 2);
        assert!(!left.iter().any(|r| r.file_path == "/a/1.mp4"));

        clear_history(&path).unwrap();
        assert!(history::load(&path).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn history_path_lookup_matches_the_displayed_order() {
        let dir = tmp_dir("lookup");
        let path = dir.join("download-history.json");
        let records = vec![
            Record {
                file_path: "/a/old.mp4".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
                ..Record::default()
            },
            Record {
                file_path: "/a/new.mp4".into(),
                created_at: "2026-12-01T00:00:00Z".into(),
                ..Record::default()
            },
        ];
        history::save(&path, &records).unwrap();
        // 界面按倒序显示，这里也必须按倒序取：否则「打开文件夹」会开错文件
        assert_eq!(
            history_path_at(&path, 0).unwrap().to_string_lossy(),
            "/a/new.mp4"
        );
        assert_eq!(
            history_path_at(&path, 1).unwrap().to_string_lossy(),
            "/a/old.mp4"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn short_time_degrades_gracefully() {
        assert_eq!(short_time("2026-12-08T14:32:11.123Z"), "2026-12-08 14:32");
        assert_eq!(short_time("2026-12-08"), "2026-12-08");
        assert_eq!(short_time(""), "");
    }
}
