//! 更新下载与安装。
//!
//! 检查与下载的纯逻辑在 `downvid-core::update`（清单发现 + SHA-256 校验）；
//! 这一层只负责：
//!
//!   - 锁存一次检查得到的 [`Plan`]（`planId` 就是 generation 计数）；
//!   - 后台下载、写 `pending-update.json`、发 `update:progress` 事件；
//!   - 各平台的自更新安装（对应 Go `app/internal/update/install_*.go`）。
//!
//! 命令都标了 `#[tauri::command(async)]`：同步命令会在主线程上跑，而这里有
//! 网络请求（检查 / 下载）与解压子进程（安装），卡住主线程就是卡住界面。
//!
//! 安装的共同约束（与 Go 版一致）：macOS / Windows 的替换动作发生在**本进程
//! 退出之后**，所以 `install_update` 返回成功后会延迟一点再退出应用。

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use downvid_core::asset::{self, InstallKind, Platform};
use downvid_core::update::{self, CheckOptions, Plan, Source};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, State};

use crate::{AppState, OpResult, fail, ok};

/// 下载超时。与 Go `context.WithTimeout(..., 30*time.Minute)` 一致。
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(1800);

/// 待安装记录的文件名（数据目录下）。与 Go `pendingUpdatePath` 一致。
const PENDING_FILE: &str = "pending-update.json";
/// 更新下载目录（数据目录下）。与 Go 的 `StateDir: filepath.Join(a.dataDir, "updater")` 一致。
const UPDATER_DIR: &str = "updater";
/// 安装日志（数据目录下）。与 Go `filepath.Join(a.dataDir, "update-install.log")` 一致。
const INSTALL_LOG_FILE: &str = "update-install.log";

// ===== 检查结果的计划锁存 =====

/// 一次检查后锁存的下载计划。
///
/// 前端拿着 `planId` 回来下载时，只能下载**同一次检查**选中的那个产物：
/// 重新查一次最新版会出现「提示 1.15、实际下到 1.16」导致的校验失败。
#[derive(Default)]
struct PlanSlot {
    /// 每次 `check_update` 都递增；`planId` 是它的十进制字符串。
    generation: u64,
    plan: Option<Plan>,
    /// 是否有下载在进行（同时只允许一个）。
    downloading: bool,
}

static PLAN_SLOT: LazyLock<Mutex<PlanSlot>> = LazyLock::new(|| Mutex::new(PlanSlot::default()));

/// 锁住计划槽。锁中毒时取回内部值：这里只有几条赋值，没有会被破坏的不变量。
fn plan_slot() -> MutexGuard<'static, PlanSlot> {
    PLAN_SLOT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// `planId`（generation 字符串）与版本号都必须匹配本次计划。
///
/// 抽成纯函数是为了能单测：写错这里等于允许拿旧计划下载别的版本。
fn plan_is_current(plan_version: &str, generation: u64, version: &str, plan_id: &str) -> bool {
    plan_version == version && !plan_id.is_empty() && plan_id == generation.to_string()
}

/// 目前只有 GitHub 一个源：空值 / `auto` / 未知值都回退到它（与 Go 的
/// `NormalizeSource` 对单源的处理一致）。
fn normalize_source(_raw: &str) -> &'static str {
    Source::GitHub.id()
}

/// 检查更新。
///
/// 返回的扁平字段名与旧 main.rs 的形状逐字一致（前端 `createTauriBindings`
/// 的 `CheckUpdate` 按这些 key 读）：`currentVersion, latestVersion,
/// releaseNotes, releaseDate, hasUpdate, manualOnly, source, incomplete,
/// failedSources`，有可安装计划时另加 `planId`。
#[tauri::command(async)]
pub(crate) fn check_update(_state: State<'_, AppState>, source: String) -> Result<Value, String> {
    let normalized = normalize_source(&source);

    // 先让旧计划失效：这次检查无论成功失败，上一次的 planId 都不能再用。
    let generation = {
        let mut slot = plan_slot();
        slot.generation = slot.generation.wrapping_add(1);
        slot.plan = None;
        slot.generation
    };

    let options = CheckOptions::new(crate::get_version()).only(Source::GitHub);
    let result =
        update::check(&options).map_err(|err| format!("{}:{}", update::error_code(&err), err))?;

    // 只有「真的有新版」且「有本平台可自动安装的产物」才留计划；
    // 与 Go `CheckWML` 一致（`!Available || KindUnsupported` 时 plan 为 nil）。
    let planned = if result.available {
        update::plan(&result).ok()
    } else {
        None
    };

    let plan_id = {
        let mut slot = plan_slot();
        match planned {
            // 检查期间有另一次检查开始过（generation 变了）：不能拿旧结果覆盖新计划
            Some(plan) if slot.generation == generation => {
                slot.plan = Some(plan);
                Some(generation.to_string())
            }
            _ => None,
        }
    };

    let manual_only = result.available && plan_id.is_none();
    let source_field = result
        .source
        .clone()
        .unwrap_or_else(|| normalized.to_string());
    let mut out = json!({
        "currentVersion": result.current_version,
        "latestVersion": result.latest_version,
        "releaseNotes": result.notes,
        "releaseDate": result.published_at,
        "hasUpdate": result.available,
        "manualOnly": manual_only,
        "source": source_field,
        "incomplete": result.incomplete,
        "failedSources": result.failed_sources,
    });
    if let Some(plan_id) = plan_id {
        if let Some(object) = out.as_object_mut() {
            object.insert("planId".to_string(), Value::String(plan_id));
        }
    }
    Ok(out)
}

// ===== 下载 =====

