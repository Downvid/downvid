//! 其余前端需要的小能力：文件对话框、剪贴板、封面、待恢复任务、代理测试。
//!
//! 这些能力都只做系统调用或简单网络请求，不包含业务规则。平台差异集中在
//! 文件里，方便以后替换成 Tauri 插件时整块删除。

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{Value, json};
use tauri::State;

use crate::AppState;

fn user_data_file(state: &AppState, name: &str) -> PathBuf {
    state.env.user_data().join(name)
}

#[tauri::command]
pub(crate) fn open_path(path: String) -> Value {
    match crate::open_path_with_system(&path) {
        Ok(()) => json!({ "ok": true }),
        Err(err) => json!({ "ok": false, "error": err.to_string() }),
    }
}

#[tauri::command]
pub(crate) fn load_pending_tasks(state: State<'_, AppState>) -> String {
    let path = user_data_file(&state, "pending-tasks.json");
    match std::fs::read_to_string(&path) {
        Ok(raw) if !raw.trim().is_empty() => raw,
        _ => "[]".to_string(),
    }
}

#[tauri::command]
pub(crate) fn save_pending_tasks(state: State<'_, AppState>, raw: String) -> bool {
    let path = user_data_file(&state, "pending-tasks.json");
    if let Some(parent) = path.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return false;
        }
    }
    let temp = path.with_extension("json.tmp");
    if std::fs::write(&temp, raw).is_err() {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    if std::fs::rename(&temp, &path).is_err() {
        let _ = std::fs::remove_file(&temp);
        return false;
    }
    true
}

/// Cookie 可用状态（前端 `CookieStatus` 形状）。
///
/// 浏览器探测、快照年龄、手动 cookies.txt 的判断都在 Go 的 cookie 包里，由
/// `downvid-parse cookie-status` 提供（与桌面端 App.GetCookieStatus 同一份实现）。
/// 子进程可用时以它的结果为准；开发环境可能还没编它，那时退回下面的最小实现
/// （只认手动文件，快照与浏览器列表留空）。
///
/// 标 `(async)`：里面要起子进程做浏览器探测，别卡住主线程。
#[tauri::command(async)]
pub(crate) fn get_cookie_status(state: State<'_, AppState>) -> Value {
    if let Some(status) = crate::parse::sidecar_cookie_status(&state) {
        return status;
    }

    let settings = state
        .settings
        .load()
        .unwrap_or_else(|_| downvid_core::settings::Settings::defaults());
    let manual = settings.cookie_mode == "manual";
    let cookie_ready = manual && {
        let path = settings.cookies_file.trim();
        !path.is_empty()
            && std::fs::metadata(path)
                .map(|meta| meta.is_file() && meta.len() > 0)
                .unwrap_or(false)
    };
    json!({
        "manual": manual,
        "hasSnapshot": false,
        "snapshotAgeMs": 0,
        "lastGoodBrowser": "",
        "availableBrowsers": [],
        "cookieReady": cookie_ready,
    })
}

