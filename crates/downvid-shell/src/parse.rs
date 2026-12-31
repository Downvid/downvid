//! 解析命令：把前端输入的 URL 接到解析链路。
//!
//! 链路顺序（与桌面端 App.Parse 同一个优先级，只是插件先问过了）：
//! 入参校验 → settings/proxy → 插件 resolve → **Go 解析子进程 `downvid-parse`** →
//! Rust 的 parse_cache → `downvid-core::parse_run`（yt-dlp）。
//!
//! 为什么中间还留一层 Rust 的 parse_run：内建平台解析（抖音/快手）与 Cookie
//! 自动模式（浏览器 Cookie 提取 + 快照轮换）按 ADR-006 留在 Go 侧，由
//! `downvid-parse` 提供；开发环境可能还没编它，那时回退到只跑 yt-dlp 的 Rust 链路
//! （缓存、错误标记、jsruntime 那段逻辑不变）。
//!
//! 这一层只做翻译与缓存接线，解析规则、错误分类都在 Go 的 `internal/parse`
//! 与 core 里。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use downvid_core::appdir;
use downvid_core::jsruntime;
use downvid_core::parse_errors::{self, ErrorKind, Versions};
use downvid_core::parse_run::{self, JsRuntime, ParseOptions};
use downvid_core::settings::Settings;
use serde_json::{Value, json};
use tauri::State;

use crate::AppState;

/// 解析子进程的命令名。
const PARSE_BIN: &str = "downvid-parse";

