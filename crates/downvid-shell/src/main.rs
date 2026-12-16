//! DownVid 的 Tauri 外壳。
//!
//! 直接复用仓库里已经做完的 Svelte 界面（含样式、i18n、交互），
//! 由 WebView 渲染，避免在另一套 UI 框架里重写一遍。
//!
//! # 命令层与核心的分工
//!
//! 这一层**只做翻译**：前端传 JSON，转成 core 的类型，调用，再把结果转回 JSON。
//! 业务规则一条都不写在这里——它们已经在 `downvid-core` 里被对拍与单测覆盖过了。

mod download;
mod extras;
mod parse;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use downvid_core::appdir::Env;
use downvid_core::parse_run::ParseCache;
use downvid_core::runner::Runner;
use downvid_core::settings::{Settings, Store};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

/// 全局状态。
///
/// 用 `Arc` 包住以便命令之间共享：`Store` 内部有缓存，每次新建会让「刚写过又
/// 立刻读」出现一次磁盘往返。
struct AppState {
    settings: Store,
    history_path: PathBuf,
    env: Env,
    /// 下载执行器：并发上限、进程树终止与进度解析都在 core 里。
    runner: Arc<Runner>,
    /// 直链下载的取消句柄（任务 ID → 取消标记）。
    ///
    /// 直链不走 yt-dlp 子进程，暂停只能通过取消标记通知正在读取的线程。
    direct_cancels: Arc<Mutex<std::collections::BTreeMap<String, downvid_core::fetch::Cancel>>>,
    /// 解析结果缓存：条数与 TTL 上限由 core 的 `ParseCache` 保证。
    parse_cache: ParseCache,
}