/// 下载进度百分比（0–100 的数值；前端会 `/100` 显示）。
fn percent_of(received: u64, total: u64) -> f64 {
    if total == 0 {
        return 0.0;
    }
    (received as f64 / total as f64 * 100.0).clamp(0.0, 100.0)
}

/// 开始下载。立即返回，进度与结果走 `update:progress` 事件。
///
/// 只做「下载 + 校验 + 记到 pending」，不安装 —— 用户可以继续手头的活，
/// 下次启动时再装（或主动点「重启并安装」）。
#[tauri::command]
pub(crate) fn download_update(
    app: AppHandle,
    state: State<'_, AppState>,
    version: String,
    plan_id: String,
) -> OpResult {
    let plan = {
        let mut slot = plan_slot();
        if slot.downloading {
            return fail("已有更新正在下载");
        }
        let generation = slot.generation;
        let matches = slot
            .plan
            .as_ref()
            .is_some_and(|plan| plan_is_current(&plan.version, generation, &version, &plan_id));
        if !matches {
            return fail("此更新检查结果已失效，请重新检查");
        }
        let Some(plan) = slot.plan.take() else {
            return fail("此更新检查结果已失效，请重新检查");
        };
        slot.downloading = true;
        plan
    };

    let user_data = state.env.user_data();
    let dest_dir = user_data.join(UPDATER_DIR);
    let pending_file = pending_path(&user_data);
    let app_handle = app.clone();
    let spawned = std::thread::Builder::new()
        .name("downvid-update".to_string())
        .spawn(move || {
            run_download(&app_handle, &plan, &dest_dir, &pending_file);
            plan_slot().downloading = false;
        });
    match spawned {
        Ok(_) => ok(),
        Err(err) => {
            plan_slot().downloading = false;
            fail(format!("无法启动更新下载线程：{err}"))
        }
    }
}

/// 后台线程里的下载与校验结果落盘。
fn run_download(app: &AppHandle, plan: &Plan, dest_dir: &Path, pending_file: &Path) {
    let result = plan.download(dest_dir, DOWNLOAD_TIMEOUT, |received, total| {
        let _ = app.emit(
            "update:progress",
            json!({
                "status": "downloading",
                "percent": percent_of(received, total),
                "received": received,
                "total": total,
            }),
        );
    });

    let final_path = match result {
        Ok(path) => path,
        Err(err) => {
            let _ = app.emit(
                "update:progress",
                json!({ "status": "error", "message": err.to_string() }),
            );
            return;
        }
    };

    let pending = PendingUpdate {
        version: plan.version.clone(),
        path: final_path.to_string_lossy().to_string(),
        kind: asset_kind(&plan.asset.name),
        downloaded_at: now_iso(),
    };
    match save_pending(pending_file, &pending) {
        Ok(()) => {
            let _ = app.emit(
                "update:progress",
                json!({ "status": "downloaded", "version": pending.version }),
            );
        }
        Err(err) => {
            let _ = app.emit(
                "update:progress",
                json!({
                    "status": "error",
                    "message": format!("保存更新记录失败：{err}"),
                }),
            );
        }
    }
}

/// 产物名 → Go `update.AssetKind` 的字符串形式。
fn asset_kind(name: &str) -> String {
    kind_label(asset::installable_kind(name, Platform::current())).to_string()
}

/// `InstallKind` → `AssetKind` 字符串（`zip` / `nsis` / `appimage` / `unsupported`）。
fn kind_label(kind: Option<InstallKind>) -> &'static str {
    match kind {
        Some(InstallKind::Zip) => "zip",
        Some(InstallKind::Nsis) => "nsis",
        Some(InstallKind::AppImage) => "appimage",
        None => "unsupported",
    }
}

// ===== 待安装记录（pending-update.json）=====

/// 一次「已下载、待安装」的更新。
///
/// JSON 字段名与 Go `update.PendingUpdate` 逐字一致：
/// `version` / `path` / `kind` / `downloadedAt`。
///
/// `downloadedAt` 是 ISO 时间，便于排查「这个包放太久了」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PendingUpdate {
    version: String,
    path: String,
    #[serde(default)]
    kind: String,
    #[serde(default, rename = "downloadedAt")]
    downloaded_at: String,
}

fn pending_path(user_data: &Path) -> PathBuf {
    user_data.join(PENDING_FILE)
}

/// 原子写入（先写 `.tmp` 再 rename），与 Go `SavePending` 一致。
fn save_pending(path: &Path, pending: &PendingUpdate) -> Result<(), String> {
    let raw = serde_json::to_string_pretty(pending).map_err(|err| err.to_string())?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }
    let tmp = append_suffix(path, ".tmp");
    std::fs::write(&tmp, raw.as_bytes()).map_err(|err| err.to_string())?;
    std::fs::rename(&tmp, path).map_err(|err| {
        let _ = std::fs::remove_file(&tmp);
        err.to_string()
    })
}

/// 读回待安装的更新。
///
/// 文件不存在 / 损坏 / 缺 `path` 或 `version` / 指向的包已被删除，都返回
/// `None` —— 这些情况只是「没有待安装的更新」，不该让调用方处理错误。
/// 包被删除时顺手清掉记录（与 Go `LoadPending` 一致），免得每次启动都尝试
/// 安装一个不存在的文件。
fn load_pending(path: &Path) -> Option<PendingUpdate> {
    let raw = std::fs::read_to_string(path).ok()?;
    let pending: PendingUpdate = serde_json::from_str(&raw).ok()?;
    if pending.path.is_empty() || pending.version.is_empty() {
        return None;
    }
    if std::fs::metadata(&pending.path).is_err() {
        let _ = std::fs::remove_file(path);
        return None;
    }
    Some(pending)
}