#[tauri::command]
pub(crate) fn fetch_image(url: String, referer: String) -> String {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (DownVid thumbnail fetch)")
        .header("Accept", "image/*,*/*;q=0.8");
    if !referer.trim().is_empty() {
        request = request.header("Referer", &referer);
    }
    let response = match request.call() {
        Ok(response) => response,
        Err(_) => return String::new(),
    };
    let mime = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let subtype = match mime.as_str() {
        "image/png" => "png",
        "image/jpeg" | "image/jpg" => "jpeg",
        "image/webp" => "webp",
        "image/gif" => "gif",
        _ => return String::new(),
    };
    let mut response = response;
    let bytes = match response
        .body_mut()
        .with_config()
        .limit(8 * 1024 * 1024)
        .read_to_vec()
    {
        Ok(bytes) if !bytes.is_empty() => bytes,
        _ => return String::new(),
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    format!("data:image/{subtype};base64,{encoded}")
}

#[tauri::command]
pub(crate) fn read_clipboard() -> Value {
    let result = if cfg!(target_os = "macos") {
        run_stdout("pbpaste", &[])
    } else if cfg!(target_os = "windows") {
        run_stdout(
            "powershell",
            &["-NoProfile", "-Command", "Get-Clipboard -Raw"],
        )
    } else {
        run_stdout("wl-paste", &["--no-newline"])
            .or_else(|_| run_stdout("xclip", &["-selection", "clipboard", "-o"]))
            .or_else(|_| run_stdout("xsel", &["--clipboard", "--output"]))
    };
    match result {
        Ok(text) => json!({ "text": text }),
        Err(err) => json!({ "text": "", "error": err }),
    }
}

fn run_stdout(program: &str, args: &[&str]) -> Result<String, String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|err| format!("{program} 启动失败：{err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("{program} 退出码 {:?}", output.status.code())
        } else {
            stderr
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).to_string())
}

#[tauri::command]
pub(crate) fn pick_directory(title: String) -> Result<String, String> {
    pick_dialog(true, &title, &[])
}

#[tauri::command]
pub(crate) fn pick_file(title: String, extensions: Vec<String>) -> Result<String, String> {
    pick_dialog(false, &title, &extensions)
}

fn pick_dialog(directory: bool, title: &str, extensions: &[String]) -> Result<String, String> {
    if cfg!(target_os = "macos") {
        return pick_macos(directory, title);
    }
    if cfg!(target_os = "windows") {
        return pick_windows(directory, title, extensions);
    }
    pick_linux(directory, title, extensions)
}

fn normalize_picked(path: String) -> String {
    let trimmed = path.trim().trim_end_matches(['\r', '\n']).to_string();
    if trimmed.len() > 1 {
        trimmed
            .trim_end_matches('/')
            .trim_end_matches('\\')
            .to_string()
    } else {
        trimmed
    }
}

fn pick_macos(directory: bool, title: &str) -> Result<String, String> {
    let script = if directory {
        "on run argv\nPOSIX path of (choose folder with prompt (item 1 of argv))\nend run"
    } else {
        "on run argv\nPOSIX path of (choose file with prompt (item 1 of argv))\nend run"
    };
    let output = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .arg(title)
        .output()
        .map_err(|err| format!("osascript 启动失败：{err}"))?;
    if !output.status.success() {
        // 取消选择时 osascript 以非零退出，返回空串是正常路径
        return Ok(String::new());
    }
    Ok(normalize_picked(
        String::from_utf8_lossy(&output.stdout).to_string(),
    ))
}

fn pick_windows(directory: bool, title: &str, extensions: &[String]) -> Result<String, String> {
    let script = if directory {
        "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.FolderBrowserDialog; $d.Description = $env:DOWNVID_DIALOG_TITLE; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.SelectedPath }"
    } else {
        "Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = $env:DOWNVID_DIALOG_TITLE; if ($env:DOWNVID_DIALOG_EXTS) { $patterns = ($env:DOWNVID_DIALOG_EXTS -split ';' | ForEach-Object { '*.' + $_ }) -join ';'; $d.Filter = \"文件 ($patterns)|$patterns|全部 (*.*)|*.*\" }; if ($d.ShowDialog() -eq 'OK') { Write-Output $d.FileName }"
    };
    let output = Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", script])
        .env("DOWNVID_DIALOG_TITLE", title)
        .env(
            "DOWNVID_DIALOG_EXTS",
            extensions
                .iter()
                .map(|ext| ext.trim_start_matches('.').to_string())
                .collect::<Vec<_>>()
                .join(";"),
        )
        .output()
        .map_err(|err| format!("powershell 启动失败：{err}"))?;
    if !output.status.success() {
        return Ok(String::new());
    }
    Ok(normalize_picked(
        String::from_utf8_lossy(&output.stdout).to_string(),
    ))
}