/// 命令结果。前端期望「失败靠 reject」，所以这里只返回成功形状。
#[derive(Serialize)]
struct OpResult {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn ok() -> OpResult {
    OpResult {
        ok: true,
        error: None,
    }
}

fn fail(message: impl Into<String>) -> OpResult {
    OpResult {
        ok: false,
        error: Some(message.into()),
    }
}

// ===== 基础信息 =====

#[tauri::command]
fn get_version() -> String {
    option_env!("DOWNVID_APP_VERSION")
        .filter(|version| !version.is_empty())
        .unwrap_or(env!("CARGO_PKG_VERSION"))
        .to_string()
}

#[tauri::command]
fn get_build_date() -> String {
    // 构建日期由 CI 注入；本地构建没有就返回空，前端会隐藏那一行
    option_env!("DOWNVID_BUILD_DATE").unwrap_or("").to_string()
}

#[tauri::command]
fn get_platform() -> String {
    std::env::consts::OS.to_string()
}

#[tauri::command]
fn get_default_download_dir(state: State<'_, AppState>) -> String {
    state.env.downloads_dir().to_string_lossy().to_string()
}

#[tauri::command]
fn get_data_dir(state: State<'_, AppState>) -> String {
    state.env.user_data().to_string_lossy().to_string()
}

#[tauri::command]
fn get_managed_dir(state: State<'_, AppState>) -> String {
    state
        .env
        .managed_bin_dir(Some(&state.env.user_data()))
        .to_string_lossy()
        .to_string()
}

// ===== 设置 =====

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<serde_json::Value, String> {
    let settings = state.settings.load().map_err(|err| err.to_string())?;
    serde_json::to_value(&settings).map_err(|err| err.to_string())
}

/// 按字段合并写入。
///
/// 前端传的是**补丁**而不是整份设置：整份覆盖会把界面上没有的字段抹掉
/// （历史上就是这样把 `depPaths` 弄丢的）。
#[tauri::command]
fn update_settings(state: State<'_, AppState>, patch_json: String) -> OpResult {
    let patch: serde_json::Value = match serde_json::from_str(&patch_json) {
        Ok(value) => value,
        Err(err) => return fail(format!("设置补丁不是合法 JSON：{err}")),
    };
    let Some(patch) = patch.as_object() else {
        return fail("设置补丁必须是对象");
    };

    match state.settings.update(|settings| {
        apply_patch(settings, patch);
    }) {
        Ok(_) => ok(),
        Err(err) => fail(err.to_string()),
    }
}

/// 把前端的补丁字段映射到 `Settings`。
///
/// 未知字段**不报错也不写入**：前端可能超前于后端（例如新版本多了个字段，
/// 而用户还没升级核心），静默忽略比崩掉好。
fn apply_patch(settings: &mut Settings, patch: &serde_json::Map<String, serde_json::Value>) {
    let as_string = |key: &str| patch.get(key).and_then(|v| v.as_str()).map(str::to_string);
    let as_bool = |key: &str| patch.get(key).and_then(|v| v.as_bool());
    let as_i64 = |key: &str| patch.get(key).and_then(|v| v.as_i64());

    if let Some(value) = as_string("downloadDir") {
        settings.download_dir = value;
    }
    if let Some(value) = as_string("filenameTemplate") {
        settings.filename_template = value;
    }
    if let Some(value) = as_string("preferredQuality") {
        settings.preferred_quality = value;
    }
    if let Some(value) = as_string("cookieMode") {
        settings.cookie_mode = value;
    }
    if let Some(value) = as_string("cookiesFile") {
        settings.cookies_file = value;
    }
    if let Some(value) = as_string("proxy") {
        settings.proxy = value;
    }
    if let Some(value) = as_bool("bypassProxy") {
        settings.bypass_proxy = value;
    }
    if let Some(value) = as_bool("autoCheckUpdate") {
        settings.auto_check_update = value;
    }
    if let Some(value) = as_bool("autoDownloadUpdate") {
        settings.auto_download_update = value;
    }
    if let Some(value) = as_string("depMirror") {
        settings.dep_mirror = value;
    }
    if let Some(value) = as_string("updateSource") {
        settings.update_source = value;
    }
    if let Some(value) = as_string("language") {
        settings.language = value;
    }
    if let Some(value) = as_i64("maxConnections") {
        settings.acceleration.max_connections = value;
    }
    if let Some(value) = as_bool("accelerationEnabled") {
        settings.acceleration.enabled = Some(value);
    }
    if let Some(value) = as_string("aria2Path") {
        settings.acceleration.aria2_path = value;
    }
    if let Some(acceleration) = patch.get("acceleration").and_then(|v| v.as_object()) {
        if let Some(enabled) = acceleration.get("enabled").and_then(|v| v.as_bool()) {
            settings.acceleration.enabled = Some(enabled);
        }
        if let Some(value) = acceleration.get("maxConnections").and_then(|v| v.as_i64()) {
            settings.acceleration.max_connections = value;
        }
        if let Some(value) = acceleration.get("aria2Path").and_then(|v| v.as_str()) {
            settings.acceleration.aria2_path = value.to_string();
        }
    }
    if let Some(paths) = patch.get("depPaths").and_then(|v| v.as_object()) {
        let mut map = std::collections::BTreeMap::new();
        for (kind, value) in paths {
            if let Some(path) = value.as_str() {
                map.insert(kind.clone(), path.to_string());
            }
        }
        settings.dep_paths = map;
    }
}

#[tauri::command]
fn reset_settings(state: State<'_, AppState>) -> OpResult {
    match state.settings.save(Settings::defaults()) {
        Ok(()) => ok(),
        Err(err) => fail(err.to_string()),
    }
}

// ===== 历史 =====

fn history_view(state: &AppState) -> Result<Vec<serde_json::Value>, String> {
    let mut records =
        downvid_core::history::load(&state.history_path).map_err(|err| err.to_string())?;
    downvid_core::history::sort_by_created_desc(&mut records);
    downvid_core::history::attach_file_state(&mut records, None);
    records
        .into_iter()
        .map(|record| serde_json::to_value(&record).map_err(|err| err.to_string()))
        .collect()
}

fn emit_history(app: &AppHandle, state: &AppState) {
    if let Ok(rows) = history_view(state) {
        let _ = app.emit("history:updated", rows);
    }
}

#[tauri::command]
fn history_get(state: State<'_, AppState>) -> Result<Vec<serde_json::Value>, String> {
    history_view(&state)
}

#[tauri::command]
fn history_add(app: AppHandle, state: State<'_, AppState>, record: serde_json::Value) -> OpResult {
    let record: downvid_core::history::Record = match serde_json::from_value(record) {
        Ok(record) => record,
        Err(err) => return fail(format!("历史记录格式不对：{err}")),
    };
    let existing = downvid_core::history::load(&state.history_path).unwrap_or_default();
    let id = if record.id.is_empty() {
        format!(
            "{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        )
    } else {
        record.id.clone()
    };
    let created_at = record.created_at.clone();
    let next = downvid_core::history::upsert(existing, record, &id, &created_at, None);
    match downvid_core::history::save(&state.history_path, &next) {
        Ok(()) => {
            emit_history(&app, &state);
            ok()
        }
        Err(err) => fail(err.to_string()),
    }
}

#[tauri::command]
fn history_delete(app: AppHandle, state: State<'_, AppState>, id: String) -> OpResult {
    let records = downvid_core::history::load(&state.history_path).unwrap_or_default();
    let remaining: Vec<_> = records
        .into_iter()
        .filter(|record| record.id != id)
        .collect();
    match downvid_core::history::save(&state.history_path, &remaining) {
        Ok(()) => {
            emit_history(&app, &state);
            ok()
        }
        Err(err) => fail(err.to_string()),
    }
}

#[tauri::command]
fn history_clear(app: AppHandle, state: State<'_, AppState>) -> OpResult {
    match downvid_core::history::save(&state.history_path, &[]) {
        Ok(()) => {
            emit_history(&app, &state);
            ok()
        }
        Err(err) => fail(err.to_string()),
    }
}

// ===== 依赖探测 =====

/// 探测运行依赖。
///
/// 前端结构是 `{kind, found, path, version, source}`；这里用 `appdir::find_tool`
/// 找到路径，再起一次 `--version` 拿版本——探测逻辑本身在核心里，
/// 这一层只负责拼成前端要的形状。
#[tauri::command]
fn detect_dependencies(
    state: State<'_, AppState>,
    manual: Option<serde_json::Value>,
) -> Vec<serde_json::Value> {
    let manual_paths: std::collections::BTreeMap<String, String> = manual
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();

    ["yt-dlp", "ffmpeg", "ffprobe", "aria2"]
        .iter()
        .map(|kind| {
            match downvid_core::appdir::find_tool(&state.env, kind, &manual_paths) {
                Some(path) => {
                    let version = probe_version(&path).unwrap_or_default();
                    serde_json::json!({
                        "kind": kind,
                        "found": true,
                        "path": path.to_string_lossy(),
                        "version": version,
                        // 托管目录里的那份是我们自己下的，标出来便于排障
                        "source": if path.starts_with(state.env.home()) { "managed" } else { "system" },
                    })
                }
                None => serde_json::json!({
                    "kind": kind,
                    "found": false,
                    "reason": "未找到",
                }),
            }
        })
        .collect()
}

fn probe_version(path: &std::path::Path) -> Option<String> {
    let output = std::process::Command::new(path)
        .arg("--version")
        .output()
        .ok()?;
    if !output.status.success() {
        // ffmpeg 不认 --version，用 -version 再试一次
        let retry = std::process::Command::new(path)
            .arg("-version")
            .output()
            .ok()?;
        return String::from_utf8_lossy(&retry.stdout)
            .lines()
            .next()
            .map(|line| line.trim().to_string());
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .map(|line| line.trim().to_string())
}

// ===== 外部动作 =====

#[tauri::command]
fn open_external(url: String) -> OpResult {
    // 只放行 http(s)：设置文件是用户可编辑的 json，
    // 别的协议交给系统打开等于给了它一个任意命令入口
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return fail("只支持 http(s) 链接");
    }
    match open_path_with_system(&url) {
        Ok(()) => ok(),
        Err(err) => fail(err.to_string()),
    }
}

#[tauri::command]
fn show_in_folder(path: String) -> OpResult {
    let target = std::path::Path::new(&path);
    let dir = if target.is_dir() {
        target.to_path_buf()
    } else {
        target
            .parent()
            .map(|parent| parent.to_path_buf())
            .unwrap_or_else(|| target.to_path_buf())
    };
    match open_path_with_system(&dir.to_string_lossy()) {
        Ok(()) => ok(),
        Err(err) => fail(err.to_string()),
    }
}

pub(crate) fn open_path_with_system(target: &str) -> std::io::Result<()> {
    let status = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(target).status()
    } else if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/c", "start", "", target])
            .status()
    } else {
        std::process::Command::new("xdg-open").arg(target).status()
    }?;
    if status.success() {
        Ok(())
    } else {
        Err(std::io::Error::other(format!("退出码 {:?}", status.code())))
    }
}