/// 删除待安装记录（安装成功后调）。
fn clear_pending(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// 是否有已下载待安装的更新（启动时用来提示）。
#[tauri::command]
pub(crate) fn pending_update_info(state: State<'_, AppState>) -> Value {
    match load_pending(&pending_path(&state.env.user_data())) {
        Some(pending) => json!({
            "pending": true,
            "version": pending.version,
            "kind": pending.kind,
        }),
        None => json!({ "pending": false }),
    }
}

// ===== 安装：CanSelfInstall / InstallTarget =====

/// 拼后缀（保持原路径原样，只追加）。
fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut os = path.as_os_str().to_os_string();
    os.push(suffix);
    PathBuf::from(os)
}

/// 目标路径的父目录；没有父目录时退回 `.`（与 Go `filepath.Dir` 对相对路径的处理一致）。
fn parent_dir(path: &Path) -> PathBuf {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// macOS：exe 在 `<name>.app/Contents/MacOS/<name>`，往上三层是 `.app`。
fn mac_app_bundle(exe: &Path) -> PathBuf {
    let mut current = exe.to_path_buf();
    for _ in 0..3 {
        match current.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => current = parent.to_path_buf(),
            _ => break,
        }
    }
    current
}

/// exe 是否真的位于某个 `.app` 包里。
///
/// Go 版只查 `go run` 的临时目录；Rust 的开发构建落在 `target/debug`，
/// 往上三层会是仓库根目录 —— 照 Go 的规则去替换会移动整个项目目录，
/// 所以 macOS 上额外要求路径形如 `*.app/Contents/MacOS/*`。
fn inside_mac_app_bundle(exe: &Path) -> bool {
    let Some(mac_os_dir) = exe.parent() else {
        return false;
    };
    let Some(contents) = mac_os_dir.parent() else {
        return false;
    };
    let Some(bundle) = contents.parent() else {
        return false;
    };
    mac_os_dir.file_name().is_some_and(|name| name == "MacOS")
        && contents.file_name().is_some_and(|name| name == "Contents")
        && bundle
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(".app"))
}

/// 把路径做词法清理（`.` / `..` / 重复 `/`），等价于 Go `filepath.Clean` 的常见情形。
fn lexical_clean(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => match parts.last() {
                Some(last) if *last != ".." => {
                    parts.pop();
                }
                _ => {
                    if !absolute {
                        parts.push("..");
                    }
                }
            },
            other => parts.push(other),
        }
    }
    let joined = parts.join("/");
    if absolute {
        format!("/{joined}")
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}

/// 是否落在 deb/rpm 安装布局 `/opt/downvid` 下（这类由包管理器维护，应用内替换会
/// 破坏系统包数据库）。
fn is_package_manager_linux_path(path: &str) -> bool {
    let clean = lexical_clean(&path.replace('\\', "/"));
    clean == "/opt/downvid" || clean.starts_with("/opt/downvid/")
}

/// 安装动作要替换的目标路径。
///
/// macOS 是整个 `.app`（只换里面的二进制，Info.plist / Resources 还是旧的）；
/// Windows / Linux 是可执行文件本身；Linux AppImage 运行时 `current_exe()`
/// 指向 `/tmp/.mount_xxx` 里的只读挂载点，必须替换 `APPIMAGE` 指向的原文件。
///
/// `os` 用 Rust 的 `std::env::consts::OS` 命名（`macos` / `windows` / `linux`），
/// 作为参数传入以便单测覆盖三条分支。
fn install_target_for(os: &str, exe: &Path, appimage: Option<&str>) -> PathBuf {
    if os == "linux" {
        if let Some(path) = appimage.filter(|value| !value.is_empty()) {
            return PathBuf::from(lexical_clean(path));
        }
        return exe.to_path_buf();
    }
    if os == "macos" {
        return mac_app_bundle(exe);
    }
    exe.to_path_buf()
}

/// 当前运行方式是否支持自动安装。
///
/// 必被排除的场景（与 Go `CanSelfInstall` 一致）：
///   - 开发模式的临时产物（`go run` / `go-build`，替换了也白换）；
///   - 只读位置：我们自己在目标目录里替换文件，没写权限会静默失败。
///
/// Windows 是例外：替换由 NSIS 安装器完成，它会自己申请管理员权限，应用不需要
/// 对 Program Files 可写。macOS 还要求 exe 真的在 `.app` 里（见
/// [`inside_mac_app_bundle`]）。
fn can_self_install_for(
    os: &str,
    exe: &Path,
    appimage: Option<&str>,
    writable: &dyn Fn(&Path) -> bool,
) -> Result<(), String> {
    let exe_text = exe.to_string_lossy();
    if exe_text.is_empty() {
        return Err("拿不到可执行文件路径".to_string());
    }
    // `go run` 的产物落在临时目录，不是真实安装。统一分隔符后再判断，
    // Windows 的 `\go-build\` 在任何平台上都能识别。
    let normalized = exe_text.replace('\\', "/");
    if normalized.contains("/go-build") || exe_text.contains("___go_build") {
        return Err("开发模式下不支持自动更新，请前往发布页下载".to_string());
    }
    if os == "windows" {
        return Ok(());
    }
    if os == "linux" {
        let appimage = appimage.unwrap_or("");
        if appimage.is_empty() && is_package_manager_linux_path(&exe_text) {
            return Err("当前是系统包管理器安装的版本，请使用 apt/dnf 更新".to_string());
        }
    }
    if os == "macos" && !inside_mac_app_bundle(exe) {
        return Err("当前不是打包后的应用，不支持自动更新，请前往发布页下载".to_string());
    }
    // 真正需要写权限的是目标的**父目录**：
    //   macOS 要把整个 .app 移走再放新的 → /Applications
    //   Linux 要替换 AppImage 文件 → APPIMAGE 所在目录
    let target = install_target_for(os, exe, appimage);
    if !writable(&parent_dir(&target)) {
        return Err("没有写入权限，请手动下载安装包".to_string());
    }
    Ok(())
}

