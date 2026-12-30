//! 解析命令：把前端输入的 URL 接到 `downvid-core::parse_run`。
//!
//! 这一层只做翻译与缓存接线，解析规则、错误分类都在 core 里。

use std::time::Duration;

use downvid_core::appdir;
use downvid_core::jsruntime;
use downvid_core::parse_errors::{self, ErrorKind, Versions};
use downvid_core::parse_run::{self, JsRuntime, ParseOptions};
use downvid_core::settings::Settings;
use serde_json::{Value, json};
use tauri::State;

use crate::AppState;

fn cookie_args(settings: &Settings) -> Vec<String> {
    if settings.cookie_mode == "manual" && !settings.cookies_file.trim().is_empty() {
        vec![
            "--cookies".to_string(),
            settings.cookies_file.trim().to_string(),
        ]
    } else {
        Vec::new()
    }
}

fn effective_proxy(settings: &Settings, explicit: Option<String>) -> String {
    if let Some(proxy) = explicit
        .map(|value| value.trim().to_string())
        .filter(|v| !v.is_empty())
    {
        return proxy;
    }
    if settings.bypass_proxy {
        String::new()
    } else {
        settings.proxy.trim().to_string()
    }
}

fn parse_error_message(err: parse_run::ParseError) -> String {
    let marker = format!("[[parse-error:{}]]", err.kind.as_str());
    if err.kind == ErrorKind::RuntimeUnavailable {
        format!("[[deps-missing:deno]]{marker}{}", err.message)
    } else {
        format!("{marker}{}", err.message)
    }
}

/// 解析一个链接，返回前端 `BackendVideoInfo` 形状。
#[tauri::command]
pub(crate) fn parse(
    state: State<'_, AppState>,
    url: String,
    proxy: Option<String>,
) -> Result<Value, String> {
    let url = url.trim().to_string();
    if url.is_empty() {
        return Err("[[parse-error:invalid-url]]链接为空".to_string());
    }

    let settings = state.settings.load().map_err(|err| err.to_string())?;
    let proxy = effective_proxy(&settings, proxy);

    // 插件优先：与 Go 侧 App.Parse 一致——插件认领就先用它的结果，没认领或
    // 插件出错都不阻断原有链路（一个坏插件不该让用户连别的站点都解析不了）。
    // 插件命中**不写 parse_cache**：插件给的直链通常几分钟就失效，缓存会让
    // 「解析后马上点下载」拿到一份过期的签名地址。
    if let Some(info) = crate::plugins::resolve_plugin_url(&state, &url, &proxy) {
        return Ok(info);
    }

    let cache_key = format!("{}|{}", parse_run::cache_key(&url, false), proxy);
    if let Some(outcome) = state.parse_cache.get(&cache_key) {
        return outcome_to_json(outcome);
    }

    let ytdlp = appdir::find_tool(&state.env, "yt-dlp", &settings.dep_paths).ok_or_else(|| {
        "[[deps-missing:yt-dlp]]未找到可用的 yt-dlp，请先在依赖页下载或手动指定路径".to_string()
    })?;

    let user_data = state.env.user_data();
    let cache_dir = state.env.parse_cache_dir(&user_data);
    std::fs::create_dir_all(&cache_dir).map_err(|err| {
        format!(
            "[[parse-error:io]]无法创建解析缓存目录 {}：{err}",
            cache_dir.display()
        )
    })?;

    let mut options = ParseOptions::new(&ytdlp, &url, &cache_dir);
    options.proxy = proxy;
    options.cookie_args = cookie_args(&settings);
    options.timeout = Duration::from_secs(90);
    if parse_errors::is_youtube(&url) {
        let runtime = jsruntime::check(&jsruntime::Env::from_process());
        if runtime.available {
            options.js_runtime = Some(JsRuntime {
                kind: runtime.kind,
                path: runtime.path,
            });
        }
    }

    let outcome = parse_run::parse(&options).map_err(parse_error_message)?;
    let json = outcome_to_json(outcome.clone())?;
    state.parse_cache.put(&cache_key, outcome);
    Ok(json)
}

fn outcome_to_json(outcome: parse_run::ParseOutcome) -> Result<Value, String> {
    let mut value = serde_json::to_value(&outcome.info).map_err(|err| err.to_string())?;
    if let Some(object) = value.as_object_mut() {
        object.insert(
            "cacheFile".to_string(),
            Value::String(outcome.cache_file.to_string_lossy().to_string()),
        );
    }
    Ok(value)
}

/// 开发/演示用：不启动 yt-dlp，返回一份结构完整的假数据。
#[tauri::command]
pub(crate) fn parse_dump() -> Value {
    json!({
        "id": "downvid-demo",
        "title": "演示视频",
        "description": "Rust 外壳的解析演示数据",
        "thumbnail": "",
        "duration": 123,
        "uploader": "DownVid",
        "webpageUrl": "https://example.com/watch?v=downvid-demo",
        "formats": [
            {
                "formatId": "demo-1080",
                "quality": "1080P",
                "ext": "mp4",
                "filesize": 12345678,
                "width": 1920,
                "height": 1080,
                "fps": 30,
                "hasAudio": true
            },
            {
                "formatId": "demo-720",
                "quality": "720P",
                "ext": "mp4",
                "filesize": 6543210,
                "width": 1280,
                "height": 720,
                "fps": 30,
                "hasAudio": true
            }
        ],
        "audioFormats": [
            {
                "formatId": "demo-audio",
                "quality": "128K",
                "ext": "m4a",
                "filesize": 2048000,
                "abr": 128,
                "acodec": "mp4a.40.2"
            }
        ],
        "audioTracks": [],
        "subtitles": [],
        "automaticCaptions": [],
        "isYoutube": false,
        "parseNotice": ""
    })
}

#[tauri::command]
pub(crate) fn classify_error(raw: String) -> String {
    parse_errors::classify(&raw).as_str().to_string()
}

#[tauri::command]
pub(crate) fn diagnostic(raw: String, ytdlp: String, runtime: String) -> String {
    parse_errors::diagnostic(&raw, &Versions { ytdlp, runtime })
}