/// 磁盘剩余空间。
///
/// 用 `df`/`GetDiskFreeSpaceEx` 之外的通用办法：调用 `statvfs` 需要 libc，
/// 这里直接问系统命令，代价是一次进程启动（设置页只在需要时调）。
#[tauri::command]
fn get_disk_space(dir: String) -> serde_json::Value {
    #[cfg(unix)]
    {
        let output = std::process::Command::new("df").args(["-k", &dir]).output();
        if let Ok(output) = output {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(line) = text.lines().nth(1) {
                let fields: Vec<&str> = line.split_whitespace().collect();
                // df -k 的列：Filesystem 1024-blocks Used Available Capacity ...
                if fields.len() >= 4 {
                    if let Ok(available) = fields[3].parse::<u64>() {
                        return serde_json::json!({ "free": available * 1024, "total": 0 });
                    }
                }
            }
        }
    }
    serde_json::json!({ "free": 0, "total": 0, "error": "无法读取磁盘空间" })
}

// ===== 更新 =====

#[tauri::command]
fn check_update(_source: String) -> Result<serde_json::Value, String> {
    let options = downvid_core::update::CheckOptions::new(get_version());

    match downvid_core::update::check(&options) {
        Ok(result) => Ok(serde_json::json!({
            "currentVersion": result.current_version,
            "latestVersion": result.latest_version,
            "releaseNotes": result.notes,
            "releaseDate": result.published_at,
            "hasUpdate": result.available,
            "manualOnly": result.asset.is_none(),
            "source": result.source,
            "incomplete": result.incomplete,
            "failedSources": result.failed_sources,
        })),
        Err(err) => {
            // 失败也说清楚属于哪一类：前端据此显示「无法确认」而不是「已是最新」
            Err(format!(
                "{}:{}",
                downvid_core::update::error_code(&err),
                err
            ))
        }
    }
}