/// 当前进程的 `CanSelfInstall`。
fn can_self_install(exe: &Path) -> Result<(), String> {
    let appimage = std::env::var("APPIMAGE").ok();
    can_self_install_for(
        std::env::consts::OS,
        exe,
        appimage.as_deref(),
        &dir_writable,
    )
}

/// 在目标目录里实际写一个临时文件再删掉：能写才说明这个位置可以由我们替换。
fn dir_writable(dir: &Path) -> bool {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let path = dir.join(format!(".downvid-write-{}-{nanos}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
    {
        Ok(file) => {
            drop(file);
            let _ = std::fs::remove_file(&path);
            true
        }
        Err(_) => false,
    }
}

// ===== 安装：命令入口 =====

/// 应用已下载的更新并重启。
///
/// 三个平台各一套（见下方 `install_*`），共同点：替换动作都在**本进程退出
/// 之后**发生（Linux 除外），所以返回成功后必须延迟一点再退出。
#[tauri::command(async)]
pub(crate) fn install_update(app: AppHandle, state: State<'_, AppState>) -> OpResult {
    let user_data = state.env.user_data();
    let pending_file = pending_path(&user_data);
    let Some(pending) = load_pending(&pending_file) else {
        return fail("没有待安装的更新，请先下载");
    };

    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(_) => return fail("拿不到可执行文件路径"),
    };
    if let Err(reason) = can_self_install(&exe) {
        return fail(reason);
    }

    let log_path = user_data.join(INSTALL_LOG_FILE);
    let package = PathBuf::from(&pending.path);
    if let Err(err) = install_downloaded(&package, &exe, &log_path) {
        return fail(err);
    }

    // 安装已交出去：清掉记录，免得下次启动又尝试装一遍。
    clear_pending(&pending_file);

    // 安装脚本在等这个进程退出。延迟一点再退，让返回值先送达前端。
    let exit_app = app.clone();
    let _ = std::thread::Builder::new()
        .name("downvid-update-exit".to_string())
        .spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            exit_app.exit(0);
        });
    ok()
}

#[cfg(target_os = "macos")]
fn install_downloaded(package: &Path, exe: &Path, log_path: &Path) -> Result<(), String> {
    let bundle = install_target_for("macos", exe, None);
    install_mac(package, &bundle, log_path)
}

#[cfg(target_os = "windows")]
fn install_downloaded(package: &Path, _exe: &Path, log_path: &Path) -> Result<(), String> {
    install_windows(package, log_path)
}

#[cfg(target_os = "linux")]
fn install_downloaded(package: &Path, _exe: &Path, _log_path: &Path) -> Result<(), String> {
    install_linux(package)
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn install_downloaded(_package: &Path, _exe: &Path, _log_path: &Path) -> Result<(), String> {
    Err("当前平台不支持自动更新，请到发布页手动下载".to_string())
}

// ===== 安装：macOS =====

/// macOS 的安装脚本模板。
///
/// 与 Go `install_mac.go` 的 `macInstallScript` 同一套思路（那条路径在 Electron
/// 版跑了很多版本）。核心约束：
///
///   1. 替换整个 `.app`，不是里面那个可执行文件；
///   2. 不能在自己运行时替换自己 —— 等本进程退出 → 备份旧包 → ditto 新包 →
///      失败则回滚 → 重开；
///   3. 去掉隔离属性（Apple Silicon 上带 quarantine 会 `killed: 9`）并重签
///      （不签会被 Gatekeeper 判为已损坏）。
///
/// 占位符 `__LOG__` 等由 [`mac_install_script`] 填成单引号包起来的 shell 字面量。
const MAC_INSTALL_SCRIPT: &str = r#"#!/bin/bash
LOG=__LOG__
PID=__PID__
NEW_APP=__NEW_APP__
TARGET=__TARGET__
BACKUP=__BACKUP__

echo "[$(date)] installing $NEW_APP -> $TARGET" >> "$LOG"

# 等本进程退出（最多 120 秒）
for _ in $(seq 1 240); do
  kill -0 "$PID" 2>/dev/null || break
  sleep 0.5
done
# 再给一点时间让文件句柄释放
sleep 0.5

rm -rf "$BACKUP"
if mv "$TARGET" "$BACKUP"; then
  if ditto "$NEW_APP" "$TARGET"; then
    xattr -dr com.apple.quarantine "$TARGET" 2>/dev/null
    codesign --force --deep --sign - "$TARGET" 2>/dev/null
    rm -rf "$BACKUP"
    echo "[$(date)] installed" >> "$LOG"
    open "$TARGET"
    rm -f "$0"
    exit 0
  fi
  echo "[$(date)] ditto failed, rolling back" >> "$LOG"
  rm -rf "$TARGET"
  mv "$BACKUP" "$TARGET"
  open "$TARGET"
else
  echo "[$(date)] mv failed, target untouched" >> "$LOG"
fi
rm -f "$0"
exit 1
"#;

/// 把字符串转成 bash 单引号字面量。
///
/// Go 用 `%q`（双引号），路径里出现 `$` / 反引号时会被 bash 展开；
/// 单引号字面量没有这个问题，效果等价且更稳。
fn shell_quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// 填充 macOS 安装脚本模板。
fn mac_install_script(
    log_path: &Path,
    pid: u32,
    new_app: &Path,
    target: &Path,
    backup: &Path,
) -> String {
    MAC_INSTALL_SCRIPT
        .replace("__LOG__", &shell_quote(&log_path.to_string_lossy()))
        .replace("__PID__", &shell_quote(&pid.to_string()))
        .replace("__NEW_APP__", &shell_quote(&new_app.to_string_lossy()))
        .replace("__TARGET__", &shell_quote(&target.to_string_lossy()))
        .replace("__BACKUP__", &shell_quote(&backup.to_string_lossy()))
}

/// 源文件是否是普通文件（与 Go `executableExists` 的判定一致）。
#[cfg(target_os = "macos")]
fn regular_file_exists(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file())
        .unwrap_or(false)
}