fn pick_linux(directory: bool, title: &str, extensions: &[String]) -> Result<String, String> {
    if Command::new("zenity").arg("--version").output().is_ok() {
        let mut command = Command::new("zenity");
        command.arg("--file-selection").arg("--title").arg(title);
        if directory {
            command.arg("--directory");
        }
        for ext in extensions {
            let ext = ext.trim_start_matches('.');
            if !ext.is_empty() {
                command
                    .arg("--file-filter")
                    .arg(format!("*.{ext} | *.{ext}"));
            }
        }
        let output = command
            .output()
            .map_err(|err| format!("zenity 启动失败：{err}"))?;
        if !output.status.success() {
            return Ok(String::new());
        }
        return Ok(normalize_picked(
            String::from_utf8_lossy(&output.stdout).to_string(),
        ));
    }
    if Command::new("kdialog").arg("--version").output().is_ok() {
        let mut command = Command::new("kdialog");
        command.arg("--title").arg(title);
        if directory {
            command.arg("--getexistingdirectory").arg(".");
        } else {
            command.arg("--getopenfilename").arg(".");
        }
        let output = command
            .output()
            .map_err(|err| format!("kdialog 启动失败：{err}"))?;
        if !output.status.success() {
            return Ok(String::new());
        }
        return Ok(normalize_picked(
            String::from_utf8_lossy(&output.stdout).to_string(),
        ));
    }
    Err("未找到 zenity 或 kdialog，请先安装其中一个文件选择对话框".to_string())
}

#[tauri::command]
pub(crate) fn test_proxy(proxy: String) -> Value {
    let proxy = proxy.trim().to_string();
    if proxy.is_empty() {
        return json!({ "ok": false, "error": "代理地址为空" });
    }
    let kind = if proxy.starts_with("http://") || proxy.starts_with("https://") {
        "http"
    } else if proxy.starts_with("socks5://") || proxy.starts_with("socks5h://") {
        return json!({
            "ok": false,
            "kind": "socks5",
            "error": "Rust 外壳暂不支持测试 SOCKS 代理，可先保存后在下载时验证",
        });
    } else {
        return json!({
            "ok": false,
            "error": "代理协议不支持：只支持 http:// 与 https://（或 socks5://）",
        });
    };
    let parsed = match ureq::Proxy::new(&proxy) {
        Ok(parsed) => parsed,
        Err(err) => return json!({ "ok": false, "kind": kind, "error": err.to_string() }),
    };
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(Some(parsed))
        .timeout_global(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .build()
        .into();
    let targets = [
        "https://connectivitycheck.gstatic.com/generate_204",
        "https://www.cloudflare.com/cdn-cgi/trace",
    ];
    let mut last_error = String::new();
    for target in targets {
        let start = Instant::now();
        match agent
            .get(target)
            .header("User-Agent", "DownVid-probe/1")
            .call()
        {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let _ = response.body_mut().with_config().limit(4096).read_to_vec();
                return json!({
                    "ok": true,
                    "latencyMs": start.elapsed().as_millis() as u64,
                    "status": status,
                    "kind": kind,
                });
            }
            Err(err) => last_error = describe_proxy_error(&err.to_string()),
        }
    }
    json!({ "ok": false, "kind": kind, "error": last_error })
}

fn describe_proxy_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("connection refused") || lower.contains("拒绝") {
        "连接被拒绝：代理软件没启动，或端口填错了".to_string()
    } else if lower.contains("timed out") || lower.contains("timeout") {
        "连接超时：代理没响应，检查它是否在运行".to_string()
    } else if lower.contains("certificate") || lower.contains("tls") {
        "TLS 证书校验失败：代理可能在做 HTTPS 中间人解密，需要在代理里信任该证书".to_string()
    } else if lower.contains("proxy") {
        "代理握手失败：确认它支持 HTTP CONNECT（透明代理/仅 SOCKS 的填 socks5://）".to_string()
    } else {
        raw.to_string()
    }
}