/// 定位 `downvid-parse` 二进制（冻结的搜索顺序）：
///   1) 环境变量 `DOWNVID_PARSE_BIN`（显式指定，原样使用，不检查存在性）
///   2) 当前可执行文件同目录（Windows 加 `.exe`）
///   3) 开发回退 `<CARGO_MANIFEST_DIR>/../../backend/build/<os>/<arch>/downvid-parse`
///      （os: darwin/linux/windows；arch: aarch64→arm64、x86_64→amd64）
///
/// 另外兼容仓库里实际产物目录 `<os>-<arch>`（`backend/build/darwin-arm64/`，
/// 与 deps.rs 的候选表一致）：空目录不会被误认，多一个候选只会让开发构建能用上。
///
/// 找不到返回 `None` —— 调用方**回退**到原有 Rust 链路，而不是报错（开发环境
/// 可能没编这个二进制，用户不该因此连解析都用不了）。
fn parse_bin() -> Option<PathBuf> {
    if let Some(raw) = std::env::var_os("DOWNVID_PARSE_BIN").filter(|value| !value.is_empty()) {
        return Some(PathBuf::from(raw));
    }

    let file_name = if cfg!(windows) {
        format!("{PARSE_BIN}.exe")
    } else {
        PARSE_BIN.to_string()
    };

    if let Ok(current) = std::env::current_exe() {
        if let Some(dir) = current.parent() {
            let candidate = dir.join(&file_name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    dev_candidates(
        Some(manifest),
        &file_name,
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
    .into_iter()
    .find(|candidate| candidate.is_file())
}

/// 开发回退的候选路径（顺序：先分层 `<os>/<arch>`，再兼容 `<os>-<arch>`）。
fn dev_candidates(manifest: Option<&Path>, file_name: &str, os: &str, arch: &str) -> Vec<PathBuf> {
    let Some(manifest) = manifest else {
        return Vec::new();
    };
    let os = if os == "macos" { "darwin" } else { os };
    let arch = match arch {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => other,
    };
    let build = manifest.join("../../backend/build");
    vec![
        build.join(os).join(arch).join(file_name),
        build.join(format!("{os}-{arch}")).join(file_name),
    ]
}

/// 跑一次 `downvid-parse`，返回 stdout 那一行 JSON。
///
/// 拿不到可用结果（没有二进制 / 起不来 / 退出码非 0 / 输出不是 JSON 对象）一律
/// 返回 `None`：调用方据此回退，不把「边车不在」当成解析失败。
fn run_sidecar(args: &[String]) -> Option<Value> {
    let bin = parse_bin()?;
    let output = Command::new(&bin)
        .args(args)
        // 子进程同样要拿到修好的 PATH（GUI 里的 PATH 只有 /usr/bin:/bin）
        .env("PATH", downvid_core::envpath::child_path())
        // 不给它终端：子进程的日志一律走 stderr，读 stdin 会挂住。
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        if !stderr.trim().is_empty() {
            eprintln!(
                "downvid-parse 失败（{:?}）：{}",
                output.status.code(),
                stderr.trim()
            );
        }
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().rev().find(|line| !line.trim().is_empty())?;
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    if !value.is_object() {
        return None;
    }
    Some(value)
}

/// 把 `parse` 的一行 JSON 翻成外壳的结果。
///
///   - `{"ok":true,"info":{...}}` → `Some(Ok(info))`
///   - `{"ok":false,"error":"..."}` → `Some(Err(error))`（标记原样保留）
///   - 其它（字段缺失 / 类型不对）→ `None` = 输出不合协议，回退原有链路
fn interpret_parse_json(value: &Value) -> Option<Result<Value, String>> {
    match value.get("ok").and_then(Value::as_bool) {
        Some(true) => value
            .get("info")
            .filter(|info| info.is_object())
            .map(|info| Ok(info.clone())),
        Some(false) => value
            .get("error")
            .and_then(Value::as_str)
            .map(|message| Err(message.to_string())),
        None => None,
    }
}

/// 调 Go 解析子进程（内建抖音/快手解析 + Cookie 自动模式 + yt-dlp）。
///
/// 返回 `None` 表示子进程不可用或输出不合协议，调用方回退 Rust 链路。
fn sidecar_parse(
    state: &AppState,
    url: &str,
    proxy: &str,
    ytdlp: Option<&Path>,
) -> Option<Result<Value, String>> {
    let mut args = vec![
        "parse".to_string(),
        "--data-dir".to_string(),
        state.env.user_data().to_string_lossy().to_string(),
        "--url".to_string(),
        url.to_string(),
        "--proxy".to_string(),
        proxy.to_string(),
    ];
    if let Some(path) = ytdlp {
        args.push("--ytdlp".to_string());
        args.push(path.to_string_lossy().to_string());
    }
    let value = run_sidecar(&args)?;
    interpret_parse_json(&value)
}

/// `cookie-status` 子命令：浏览器 Cookie 探测 / 快照年龄 / 手动 cookies.txt 都在 Go。
///
/// 返回 `None` 表示子进程不可用，调用方保持原有的最小实现。
pub(crate) fn sidecar_cookie_status(state: &AppState) -> Option<Value> {
    let args = vec![
        "cookie-status".to_string(),
        "--data-dir".to_string(),
        state.env.user_data().to_string_lossy().to_string(),
    ];
    let value = run_sidecar(&args)?;
    // 前端按 CookieStatus 的键读：`cookieReady` 不是 bool 就说明形状不对，
    // 当作不可用（调用方保持自己的实现），别把垃圾喂给界面。
    value.get("cookieReady").and_then(Value::as_bool)?;
    Some(value)
}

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
///
/// 标 `(async)`：里面要跑子进程与 yt-dlp（最长几十秒），同步命令会把 Tauri 的
/// 主线程卡住——界面连「正在解析」都刷不出来。
#[tauri::command(async)]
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

    // yt-dlp 路径先找好：Go 子进程与下面的 Rust 回退链路用的是同一个。
    let ytdlp = appdir::find_tool(&state.env, "yt-dlp", &settings.dep_paths);

    // Go 解析子进程：内建平台解析（抖音/快手，含 CDP 兜底）与 Cookie 自动模式
    // （浏览器 Cookie 提取 + 快照轮换）按 ADR-006 留在 Go，由它来跑。
    // 命中就直接返回 info（与插件命中同样的返回方式，不写 Rust 的 parse_cache：
    // 直链签名会过期）。
    // 子进程不在 / 起不来 / 输出不合协议时返回 None，继续走 Rust 链路，不报错。
    if let Some(outcome) = sidecar_parse(&state, &url, &proxy, ytdlp.as_deref()) {
        return outcome;
    }

    let cache_key = format!("{}|{}", parse_run::cache_key(&url, false), proxy);
    if let Some(outcome) = state.parse_cache.get(&cache_key) {
        return outcome_to_json(outcome);
    }

    let ytdlp = ytdlp.ok_or_else(|| {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_candidates_map_rust_platform_names_to_go_build_dirs() {
        let manifest = Path::new("/repo/crates/downvid-shell");
        let got: Vec<String> = dev_candidates(Some(manifest), "downvid-parse", "macos", "aarch64")
            .iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        assert_eq!(
            got,
            vec![
                // 协议里冻结的分层路径
                "/repo/crates/downvid-shell/../../backend/build/darwin/arm64/downvid-parse",
                // 仓库里实际产物目录（deps.rs 同款）
                "/repo/crates/downvid-shell/../../backend/build/darwin-arm64/downvid-parse",
            ]
        );

        let win = dev_candidates(Some(manifest), "downvid-parse.exe", "windows", "x86_64");
        assert!(
            win[0]
                .to_string_lossy()
                .ends_with("build\\windows\\amd64\\downvid-parse.exe")
                || win[0]
                    .to_string_lossy()
                    .ends_with("build/windows/amd64/downvid-parse.exe")
        );

        let linux = dev_candidates(Some(manifest), "downvid-parse", "linux", "x86_64");
        assert!(
            linux[1]
                .to_string_lossy()
                .ends_with("build/linux-amd64/downvid-parse")
        );

        // 未知平台原样透传，不 panic；没有 manifest 时没有候选
        let odd = dev_candidates(Some(manifest), "downvid-parse", "freebsd", "riscv64");
        assert!(odd[0].to_string_lossy().contains("freebsd/riscv64"));
        assert!(dev_candidates(None, "downvid-parse", "macos", "aarch64").is_empty());
    }

    // 本机编过 `downvid-parse` 时真实跑一次子进程（CI 没编就跳过，与 deps.rs 的
    // smoke 测试同一约定）。用临时 data-dir，不碰真实设置与缓存。
    #[test]
    fn smoke_sidecar_cookie_status_and_parse_marker() {
        // SAFETY 无关：测试只读 env（parse_bin 只看 DOWNVID_PARSE_BIN 有没有值）。
        if parse_bin().is_none() {
            return;
        }
        let data_dir =
            std::env::temp_dir().join(format!("downvid-parse-smoke-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data_dir);
        std::fs::create_dir_all(&data_dir).unwrap();
        let data_arg = data_dir.to_string_lossy().to_string();

        let status = run_sidecar(&[
            "cookie-status".to_string(),
            "--data-dir".to_string(),
            data_arg.clone(),
        ])
        .expect("cookie-status 应返回 JSON");
        for key in [
            "manual",
            "hasSnapshot",
            "snapshotAgeMs",
            "lastGoodBrowser",
            "availableBrowsers",
            "cookieReady",
        ] {
            assert!(
                status.get(key).is_some(),
                "cookie-status 缺少 {key}：{status}"
            );
        }
        assert!(status["availableBrowsers"].is_array());

        // 必然失败：yt-dlp 指向不存在的文件 → 立刻失败，不发网络请求。
        let mapped = interpret_parse_json(
            &run_sidecar(&[
                "parse".to_string(),
                "--data-dir".to_string(),
                data_arg,
                "--url".to_string(),
                "https://example.com/watch?v=1".to_string(),
                "--proxy".to_string(),
                String::new(),
                "--ytdlp".to_string(),
                "/nonexistent/downvid-yt-dlp".to_string(),
            ])
            .expect("parse 应返回 JSON"),
        )
        .expect("parse 输出应合协议");
        let message = mapped.expect_err("必然失败");
        assert!(
            message.starts_with("[[parse-error:"),
            "失败文案必须保留标记：{message}"
        );

        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn interpret_parse_json_maps_ok_error_and_garbage() {
        let ok = json!({"ok": true, "info": {"id": "1", "title": "标题"}});
        let mapped = interpret_parse_json(&ok);
        assert_eq!(mapped.unwrap().unwrap()["title"], "标题");

        let marked = "[[parse-error:platform-blocked]]抖音：该平台要求请求签名或人机验证";
        let err = json!({"ok": false, "error": marked});
        let mapped = interpret_parse_json(&err);
        // 标记必须原样保留：前端靠它决定提示方向
        assert_eq!(mapped.unwrap().unwrap_err(), marked);

        // 不合协议的一律 None（调用方回退 Rust 链路）
        assert!(interpret_parse_json(&json!({})).is_none());
        assert!(interpret_parse_json(&json!({"ok": "yes", "info": {}})).is_none());
        assert!(interpret_parse_json(&json!({"ok": true})).is_none());
        assert!(interpret_parse_json(&json!({"ok": true, "info": "str"})).is_none());
        assert!(interpret_parse_json(&json!({"ok": false})).is_none());
        assert!(interpret_parse_json(&json!({"ok": false, "error": 3})).is_none());
        assert!(interpret_parse_json(&json!("not an object")).is_none());
    }
}