/// 在目录里找第一个 `.app`（按名字排序，保证结果确定）。
#[cfg(any(target_os = "macos", test))]
fn find_app_bundle(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    let mut names: Vec<_> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .collect();
    names.sort();
    names
        .into_iter()
        .find(|path| path.is_dir() && path.extension().is_some_and(|ext| ext == "app"))
}

/// 在临时目录下创建一个唯一的安装工作目录。
#[cfg(target_os = "macos")]
fn create_work_dir() -> std::io::Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("downvid-install-{}-{nanos}", std::process::id()));
    std::fs::create_dir(&dir)?;
    Ok(dir)
}

/// 写可执行脚本（0o755）。
#[cfg(target_os = "macos")]
fn write_script(path: &Path, body: &str) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, body)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
}

/// 把下载好的 zip 装成新的 `.app`，并重开应用。
///
/// 返回前**不会**真正替换文件（那时本进程还活着），而是启动一个脚本去做。
/// 调用方应在返回后立即退出，让脚本能接管。
#[cfg(target_os = "macos")]
fn install_mac(zip_path: &Path, app_bundle: &Path, log_path: &Path) -> Result<(), String> {
    use std::process::{Command, Stdio};

    if zip_path.as_os_str().is_empty() || app_bundle.as_os_str().is_empty() {
        return Err("缺少安装包或目标路径".to_string());
    }
    if !regular_file_exists(Path::new("/usr/bin/ditto")) {
        return Err("系统缺少 ditto，无法解压安装包".to_string());
    }

    let work_dir = create_work_dir().map_err(|err| format!("创建临时目录失败：{err}"))?;

    // 解压到一个临时目录：解压失败时目标 .app 还完好无损
    let extract_dir = work_dir.join("app");
    let output = Command::new("/usr/bin/ditto")
        .arg("-x")
        .arg("-k")
        .arg(zip_path)
        .arg(&extract_dir)
        .output();
    let output = match output {
        Ok(output) => output,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&work_dir);
            return Err(format!("解压安装包失败：{err}"));
        }
    };
    if !output.status.success() {
        let _ = std::fs::remove_dir_all(&work_dir);
        let mut detail = String::from_utf8_lossy(&output.stdout).into_owned();
        detail.push_str(&String::from_utf8_lossy(&output.stderr));
        return Err(format!("解压安装包失败：{}", detail.trim()));
    }

    let Some(new_app) = find_app_bundle(&extract_dir) else {
        let _ = std::fs::remove_dir_all(&work_dir);
        return Err("安装包里没有找到 .app".to_string());
    };

    // 提前去掉隔离属性与重签：放在脚本里会拖慢「重启后能否立刻用」
    let _ = Command::new("/usr/bin/xattr")
        .args(["-dr", "com.apple.quarantine"])
        .arg(&new_app)
        .output();
    let _ = Command::new("/usr/bin/codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(&new_app)
        .output();

    let backup = append_suffix(app_bundle, ".downvid-old");
    let script = work_dir.join("install.sh");
    let body = mac_install_script(log_path, std::process::id(), &new_app, app_bundle, &backup);
    if let Err(err) = write_script(&script, &body) {
        let _ = std::fs::remove_dir_all(&work_dir);
        return Err(format!("写入安装脚本失败：{err}"));
    }

    // 独立进程跑脚本：它要等我们退出，不能被我们的进程组带走
    let spawned = Command::new("/bin/bash")
        .arg(&script)
        .current_dir(&work_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match spawned {
        Ok(_child) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_dir_all(&work_dir);
            Err(format!("启动安装脚本失败：{err}"))
        }
    }
}

// ===== 安装：Windows =====

/// 生成 Windows 安装批处理的内容（纯字符串逻辑，任何平台都能断言）。
///
/// 三件事缺一不可（与 Go `install_script.go` 一致）：
///   - 等本进程退出：安装器要覆盖正在运行的 exe，文件被占用时 NSIS 会写入失败；
///   - `start /wait`：批处理里直接调用 GUI 程序不会等待，安装没结束就启动了旧版；
///   - 重新启动：NSIS 模板装完不会自动打开应用。
#[cfg(any(target_os = "windows", test))]
fn windows_update_script(installer_path: &str, exe_path: &str) -> String {
    // cmd 会展开 `%VAR%`；路径里出现 `%` 时必须写成 `%%`。
    let escape = |value: &str| value.replace('%', "%%");
    format!(
        "@echo off\r\nping -n 4 127.0.0.1 >nul\r\nstart \"\" /wait \"{}\" /S\r\nstart \"\" \"{}\"\r\n",
        escape(installer_path),
        escape(exe_path)
    )
}

