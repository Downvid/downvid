//! 插件宿主子进程接线：插件列表、安装/更新/卸载与解析都交给 Go 边车 `downvid-plugins`。
//!
//! 插件宿主（mygo-plugin，内含 moejs 的 JS 引擎）保留在 Go 侧（ADR-006）。
//! 这里不重写插件引擎，只做三件事：
//!   - 定位并启动 `downvid-plugins`（参数：`--data-dir` / `--proxy` / `--app-version`）
//!   - install/update 的 NDJSON 进度行原样转成 `plugin:progress` 事件
//!   - 把最后一行 `{"ok":...}` 翻成 `Ok(())` / `Err(error)`
//!
//! 这些命令会阻塞等待子进程（安装可能跑几分钟），所以都标了
//! `#[tauri::command(async)]`：Tauri 会把同步函数体放到线程池执行，不卡主线程。

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

use crate::AppState;

/// 插件宿主边车命令名。
const PLUGINS_BIN: &str = "downvid-plugins";

/// 定位 `downvid-plugins` 二进制（冻结的搜索顺序）：
///   1) 环境变量 `DOWNVID_PLUGINS_BIN`（显式指定，原样使用，不检查存在性）
///   2) 当前可执行文件同目录（Windows 加 `.exe`）
///   3) 开发回退 `<CARGO_MANIFEST_DIR>/../../backend/build/<os>/<arch>/downvid-plugins`
///      （os: darwin/linux/windows；arch: aarch64→arm64、x86_64→amd64）
fn plugins_bin() -> Result<PathBuf, String> {
    if let Some(raw) = std::env::var_os("DOWNVID_PLUGINS_BIN") {
        if !raw.is_empty() {
            return Ok(PathBuf::from(raw));
        }
    }

    let file_name = if cfg!(windows) {
        format!("{PLUGINS_BIN}.exe")
    } else {
        PLUGINS_BIN.to_string()
    };

    if let Ok(current) = std::env::current_exe() {
        if let Some(dir) = current.parent() {
            let candidate = dir.join(&file_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    // 注意：Rust 的 env::consts::OS 在 macOS 上是 "macos"，而构建产物目录用 "darwin"。
    let os = match std::env::consts::OS {
        "macos" => "darwin",
        other => other,
    };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => other,
    };
    let candidate = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../backend/build")
        .join(os)
        .join(arch)
        .join(&file_name);
    if candidate.is_file() {
        return Ok(candidate);
    }

    Err(format!(
        "未找到插件宿主二进制 {file_name}：请设置 DOWNVID_PLUGINS_BIN，或把它放到可执行文件同目录，\
         或在仓库里编译到 backend/build/{os}/{arch}/"
    ))
}

/// 当前生效的代理，与壳里其它命令同一规则：settings.bypass_proxy 为真则空，
/// 否则 settings.proxy。
fn effective_proxy(state: &AppState) -> Result<String, String> {
    let settings = state.settings.load().map_err(|err| err.to_string())?;
    Ok(if settings.bypass_proxy {
        String::new()
    } else {
        settings.proxy.trim().to_string()
    })
}

/// 构造一条 `downvid-plugins` 命令。
///
/// 位置参数（id / url）放在子命令之后、选项之前，与 Go 侧 CLI 协议的写法一致。
fn plugins_command(
    state: &AppState,
    subcommand: &str,
    positional: Option<&str>,
) -> Result<Command, String> {
    let bin = plugins_bin()?;
    let proxy = effective_proxy(state)?;
    let mut command = Command::new(bin);
    command.env("PATH", downvid_core::envpath::child_path());
    command.arg(subcommand);
    if let Some(value) = positional {
        command.arg(value);
    }
    command
        .arg("--data-dir")
        .arg(state.env.user_data())
        .arg("--proxy")
        .arg(proxy)
        .arg("--app-version")
        .arg(crate::get_version());
    Ok(command)
}

/// 子进程失败时给前端看的错误：优先 stderr 里的人类日志，没有就报退出码。
fn output_failure(subcommand: &str, output: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !stderr.is_empty() {
        return stderr;
    }
    format!(
        "插件宿主 {subcommand} 失败（退出码 {:?}）",
        output.status.code()
    )
}

fn list_from_sidecar(state: &AppState) -> Result<Value, String> {
    let output = plugins_command(state, "list", None)?
        .output()
        .map_err(|err| format!("启动插件宿主失败：{err}"))?;
    if !output.status.success() {
        return Err(output_failure("list", &output));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .ok_or_else(|| "插件宿主没有返回插件列表".to_string())?;
    serde_json::from_str(line.trim()).map_err(|err| format!("插件列表不是合法 JSON：{err}"))
}

/// 列出插件（索引 + 本机已安装）。
#[tauri::command(async)]
pub(crate) fn list_plugins(state: State<'_, AppState>) -> Result<Value, String> {
    list_from_sidecar(&state)
}

/// 重新扫描插件目录并返回最新列表。
///
/// 子进程每次都是全新进程，启动时天然会重扫插件目录，所以与 list 走同一条路径。
#[tauri::command(async)]
pub(crate) fn reload_plugins(state: State<'_, AppState>) -> Result<Value, String> {
    list_from_sidecar(&state)
}

/// 安装插件。逐行读 stdout：进度行转发成 `plugin:progress`，最后一行 ok/error 决定结果。
#[tauri::command(async)]
pub(crate) fn install_plugin(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    run_with_progress(&app, &state, "install", &id)
}

/// 更新插件（Go 侧先删旧目录再装，plugin-data 保留）。
#[tauri::command(async)]
pub(crate) fn update_plugin(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    run_with_progress(&app, &state, "update", &id)
}

fn run_with_progress(
    app: &AppHandle,
    state: &AppState,
    subcommand: &str,
    id: &str,
) -> Result<(), String> {
    let mut command = plugins_command(state, subcommand, Some(id))?;
    command.stdout(Stdio::piped()).stderr(Stdio::inherit());
    let mut child = command
        .spawn()
        .map_err(|err| format!("启动插件宿主失败：{err}"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法读取插件宿主输出".to_string())?;
    let reader = BufReader::new(stdout);

    let mut result: Option<Result<(), String>> = None;
    for line in reader.lines() {
        let line = match line {
            Ok(line) => line,
            Err(err) => {
                let _ = child.wait();
                return Err(format!("读取插件宿主输出失败：{err}"));
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(trimmed) else {
            // stdout 偶尔混入非 JSON 行时不能当协议错误中断：协议行才是真相
            continue;
        };
        if let Some(ok) = value.get("ok").and_then(Value::as_bool) {
            result = Some(if ok {
                Ok(())
            } else {
                Err(error_message(&value).unwrap_or_else(|| "插件操作失败".to_string()))
            });
            continue;
        }
        // 进度行形状同 PluginProgress：{id, stage, message?}，原样推给前端
        let _ = app.emit("plugin:progress", value);
    }

    let status = child
        .wait()
        .map_err(|err| format!("等待插件宿主退出失败：{err}"))?;
    match result {
        Some(Ok(())) if status.success() => Ok(()),
        Some(Ok(())) | None => {
            if status.success() {
                Err("插件宿主没有返回结果".to_string())
            } else {
                Err(format!("插件宿主异常退出（退出码 {:?}）", status.code()))
            }
        }
        Some(Err(message)) => Err(message),
    }
}

/// 卸载插件。只读一行结果（`{"ok":true}` / `{"ok":false,"error":"..."}`）。
#[tauri::command(async)]
pub(crate) fn uninstall_plugin(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let output = plugins_command(&state, "uninstall", Some(&id))?
        .output()
        .map_err(|err| format!("启动插件宿主失败：{err}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Some(line) = stdout.lines().rev().find(|line| !line.trim().is_empty()) else {
        return Err(output_failure("uninstall", &output));
    };
    let value: Value = serde_json::from_str(line.trim())
        .map_err(|err| format!("插件宿主返回的不是合法 JSON：{err}"))?;
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(());
    }
    Err(error_message(&value).unwrap_or_else(|| output_failure("uninstall", &output)))
}

fn error_message(value: &Value) -> Option<String> {
    value
        .get("error")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(str::to_string)
}

/// 让插件优先解析一个链接（与 Go 侧 `App.Parse` 的 tryPlugins 同一语义）。
///
/// 返回 `Some(info)`：插件认领并解析成功，调用方直接使用（info 是
/// `parse.VideoInfo` 的 JSON 形状）；返回 `None`：没装插件、没有插件认领，
/// 或插件出错——三种情况都继续原有解析链路。插件出错只记一行日志，
/// 不阻断解析（一个坏插件不该让用户连别的站点都解析不了）。
///
/// 没装任何插件时不启动子进程：绝大多数用户没装插件，不该为此付进程启动成本。
pub(crate) fn resolve_plugin_url(state: &AppState, url: &str, proxy: &str) -> Option<Value> {
    // 与 Go 侧 Parse 一致：平台 CDN 直链（带临时签名）不交给第三方插件，
    // 交给它们等于把用户拿到的签名地址外传。
    if is_douyin_media_url(url) {
        return None;
    }
    let user_data = state.env.user_data();
    if !has_installed_plugin_dirs(&user_data.join("plugins")) {
        return None;
    }
    let bin = plugins_bin().ok()?;
    let output = Command::new(bin)
        .env("PATH", downvid_core::envpath::child_path())
        .arg("resolve")
        .arg(url)
        .arg("--data-dir")
        .arg(&user_data)
        .arg("--proxy")
        .arg(proxy)
        .arg("--app-version")
        .arg(crate::get_version())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.lines().rev().find(|line| !line.trim().is_empty())?;
    let value: Value = serde_json::from_str(line.trim()).ok()?;
    if let Some(error) = error_message(&value) {
        eprintln!("[downvid] 插件解析失败（继续原有解析）：{error}");
        return None;
    }
    if value.get("matched").and_then(Value::as_bool) == Some(true) {
        return value.get("info").cloned();
    }
    None
}

/// 是否是抖音 CDN 媒体直链（`https://*.douyinvod.com/...`，无端口、无 userinfo）。
///
/// 对应 Go 侧 `parse.ParseDouyinMediaURL` 的前置判断：Go 的 Parse 在问插件之前
/// 就认出媒体直链并直接返回，这里只做「不问插件」这一半——Rust 壳没有内置的
/// 直连解析器，跳过后仍走原有 yt-dlp 链路。
fn is_douyin_media_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..host_end];
    if authority.contains('@') || authority.contains(':') {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    host == "douyinvod.com" || host.ends_with(".douyinvod.com")
}

/// 是否有插件目录（与被扫描的约定一致：非隐藏子目录）。
fn has_installed_plugin_dirs(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.filter_map(Result::ok).any(|entry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        !name.starts_with('.') && entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false)
    })
}