#[tauri::command]
fn is_downloading(state: State<'_, AppState>) -> bool {
    if state.runner.running_count() > 0 {
        return true;
    }
    state
        .direct_cancels
        .lock()
        .map(|map| !map.is_empty())
        .unwrap_or(false)
}

fn main() {
    let env = Env::from_process();
    let user_data = env.user_data();
    let settings_path = env.settings_path(&user_data);
    let history_path = env.history_path(Some(&user_data));

    let state = AppState {
        settings: Store::new(&settings_path),
        history_path,
        env,
        runner: Arc::new(Runner::default()),
        direct_cancels: Arc::new(Mutex::new(std::collections::BTreeMap::new())),
        parse_cache: ParseCache::default(),
    };

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_version,
            get_build_date,
            get_platform,
            get_default_download_dir,
            get_data_dir,
            get_managed_dir,
            get_settings,
            update_settings,
            reset_settings,
            history_get,
            history_add,
            history_delete,
            history_clear,
            detect_dependencies,
            parse::parse,
            parse::parse_dump,
            parse::classify_error,
            parse::diagnostic,
            extras::open_path,
            extras::load_pending_tasks,
            extras::save_pending_tasks,
            extras::get_cookie_status,
            extras::fetch_image,
            extras::read_clipboard,
            extras::pick_directory,
            extras::pick_file,
            extras::test_proxy,
            open_external,
            show_in_folder,
            get_disk_space,
            check_update,
            is_downloading,
            download::start_download,
            download::pause_download,
        ])
        .run(tauri::generate_context!())
        .expect("启动 Tauri 失败");
}