/// 静默运行 NSIS 安装器，装完重新打开应用。
///
/// 返回后调用方应立即退出：批处理会先等本进程结束，再开始安装。
#[cfg(target_os = "windows")]
fn install_windows(installer_path: &Path, _log_path: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    if installer_path.as_os_str().is_empty() {
        return Err("缺少安装包路径".to_string());
    }
    if std::fs::metadata(installer_path).is_err() {
        return Err(format!("安装包不存在：{}", installer_path.display()));
    }
    let exe = std::env::current_exe().map_err(|err| format!("拿不到可执行文件路径：{err}"))?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let script_path =
        std::env::temp_dir().join(format!("downvid-update-{}-{nanos}.bat", std::process::id()));
    let body = windows_update_script(&installer_path.to_string_lossy(), &exe.to_string_lossy());
    if let Err(err) = std::fs::write(&script_path, body) {
        let _ = std::fs::remove_file(&script_path);
        return Err(format!("写入安装脚本失败：{err}"));
    }

    // 隐藏控制台窗口；脚本要活过本进程，所以只 start、不 wait。
    let spawned = Command::new("cmd")
        .arg("/c")
        .arg(&script_path)
        .current_dir(std::env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    match spawned {
        Ok(_child) => Ok(()),
        Err(err) => {
            let _ = std::fs::remove_file(&script_path);
            Err(format!("启动安装脚本失败：{err}"))
        }
    }
}

// ===== 安装：Linux =====

/// 用新的 AppImage 替换当前文件。
///
/// 与 macOS 不同，这里**不做「等自己退出再替换」**：Linux 允许替换正在执行的
/// 文件（inode 引用还在），下次启动就是新版。AppImage 运行时 `current_exe()`
/// 指向只读挂载点里的临时文件，必须替换 `APPIMAGE` 指向的原始文件；deb/rpm
/// 安装到 `/opt/downvid` 的版本由包管理器维护，拒绝应用内替换。
#[cfg(target_os = "linux")]
fn install_linux(new_appimage: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    if new_appimage.as_os_str().is_empty() {
        return Err("缺少安装包路径".to_string());
    }

    let appimage = std::env::var("APPIMAGE")
        .map(|value| value.trim().to_string())
        .unwrap_or_default();
    let current = if appimage.is_empty() {
        let exe = std::env::current_exe().map_err(|_| "拿不到当前可执行文件路径".to_string())?;
        if is_package_manager_linux_path(&exe.to_string_lossy()) {
            return Err("当前是系统包管理器安装的版本，请使用 apt/dnf 更新".to_string());
        }
        exe
    } else {
        PathBuf::from(appimage)
    };
    // 解析符号链接：AppImage 常被软链到 ~/.local/bin
    let current = std::fs::canonicalize(&current).unwrap_or(current);

    let data = std::fs::read(new_appimage).map_err(|err| format!("读取新版本失败：{err}"))?;

    // 先写同目录的临时文件再 rename：rename 是原子的，中途失败不会留下
    // 半个可执行文件
    let tmp = append_suffix(&current, ".new");
    if let Err(err) = std::fs::write(&tmp, &data) {
        return Err(format!("写入新版本失败（可能没有目录写权限）：{err}"));
    }
    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    if let Err(err) = std::fs::rename(&tmp, &current) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("替换可执行文件失败：{err}"));
    }
    Ok(())
}

// ===== 时间 =====

/// 现在（UTC）的 ISO 8601 时间，形如 `2026-12-30T22:50:00Z`。
///
/// 只用于诊断「这个包放太久了」，不需要亚秒精度。Go 侧用 `RFC3339Nano`，
/// 两者都是合法 ISO 时间。
fn now_iso() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    format_iso_utc(seconds)
}

/// Unix 秒 → UTC ISO 时间。
fn format_iso_utc(unix_seconds: u64) -> String {
    let days = (unix_seconds / 86_400) as i64;
    let rest = unix_seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3600,
        (rest % 3600) / 60,
        rest % 60
    )
}

/// 1970-01-01 起的天数 → 公历 (年, 月, 日)。
///
/// Howard Hinnant 的 `civil_from_days` 算法：没有时区库也能算对闰年。
fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365; // [0, 399]
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = doy - (153 * mp + 2) / 5 + 1; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 }; // [1, 12]
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    fn temp_dir(name: &str) -> PathBuf {
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "downvid-updater-{name}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    // ----- pending-update.json -----

    #[test]
    fn pending_json_field_names_match_go() {
        let dir = temp_dir("pending-fields");
        let package = dir.join("DownVid-mac-universal-2.0.0.zip");
        std::fs::write(&package, b"payload").unwrap();
        let file = pending_path(&dir);
        let pending = PendingUpdate {
            version: "2.0.0".to_string(),
            path: package.to_string_lossy().to_string(),
            kind: "zip".to_string(),
            downloaded_at: "2026-12-30T22:50:00Z".to_string(),
        };
        save_pending(&file, &pending).unwrap();

        // 字段名是与 Go 的跨语言契约：改了就认不出上次的待安装记录
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let mut keys: Vec<&str> = raw
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["downloadedAt", "kind", "path", "version"]);

        assert_eq!(load_pending(&file), Some(pending));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_load_ignores_missing_and_corrupt_files() {
        let dir = temp_dir("pending-bad");
        let file = pending_path(&dir);
        assert_eq!(load_pending(&file), None);

        std::fs::write(&file, b"not json").unwrap();
        assert_eq!(load_pending(&file), None);

        // 缺 version 或 path 都只是「没有待安装的更新」
        std::fs::write(&file, br#"{"path":"/tmp/x.zip","version":"","kind":"zip"}"#).unwrap();
        assert_eq!(load_pending(&file), None);
        std::fs::write(&file, br#"{"version":"2.0.0","path":""}"#).unwrap();
        assert_eq!(load_pending(&file), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_load_clears_record_when_package_gone() {
        let dir = temp_dir("pending-gone");
        let file = pending_path(&dir);
        let raw = json!({
            "version": "2.0.0",
            "path": dir.join("deleted.zip").to_string_lossy(),
            "kind": "zip",
            "downloadedAt": "2026-12-30T22:50:00Z",
        });
        std::fs::write(&file, serde_json::to_string(&raw).unwrap()).unwrap();

        assert_eq!(load_pending(&file), None);
        // 记录也要被清掉：否则每次启动都会尝试安装一个不存在的包
        assert!(!file.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pending_load_tolerates_missing_optional_fields() {
        // Go 的 json.Unmarshal 对缺字段是零值；serde 需要显式 default 才对得上
        let dir = temp_dir("pending-optional");
        let package = dir.join("DownVid.AppImage");
        std::fs::write(&package, b"payload").unwrap();
        let file = pending_path(&dir);
        std::fs::write(
            &file,
            json!({
                "version": "2.0.0",
                "path": package.to_string_lossy(),
            })
            .to_string(),
        )
        .unwrap();
        let loaded = load_pending(&file).unwrap();
        assert_eq!(loaded.version, "2.0.0");
        assert_eq!(loaded.kind, "");
        assert_eq!(loaded.downloaded_at, "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ----- 计划锁存 -----

    #[test]
    fn plan_id_must_match_generation_and_version() {
        assert!(plan_is_current("2.0.0", 7, "2.0.0", "7"));
        // 版本不对（哪怕 planId 对）
        assert!(!plan_is_current("2.0.0", 7, "2.0.1", "7"));
        // planId 是旧的 generation
        assert!(!plan_is_current("2.0.0", 7, "2.0.0", "6"));
        // 空 planId 不算匹配
        assert!(!plan_is_current("2.0.0", 7, "2.0.0", ""));
    }

    #[test]
    fn kind_labels_match_go_asset_kind_strings() {
        assert_eq!(kind_label(Some(InstallKind::Zip)), "zip");
        assert_eq!(kind_label(Some(InstallKind::Nsis)), "nsis");
        assert_eq!(kind_label(Some(InstallKind::AppImage)), "appimage");
        assert_eq!(kind_label(None), "unsupported");
    }

    // ----- 进度 -----

    #[test]
    fn percent_is_within_zero_to_hundred() {
        assert_eq!(percent_of(0, 0), 0.0);
        assert_eq!(percent_of(50, 100), 50.0);
        assert_eq!(percent_of(100, 100), 100.0);
        assert_eq!(percent_of(200, 100), 100.0);
    }

    // ----- 时间 -----

    #[test]
    fn iso_time_is_utc_and_handles_leap_years() {
        assert_eq!(format_iso_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_iso_utc(1_700_000_000), "2023-11-14T22:13:20Z");
        // 2024-02-29（闰年）
        assert_eq!(format_iso_utc(1_709_164_800), "2024-02-29T00:00:00Z");
    }

    // ----- CanSelfInstall / InstallTarget -----

    #[test]
    fn can_self_install_rejects_dev_mode() {
        for exe in [
            "/tmp/go-build123/b001/exe/downvid",
            r"C:\Users\me\AppData\Local\Temp\go-build123\b001\exe\downvid.exe",
            "/tmp/___go_build_main_go",
        ] {
            let result = can_self_install_for("linux", Path::new(exe), None, &|_| true);
            assert!(result.is_err(), "{exe} 不该允许自更新");
            assert!(!result.unwrap_err().is_empty());
        }
    }

    #[test]
    fn can_self_install_windows_needs_no_writable_check() {
        let exe = Path::new(r"C:\Program Files\DownVid\downvid.exe");
        let result = can_self_install_for("windows", exe, None, &|_| {
            panic!("Windows 由安装器提权，不应检查应用自身写权限")
        });
        assert!(result.is_ok(), "{:?}", result.err());
    }

    #[test]
    fn can_self_install_checks_parent_directory() {
        let cases = [
            (
                "macos",
                "/Applications/DownVid.app/Contents/MacOS/downvid",
                "/Applications",
            ),
            ("linux", "/home/me/Apps/downvid", "/home/me/Apps"),
        ];
        for (os, exe, want) in cases {
            let checked = RefCell::new(String::new());
            let result = can_self_install_for(os, Path::new(exe), None, &|dir: &Path| {
                *checked.borrow_mut() = dir.to_string_lossy().to_string();
                true
            });
            assert!(result.is_ok(), "{os}: {:?}", result.err());
            assert_eq!(checked.borrow().as_str(), want, "{os} 应检查父目录");
        }
    }

    #[test]
    fn can_self_install_rejects_read_only_location() {
        let result = can_self_install_for(
            "macos",
            Path::new("/Applications/DownVid.app/Contents/MacOS/downvid"),
            None,
            &|_| false,
        );
        assert_eq!(result.unwrap_err(), "没有写入权限，请手动下载安装包");
    }

    #[test]
    fn can_self_install_darwin_requires_app_bundle() {
        // Rust 开发构建（target/debug/downvid-shell）不在 .app 里：
        // 按「往上三层」推导会指向仓库根目录，必须拒绝而不是移动它
        let result = can_self_install_for(
            "macos",
            Path::new("/Users/me/Projects/downvid/target/debug/downvid-shell"),
            None,
            &|_| true,
        );
        assert!(result.is_err());
    }

    #[test]
    fn can_self_install_linux_appimage_target() {
        let checked = RefCell::new(String::new());
        let result = can_self_install_for(
            "linux",
            Path::new("/tmp/.mount_DownVidabc/usr/bin/downvid"),
            Some("/home/me/Downloads/DownVid.AppImage"),
            &|dir: &Path| {
                *checked.borrow_mut() = dir.to_string_lossy().to_string();
                true
            },
        );
        assert!(result.is_ok(), "{:?}", result.err());
        assert_eq!(checked.borrow().as_str(), "/home/me/Downloads");

        // deb/rpm 布局必须拒绝，且不应去做可写检查
        let result = can_self_install_for(
            "linux",
            Path::new("/opt/downvid/usr/bin/downvid"),
            None,
            &|_| panic!("包管理器安装的版本不应做可写检查"),
        );
        let err = result.unwrap_err();
        assert!(err.contains("包管理器"), "{err}");
    }

    #[test]
    fn install_target_uses_app_bundle_and_appimage() {
        assert_eq!(
            install_target_for(
                "macos",
                Path::new("/Applications/DownVid.app/Contents/MacOS/downvid"),
                None
            ),
            PathBuf::from("/Applications/DownVid.app")
        );
        assert_eq!(
            install_target_for("linux", Path::new("/home/me/Apps/downvid"), None),
            PathBuf::from("/home/me/Apps/downvid")
        );
        assert_eq!(
            install_target_for(
                "linux",
                Path::new("/tmp/.mount_x/usr/bin/downvid"),
                Some("/home/me/Downloads/DownVid.AppImage")
            ),
            PathBuf::from("/home/me/Downloads/DownVid.AppImage")
        );
        assert_eq!(
            install_target_for(
                "windows",
                Path::new(r"C:\Program Files\DownVid\downvid.exe"),
                None
            ),
            PathBuf::from(r"C:\Program Files\DownVid\downvid.exe")
        );
    }

    #[test]
    fn package_manager_paths_are_lexically_cleaned() {
        assert!(is_package_manager_linux_path("/opt/downvid"));
        assert!(is_package_manager_linux_path(
            "/opt/downvid/usr/bin/downvid"
        ));
        assert!(is_package_manager_linux_path(
            "/opt/downvid/./usr/../usr/bin/downvid"
        ));
        assert!(!is_package_manager_linux_path("/opt/downvid-old/downvid"));
        assert!(!is_package_manager_linux_path("/home/me/Apps/downvid"));
        assert_eq!(lexical_clean("/opt/downvid/"), "/opt/downvid");
        assert_eq!(lexical_clean("/a/./b/../c"), "/a/c");
    }

    // ----- macOS 安装脚本 -----

    #[test]
    fn shell_quote_handles_spaces_and_single_quotes() {
        assert_eq!(
            shell_quote("/Applications/Test App.app"),
            "'/Applications/Test App.app'"
        );
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn mac_install_script_quotes_paths_and_keeps_rollback() {
        let script = mac_install_script(
            Path::new("/tmp/data dir/update-install.log"),
            4242,
            Path::new("/tmp/work/app/Test App.app"),
            Path::new("/Applications/Test App.app"),
            Path::new("/Applications/Test App.app.downvid-old"),
        );
        assert!(script.starts_with("#!/bin/bash\n"));
        assert!(script.contains("LOG='/tmp/data dir/update-install.log'"));
        assert!(script.contains("PID='4242'"));
        assert!(script.contains("NEW_APP='/tmp/work/app/Test App.app'"));
        assert!(script.contains("TARGET='/Applications/Test App.app'"));
        assert!(script.contains("BACKUP='/Applications/Test App.app.downvid-old'"));
        // 等本进程退出、整包替换、去隔离、重签、失败回滚、重开
        assert!(script.contains(r#"kill -0 "$PID""#));
        assert!(script.contains(r#"mv "$TARGET" "$BACKUP""#));
        assert!(script.contains(r#"ditto "$NEW_APP" "$TARGET""#));
        assert!(script.contains(r#"xattr -dr com.apple.quarantine "$TARGET""#));
        assert!(script.contains(r#"codesign --force --deep --sign - "$TARGET""#));
        assert!(script.contains(r#"mv "$BACKUP" "$TARGET""#));
        assert!(script.contains(r#"open "$TARGET""#));
    }

    #[test]
    fn find_app_bundle_picks_first_dot_app() {
        let dir = temp_dir("appbundle");
        std::fs::create_dir_all(dir.join("Test.app/Contents")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::fs::write(dir.join("readme.txt"), b"x").unwrap();
        assert_eq!(find_app_bundle(&dir), Some(dir.join("Test.app")));
        assert_eq!(find_app_bundle(&dir.join("other")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ----- Windows 安装脚本 -----

    #[test]
    fn windows_update_script_waits_and_restarts() {
        let script = windows_update_script(
            r"C:\Users\me\100%\DownVid-2.0.0-installer.exe",
            r"C:\Program Files\DownVid\downvid.exe",
        );
        assert!(script.starts_with("@echo off\r\n"));
        assert!(script.contains("ping -n 4 127.0.0.1 >nul\r\n"));
        // `%` 必须转义成 `%%`，否则 cmd 会把它当变量展开
        assert!(
            script.contains(r#"start "" /wait "C:\Users\me\100%%\DownVid-2.0.0-installer.exe" /S"#)
        );
        assert!(script.contains(r#"start "" "C:\Program Files\DownVid\downvid.exe""#));
    }
}
