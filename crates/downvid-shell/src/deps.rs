//! 依赖边车接线：把运行依赖的探测与下载交给 Go 边车 `downvid-deps`。
//!
//! 对应 `app/internal/deps/deps.go`（Manager）与 `app/bindings_download.go`
//! （DetectDependencies / DepsSummary / InstallDeps / CancelDepsInstall /
//! IsInstallingDeps）。探测候选表、镜像回退、SHA-256 校验、解压都在边车里，
//! 这一层只做三件事：
//!
//!  1. 找到边车并拼对参数
//!  2. 解析边车的 JSON / NDJSON 输出
//!  3. 维护「同一时间只允许一个安装」的进程状态与取消
//!
//! 前端事件契约：`deps:progress`，载荷即边车 NDJSON 的每一行 JSON 对象
//! （`{event, tool, downloaded, total, path, message}`，边车附加字段原样透传）。

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use downvid_core::appdir::Env;
use downvid_core::settings::Settings;
use serde_json::{Value, json};
use tauri::{AppHandle, Emitter, State};

use crate::{AppState, OpResult, fail, ok};

/// 探测结果缓存 60 秒，与 Go `deps.Manager.cacheTTL` 一致。
///
/// 每次探测都要真的执行 yt-dlp / ffmpeg（验证能跑），托管副本首次启动 8~12 秒；
/// 界面在依赖页与设置页之间切来切去时不该反复起边车。
const CACHE_TTL: Duration = Duration::from_secs(60);

/// 安装总时限，与 Go 壳 `InstallDeps` 传入的 10 分钟一致。
const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);

/// 取消时先发 SIGTERM，宽限期过后再 SIGKILL（边车解压时可能卡在 I/O 上）。
const KILL_GRACE: Duration = Duration::from_secs(3);

/// 边车支持的全部依赖种类（与 Go `deps.AllKinds` 一致，顺序即校验顺序）。
const ALL_KINDS: [&str; 5] = ["yt-dlp", "ffmpeg", "ffprobe", "aria2", "deno"];

/// 边车缺失 / 探测失败时兜底返回的四项：`(kind, optional)`。
const FALLBACK_KINDS: [(&str, bool); 4] = [
    ("yt-dlp", false),
    ("ffmpeg", false),
    ("ffprobe", true),
    ("aria2", true),
];

/// 边车缺失时的错误文案，与 Go `deps.ErrNoSidecar` 一致。
const NO_SIDECAR: &str = "依赖探测程序缺失（downvid-deps 未打包），无法检测或下载依赖";

// ===== 边车定位 =====

fn sidecar_name(os: &str) -> String {
    if os == "windows" {
        "downvid-deps.exe".to_string()
    } else {
        "downvid-deps".to_string()
    }
}

fn go_os(os: &str) -> &str {
    match os {
        "macos" => "darwin",
        other => other,
    }
}

fn go_arch(arch: &str) -> &str {
    match arch {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        other => other,
    }
}

/// 仓库里构建产物目录名（`<goos>-<goarch>`，如 `darwin-arm64`）。
fn platform_dir(os: &str, arch: &str) -> String {
    format!("{}-{}", go_os(os), go_arch(arch))
}

/// 按优先级列出边车候选路径。
///
/// 1) 环境变量 `DOWNVID_DEPS_BIN`（显式覆盖，测试/排障用）
/// 2) 当前可执行文件同目录（打包时边车与主程序放一起）
/// 3) 开发回退：`<CARGO_MANIFEST_DIR>/../../backend/build/<os>-<arch>/`
///    与 `<CARGO_MANIFEST_DIR>/../../app/internal/sidecar/bin/<goos>-<goarch>/`
fn candidate_paths(
    env_bin: Option<OsString>,
    exe_dir: Option<PathBuf>,
    manifest_dir: Option<&Path>,
    os: &str,
    arch: &str,
) -> Vec<PathBuf> {
    let name = sidecar_name(os);
    let mut out = Vec::new();
    if let Some(raw) = env_bin.filter(|value| !value.is_empty()) {
        out.push(PathBuf::from(raw));
    }
    if let Some(dir) = exe_dir {
        out.push(dir.join(&name));
    }
    if let Some(manifest) = manifest_dir {
        let key = platform_dir(os, arch);
        // 仓库里实际产物是 backend/build/<os>-<arch>/；同时兼容分层的 <os>/<arch>/
        out.push(manifest.join("../../backend/build").join(&key).join(&name));
        out.push(
            manifest
                .join("../../backend/build")
                .join(go_os(os))
                .join(go_arch(arch))
                .join(&name),
        );
        out.push(
            manifest
                .join("../../app/internal/sidecar/bin")
                .join(&key)
                .join(&name),
        );
    }
    out
}

fn first_existing(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates.iter().find(|path| path.is_file()).cloned()
}

/// 定位 `downvid-deps` 边车。找不到时返回错误文案，不 panic。
fn sidecar_path() -> Result<PathBuf, String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let manifest_dir = option_env!("CARGO_MANIFEST_DIR").map(Path::new);
    let candidates = candidate_paths(
        std::env::var_os("DOWNVID_DEPS_BIN"),
        exe_dir,
        manifest_dir,
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    first_existing(&candidates).ok_or_else(|| NO_SIDECAR.to_string())
}

// ===== 探测 =====

#[derive(Clone)]
struct DetectSnapshot {
    platform: String,
    results: Vec<Value>,
}

static DETECT_CACHE: Mutex<Option<(Instant, DetectSnapshot)>> = Mutex::new(None);

fn lock_cache() -> MutexGuard<'static, Option<(Instant, DetectSnapshot)>> {
    DETECT_CACHE
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn invalidate_cache() {
    *lock_cache() = None;
}

fn managed_dir(env: &Env) -> PathBuf {
    env.managed_bin_dir(Some(&env.user_data()))
}

/// 设置里的手动路径 + 前端传入的 `manual` 对象（后者覆盖前者）。
///
/// 与 Go 壳 `DetectDependencies` 一致：设置里的 `depPaths` 与
/// `acceleration.aria2Path` 都会作为 `--manual` 传给边车；前端 `manual`
/// 参数（当前只传 null）作为显式覆盖。
fn manual_paths(settings: Option<&Settings>, frontend: Option<&Value>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(settings) = settings {
        for (kind, path) in &settings.dep_paths {
            let path = path.trim();
            if !path.is_empty() {
                out.insert(kind.clone(), path.to_string());
            }
        }
        let aria2 = settings.acceleration.aria2_path.trim();
        if !aria2.is_empty() {
            out.insert("aria2".to_string(), aria2.to_string());
        }
    }
    if let Some(map) = frontend.and_then(Value::as_object) {
        for (kind, value) in map {
            if let Some(path) = value.as_str().map(str::trim).filter(|p| !p.is_empty()) {
                out.insert(kind.clone(), path.to_string());
            }
        }
    }
    out
}

fn detect_args(managed_dir: &str, manual: &BTreeMap<String, String>) -> Vec<String> {
    let mut args = vec![
        "detect".to_string(),
        "--managed-dir".to_string(),
        managed_dir.to_string(),
    ];
    for (kind, path) in manual {
        args.push("--manual".to_string());
        args.push(format!("{kind}={path}"));
    }
    args.push("--json".to_string());
    args
}

/// 边车 stderr 的最后一行非空文本（错误文案用）。
fn last_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("")
        .to_string()
}

fn exit_detail(status: &std::process::ExitStatus, stderr: &str) -> String {
    let last = last_line(stderr);
    if !last.is_empty() {
        return last;
    }
    match status.code() {
        Some(code) => format!("退出码 {code}"),
        None => "进程被信号终止".to_string(),
    }
}

/// 跑一次 `downvid-deps detect --json` 并解析输出（不经过缓存）。
fn detect_with(
    sidecar: &Path,
    managed: &str,
    settings: Option<&Settings>,
    manual: Option<&Value>,
) -> Result<DetectSnapshot, String> {
    let manual = manual_paths(settings, manual);
    let args = detect_args(managed, &manual);

    let output = Command::new(sidecar)
        .args(&args)
        .env("PATH", downvid_core::envpath::child_path())
        .stdin(Stdio::null())
        .output()
        .map_err(|err| format!("无法启动依赖探测程序：{err}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "依赖探测失败：{}",
            exit_detail(&output.status, &stderr)
        ));
    }

    let payload: Value =
        serde_json::from_slice(&output.stdout).map_err(|err| format!("探测结果解析失败：{err}"))?;
    let platform = payload
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let results = payload
        .get("results")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(DetectSnapshot { platform, results })
}

fn detect_now(state: &AppState, manual: Option<&Value>) -> Result<DetectSnapshot, String> {
    let sidecar = sidecar_path()?;
    let dir = managed_dir(&state.env);
    let settings = state.settings.load().ok();
    detect_with(&sidecar, &dir.to_string_lossy(), settings.as_ref(), manual)
}

/// 带 60 秒缓存的探测。成功结果才进缓存；失败不缓存（下次能重试）。
fn detect_cached(state: &AppState, manual: Option<&Value>) -> Result<DetectSnapshot, String> {
    {
        let guard = lock_cache();
        if let Some((at, snapshot)) = guard.as_ref() {
            if at.elapsed() < CACHE_TTL {
                return Ok(snapshot.clone());
            }
        }
    }
    let snapshot = detect_now(state, manual)?;
    *lock_cache() = Some((Instant::now(), snapshot.clone()));
    Ok(snapshot)
}

/// 边车缺失 / 探测失败时的兜底结果：四项都标「未找到」并带上原因。
fn fallback_results(reason: &str) -> Vec<Value> {
    FALLBACK_KINDS
        .iter()
        .map(|(kind, optional)| {
            let mut item = json!({ "kind": kind, "found": false, "reason": reason });
            if *optional {
                item["optional"] = Value::Bool(true);
            }
            item
        })
        .collect()
}

/// 可选依赖：边车会标 `optional`，这里再按 kind 兜一层（与 Go `Optional` 表一致）。
fn is_optional(kind: &str, result: &Value) -> bool {
    result
        .get("optional")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || matches!(kind, "ffprobe" | "aria2" | "deno")
}

/// 与 Go `deps.Summarize` 一致：只算必需依赖；跳过 optional；缺 → missing，旧 → stale。
fn summarize(results: &[Value]) -> (Vec<String>, Vec<String>) {
    let mut missing = Vec::new();
    let mut stale = Vec::new();
    for item in results {
        let kind = item.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind.is_empty() || is_optional(kind, item) {
            continue;
        }
        let found = item.get("found").and_then(Value::as_bool).unwrap_or(false);
        let is_stale = item.get("stale").and_then(Value::as_bool).unwrap_or(false);
        if !found {
            missing.push(kind.to_string());
        } else if is_stale {
            stale.push(kind.to_string());
        }
    }
    (missing, stale)
}

#[tauri::command(async)]
pub(crate) fn detect_dependencies(state: State<'_, AppState>, manual: Option<Value>) -> Vec<Value> {
    match detect_cached(&state, manual.as_ref()) {
        Ok(snapshot) => snapshot.results,
        Err(reason) => fallback_results(&reason),
    }
}

#[tauri::command(async)]
pub(crate) fn deps_summary(state: State<'_, AppState>) -> Value {
    let dir = managed_dir(&state.env).to_string_lossy().to_string();
    match detect_cached(&state, None) {
        Ok(snapshot) => {
            let (missing, stale) = summarize(&snapshot.results);
            json!({
                "missing": missing,
                "stale": stale,
                "managedDir": dir,
                "platform": snapshot.platform,
            })
        }
        Err(err) => json!({ "error": err }),
    }
}

// ===== 安装 =====

struct InstallOptions {
    only: Vec<String>,
    force: bool,
    mirror: String,
}

fn parse_install_options(opts: Option<&Value>) -> InstallOptions {
    let Some(obj) = opts.and_then(Value::as_object) else {
        return InstallOptions {
            only: Vec::new(),
            force: false,
            mirror: String::new(),
        };
    };
    let only = obj
        .get("only")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|item| item.trim().to_string())
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let force = obj.get("force").and_then(Value::as_bool).unwrap_or(false);
    let mirror = obj
        .get("mirror")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    InstallOptions {
        only,
        force,
        mirror,
    }
}

fn validate_only(only: &[String]) -> Result<(), String> {
    for kind in only {
        if !ALL_KINDS.contains(&kind.as_str()) {
            return Err(format!("未知运行依赖：{kind}"));
        }
    }
    Ok(())
}

fn fetch_args(
    managed_dir: &str,
    only: &[String],
    force: bool,
    mirror: &str,
    proxy: &str,
) -> Vec<String> {
    let mut args = vec![
        "fetch".to_string(),
        "--managed-dir".to_string(),
        managed_dir.to_string(),
    ];
    if !only.is_empty() {
        args.push("--only".to_string());
        args.push(only.join(","));
    }
    if force {
        args.push("--force".to_string());
    }
    if !mirror.is_empty() {
        args.push("--mirror".to_string());
        args.push(mirror.to_string());
    }
    if !proxy.is_empty() {
        args.push("--proxy".to_string());
        args.push(proxy.to_string());
    }
    args.push("--timeout".to_string());
    args.push("600".to_string());
    args
}

/// 安装会话。`pid` 在进程启动后才填上；取消请求可能早于启动，所以同时记 `cancelled`。
struct InstallSlot {
    generation: u64,
    pid: Option<u32>,
    cancelled: bool,
    timed_out: bool,
}

static INSTALL: Mutex<Option<InstallSlot>> = Mutex::new(None);
static INSTALL_GEN: AtomicU64 = AtomicU64::new(0);

fn lock_install() -> MutexGuard<'static, Option<InstallSlot>> {
    INSTALL
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 杀掉整棵进程树：子进程以 `process_group(0)` 启动（pgid == pid），
/// 向负 pid 发信号即可覆盖边车自己再起的子进程（解压等）。
fn signal_process_tree(pid: u32, force: bool) {
    #[cfg(unix)]
    {
        let signal = if force { "-KILL" } else { "-TERM" };
        let _ = Command::new("kill")
            .args([signal, "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(windows)]
    {
        let _ = force;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, force);
    }
}

/// 清理安装会话并返回 `(cancelled, timed_out)`。
fn finish_slot(generation: u64) -> (bool, bool) {
    let mut guard = lock_install();
    match guard.as_ref() {
        Some(slot) if slot.generation == generation => {
            let flags = (slot.cancelled, slot.timed_out);
            *guard = None;
            flags
        }
        _ => (false, false),
    }
}

/// NDJSON 单行 → 事件载荷。日志行、空行、解析失败的行一律忽略（不 panic）。
fn parse_progress_line(line: &str) -> Option<Value> {
    let line = line.trim();
    if line.is_empty() || !line.starts_with('{') {
        return None;
    }
    match serde_json::from_str::<Value>(line) {
        Ok(value) if value.is_object() => Some(value),
        _ => None,
    }
}

fn emit_progress(app: &AppHandle, payload: Value) {
    let _ = app.emit("deps:progress", payload);
}

fn fail_install(app: &AppHandle, message: String) -> OpResult {
    emit_progress(app, json!({ "event": "error", "message": message.clone() }));
    fail(message)
}

/// 总时限看门狗：到点若还是同一会话，标记超时并杀进程树（SIGTERM，宽限后 SIGKILL）。
fn spawn_timeout_watchdog(generation: u64, pid: u32, finished: Arc<AtomicBool>) {
    let spawned = thread::Builder::new()
        .name("downvid-deps-timeout".to_string())
        .spawn(move || {
            let start = Instant::now();
            while !finished.load(Ordering::SeqCst) && start.elapsed() < INSTALL_TIMEOUT {
                thread::sleep(Duration::from_millis(250));
            }
            if finished.load(Ordering::SeqCst) {
                return;
            }
            let marked = {
                let mut guard = lock_install();
                match guard.as_mut() {
                    Some(slot) if slot.generation == generation && slot.pid == Some(pid) => {
                        slot.timed_out = true;
                        true
                    }
                    _ => false,
                }
            };
            if !marked {
                return;
            }
            signal_process_tree(pid, false);
            thread::sleep(KILL_GRACE);
            let still_active = {
                let guard = lock_install();
                matches!(guard.as_ref(), Some(slot) if slot.generation == generation && slot.pid == Some(pid))
            };
            if still_active {
                signal_process_tree(pid, true);
            }
        });
    let _ = spawned;
}

/// 下载并安装依赖。进度通过 `deps:progress` 流式推送；同一时间只允许一个安装。
#[tauri::command(async)]
pub(crate) fn install_deps(
    app: AppHandle,
    state: State<'_, AppState>,
    opts: Option<Value>,
) -> OpResult {
    let options = parse_install_options(opts.as_ref());
    if let Err(err) = validate_only(&options.only) {
        return fail_install(&app, err);
    }
    let sidecar = match sidecar_path() {
        Ok(path) => path,
        Err(err) => return fail_install(&app, err),
    };

    // 先让探测缓存失效：装完路径与版本都不一样了。
    invalidate_cache();

    let generation = {
        let mut guard = lock_install();
        if guard.is_some() {
            return fail_install(&app, "已有依赖下载在进行中".to_string());
        }
        let generation = INSTALL_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        *guard = Some(InstallSlot {
            generation,
            pid: None,
            cancelled: false,
            timed_out: false,
        });
        generation
    };

    let settings = state
        .settings
        .load()
        .unwrap_or_else(|_| Settings::defaults());
    let mirror = if options.mirror.is_empty() {
        settings.dep_mirror.trim().to_string()
    } else {
        options.mirror.clone()
    };
    // 与 Go currentProxy 对齐：bypass_proxy 为真时不传代理。
    let proxy = if settings.bypass_proxy {
        String::new()
    } else {
        settings.proxy.trim().to_string()
    };
    let managed = managed_dir(&state.env).to_string_lossy().to_string();
    let args = fetch_args(&managed, &options.only, options.force, &mirror, &proxy);

    let mut cmd = Command::new(&sidecar);
    cmd.env("PATH", downvid_core::envpath::child_path());
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // 独立进程组：取消时能一次杀掉边车及其子进程。
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW：不弹控制台窗口。
        cmd.creation_flags(0x0800_0000);
    }

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) => {
            finish_slot(generation);
            return fail_install(&app, format!("无法启动依赖下载程序：{err}"));
        }
    };
    let pid = child.id();
    {
        let mut guard = lock_install();
        if let Some(slot) = guard.as_mut().filter(|slot| slot.generation == generation) {
            slot.pid = Some(pid);
            if slot.cancelled {
                signal_process_tree(pid, false);
            }
        }
    }

    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let _ = child.kill();
        let _ = child.wait();
        finish_slot(generation);
        return fail_install(&app, "无法读取依赖下载输出".to_string());
    };

    // stderr 只收集（出错时附在错误文案里）；必须另起线程排空，
    // 否则管道写满时边车会阻塞在写日志上，stdout 也跟着停。
    let stderr_handle = match thread::Builder::new()
        .name("downvid-deps-stderr".to_string())
        .spawn(move || {
            let mut buf = Vec::new();
            let _ = BufReader::new(stderr).read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).to_string()
        }) {
        Ok(handle) => handle,
        Err(err) => {
            let _ = child.kill();
            let _ = child.wait();
            finish_slot(generation);
            return fail_install(&app, format!("无法读取依赖下载输出：{err}"));
        }
    };

    let finished = Arc::new(AtomicBool::new(false));
    spawn_timeout_watchdog(generation, pid, Arc::clone(&finished));

    // 边车的约定：stdout 只放 JSON，日志走 stderr。
    let mut reader = BufReader::new(stdout);
    let mut buf: Vec<u8> = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) => break,
            Ok(_) => {
                let line = String::from_utf8_lossy(&buf);
                if let Some(payload) = parse_progress_line(&line) {
                    emit_progress(&app, payload);
                }
            }
            Err(_) => break,
        }
    }

    let status = child.wait();
    finished.store(true, Ordering::SeqCst);
    let stderr_text = stderr_handle.join().unwrap_or_default();
    let (cancelled, timed_out) = finish_slot(generation);
    invalidate_cache();

    let message = if cancelled {
        Some("已取消".to_string())
    } else if timed_out {
        Some("依赖下载超时，请检查网络后重试".to_string())
    } else {
        match status {
            Ok(status) if status.success() => None,
            Ok(status) => Some(format!(
                "依赖下载失败：{}",
                exit_detail(&status, &stderr_text)
            )),
            Err(err) => Some(format!("依赖下载失败：{err}")),
        }
    };

    match message {
        None => {
            emit_progress(&app, json!({ "event": "done", "message": "依赖已就绪" }));
            ok()
        }
        Some(message) => fail_install(&app, message),
    }
}

/// 取消正在进行的依赖下载：SIGTERM 进程组，宽限后 SIGKILL。
/// 返回是否确实有安装在进行。
#[tauri::command]
pub(crate) fn cancel_deps_install() -> bool {
    let (generation, pid) = {
        let mut guard = lock_install();
        let Some(slot) = guard.as_mut() else {
            return false;
        };
        slot.cancelled = true;
        (slot.generation, slot.pid)
    };
    if let Some(pid) = pid {
        signal_process_tree(pid, false);
        let _ = thread::Builder::new()
            .name("downvid-deps-kill".to_string())
            .spawn(move || {
                thread::sleep(KILL_GRACE);
                let still_active = {
                    let guard = lock_install();
                    matches!(guard.as_ref(), Some(slot) if slot.generation == generation && slot.pid == Some(pid))
                };
                if still_active {
                    signal_process_tree(pid, true);
                }
            });
    }
    // pid 还是 None 也没关系：安装线程启动子进程后会看到 cancelled 并立刻杀。
    true
}

#[tauri::command]
pub(crate) fn is_installing_deps() -> bool {
    lock_install().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_dir_maps_rust_triple_to_go_key() {
        assert_eq!(platform_dir("macos", "aarch64"), "darwin-arm64");
        assert_eq!(platform_dir("macos", "x86_64"), "darwin-amd64");
        assert_eq!(platform_dir("linux", "x86_64"), "linux-amd64");
        assert_eq!(platform_dir("linux", "aarch64"), "linux-arm64");
        assert_eq!(platform_dir("windows", "x86_64"), "windows-amd64");
        // 未知平台原样透传，不 panic
        assert_eq!(platform_dir("freebsd", "riscv64"), "freebsd-riscv64");
    }

    #[test]
    fn sidecar_name_adds_exe_only_on_windows() {
        assert_eq!(sidecar_name("macos"), "downvid-deps");
        assert_eq!(sidecar_name("linux"), "downvid-deps");
        assert_eq!(sidecar_name("windows"), "downvid-deps.exe");
    }

    #[test]
    fn candidate_paths_prioritize_env_then_exe_dir_then_dev_fallbacks() {
        let manifest = Path::new("/repo/crates/downvid-shell");
        let candidates = candidate_paths(
            Some(OsString::from("/custom/downvid-deps")),
            Some(PathBuf::from("/app/bin")),
            Some(manifest),
            "macos",
            "aarch64",
        );
        let strings: Vec<String> = candidates
            .iter()
            .map(|path| path.to_string_lossy().to_string())
            .collect();
        assert_eq!(strings[0], "/custom/downvid-deps");
        assert_eq!(strings[1], "/app/bin/downvid-deps");
        assert!(strings.contains(
            &"/repo/crates/downvid-shell/../../backend/build/darwin-arm64/downvid-deps".to_string()
        ));
        assert!(strings.contains(&"/repo/crates/downvid-shell/../../app/internal/sidecar/bin/darwin-arm64/downvid-deps".to_string()));

        // 空的环境变量不算候选
        let no_env = candidate_paths(None, None, Some(manifest), "linux", "x86_64");
        let names: Vec<String> = no_env
            .iter()
            .map(|path| path.to_string_lossy().to_string())
            .collect();
        assert!(
            names
                .iter()
                .any(|p| p.ends_with("backend/build/linux-amd64/downvid-deps"))
        );
        assert!(
            names
                .iter()
                .any(|p| p.ends_with("sidecar/bin/linux-amd64/downvid-deps"))
        );
        let empty_env = candidate_paths(
            Some(OsString::new()),
            None,
            Some(manifest),
            "linux",
            "x86_64",
        );
        assert_eq!(empty_env.len(), no_env.len());
    }

    #[test]
    fn candidate_paths_windows_uses_exe_suffix() {
        let candidates =
            candidate_paths(None, Some(PathBuf::from("/app")), None, "windows", "x86_64");
        assert_eq!(candidates, vec![PathBuf::from("/app/downvid-deps.exe")]);
    }

    #[test]
    fn first_existing_picks_first_present_candidate() {
        let dir = std::env::temp_dir().join(format!("downvid-deps-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let first = dir.join("missing-deps");
        let second = dir.join("downvid-deps");
        std::fs::write(&second, b"#!/bin/sh\n").expect("write temp sidecar");

        let picked = first_existing(&[first.clone(), second.clone()]);
        assert_eq!(picked, Some(second.clone()));
        assert_eq!(first_existing(&[first]), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manual_paths_merge_settings_and_frontend() {
        let mut settings = Settings::defaults();
        settings
            .dep_paths
            .insert("yt-dlp".to_string(), "/opt/yt-dlp".to_string());
        settings
            .dep_paths
            .insert("ffmpeg".to_string(), "  ".to_string());
        settings.acceleration.aria2_path = "/opt/aria2c".to_string();

        let frontend = json!({ "ffmpeg": "/custom/ffmpeg", "ffprobe": "" });
        let manual = manual_paths(Some(&settings), Some(&frontend));
        assert_eq!(
            manual.get("yt-dlp").map(String::as_str),
            Some("/opt/yt-dlp")
        );
        assert_eq!(manual.get("aria2").map(String::as_str), Some("/opt/aria2c"));
        assert_eq!(
            manual.get("ffmpeg").map(String::as_str),
            Some("/custom/ffmpeg")
        );
        assert!(!manual.contains_key("ffprobe"));

        // 前端 null / 非对象都按「没有覆盖」处理
        let only_settings = manual_paths(Some(&settings), Some(&Value::Null));
        assert_eq!(only_settings.get("ffmpeg").map(String::as_str), None);
        let empty = manual_paths(None, None);
        assert!(empty.is_empty());
    }

    #[test]
    fn detect_args_shape_matches_sidecar_cli() {
        let mut manual = BTreeMap::new();
        manual.insert("aria2".to_string(), "/opt/aria2c".to_string());
        manual.insert("yt-dlp".to_string(), "/opt/yt-dlp".to_string());
        let args = detect_args("/managed/bin", &manual);
        assert_eq!(
            args,
            vec![
                "detect",
                "--managed-dir",
                "/managed/bin",
                "--manual",
                "aria2=/opt/aria2c",
                "--manual",
                "yt-dlp=/opt/yt-dlp",
                "--json",
            ]
        );
        assert_eq!(
            detect_args("/m", &BTreeMap::new()),
            vec!["detect", "--managed-dir", "/m", "--json"]
        );
    }

    #[test]
    fn ndjson_progress_line_parsing() {
        let line = r#"  {"event":"progress","tool":"yt-dlp","downloaded":10,"total":100} "#;
        let parsed = parse_progress_line(line).expect("object line");
        assert_eq!(parsed["event"], "progress");
        assert_eq!(parsed["tool"], "yt-dlp");
        assert_eq!(parsed["downloaded"], 10);
        assert_eq!(parsed["total"], 100);

        // 日志行、空行、坏 JSON、非对象都忽略
        assert!(parse_progress_line("").is_none());
        assert!(parse_progress_line("2026/12/30 22:00:00 yt-dlp progress：10/100").is_none());
        assert!(parse_progress_line("{oops").is_none());
        assert!(parse_progress_line("[1,2,3]").is_none());
        assert!(parse_progress_line("null").is_none());

        // 边车附加字段原样透传
        let done = parse_progress_line(r#"{"event":"done","skipped":true,"message":"依赖已存在"}"#)
            .expect("done line");
        assert_eq!(done["event"], "done");
        assert_eq!(done["skipped"], true);
    }

    #[test]
    fn summarize_matches_go_rules() {
        let results = vec![
            json!({"kind":"yt-dlp","found":false,"reason":"missing"}),
            json!({"kind":"ffmpeg","found":true,"stale":true}),
            json!({"kind":"ffprobe","found":false,"optional":true}),
            json!({"kind":"aria2","found":false,"optional":true}),
            // 没写 optional 字段的 deno 也按 Go 的 Optional 表跳过
            json!({"kind":"deno","found":false}),
        ];
        let (missing, stale) = summarize(&results);
        assert_eq!(missing, vec!["yt-dlp".to_string()]);
        assert_eq!(stale, vec!["ffmpeg".to_string()]);

        // found 且不旧、以及非 optional 的缺失都会正确归类
        let results = vec![
            json!({"kind":"yt-dlp","found":true}),
            json!({"kind":"ffmpeg","found":false}),
            json!({"kind":"aria2","found":true,"stale":true,"optional":true}),
        ];
        let (missing, stale) = summarize(&results);
        assert_eq!(missing, vec!["ffmpeg".to_string()]);
        assert!(stale.is_empty());

        // 空结果
        let (missing, stale) = summarize(&[]);
        assert!(missing.is_empty() && stale.is_empty());
    }

    #[test]
    fn fallback_results_cover_four_kinds_with_optional_flags() {
        let items = fallback_results("边车缺失");
        let kinds: Vec<&str> = items
            .iter()
            .map(|item| item["kind"].as_str().unwrap_or(""))
            .collect();
        assert_eq!(kinds, vec!["yt-dlp", "ffmpeg", "ffprobe", "aria2"]);
        for item in &items {
            assert_eq!(item["found"], false);
            assert_eq!(item["reason"], "边车缺失");
        }
        assert!(items[0].get("optional").is_none());
        assert!(items[1].get("optional").is_none());
        assert_eq!(items[2]["optional"], true);
        assert_eq!(items[3]["optional"], true);
    }

    #[test]
    fn install_options_parse_and_validate() {
        let opts = json!({"only":["yt-dlp"," ffmpeg ", ""],"force":true,"mirror":" ghproxy "});
        let parsed = parse_install_options(Some(&opts));
        assert_eq!(
            parsed.only,
            vec!["yt-dlp".to_string(), "ffmpeg".to_string()]
        );
        assert!(parsed.force);
        assert_eq!(parsed.mirror, "ghproxy");
        assert!(validate_only(&parsed.only).is_ok());

        let empty = parse_install_options(None);
        assert!(empty.only.is_empty());
        assert!(!empty.force);
        assert!(empty.mirror.is_empty());

        let bad = parse_install_options(Some(&json!({"only":["nope"]})));
        assert_eq!(
            validate_only(&bad.only),
            Err("未知运行依赖：nope".to_string())
        );
        // deno 是边车支持的合法种类
        assert!(validate_only(&["deno".to_string()]).is_ok());
    }

    #[test]
    fn fetch_args_shape_matches_sidecar_cli() {
        let full = fetch_args(
            "/managed",
            &["yt-dlp".to_string(), "ffmpeg".to_string()],
            true,
            "auto",
            "http://127.0.0.1:7890",
        );
        assert_eq!(
            full,
            vec![
                "fetch",
                "--managed-dir",
                "/managed",
                "--only",
                "yt-dlp,ffmpeg",
                "--force",
                "--mirror",
                "auto",
                "--proxy",
                "http://127.0.0.1:7890",
                "--timeout",
                "600",
            ]
        );

        // 可选参数为空时不传
        let minimal = fetch_args("/managed", &[], false, "", "");
        assert_eq!(
            minimal,
            vec!["fetch", "--managed-dir", "/managed", "--timeout", "600"]
        );
    }

    #[test]
    fn smoke_detect_with_repo_sidecar() {
        // 本机没有编过边车时（CI）直接跳过；有则真实跑一次 detect。
        let Ok(sidecar) = sidecar_path() else {
            return;
        };
        let managed =
            std::env::temp_dir().join(format!("downvid-deps-smoke-{}", std::process::id()));
        let snapshot = detect_with(&sidecar, &managed.to_string_lossy(), None, None)
            .expect("边车 detect 应成功");
        assert!(
            snapshot.platform.contains('/'),
            "platform={}",
            snapshot.platform
        );
        let kinds: Vec<&str> = snapshot
            .results
            .iter()
            .filter_map(|item| item["kind"].as_str())
            .collect();
        for kind in ["yt-dlp", "ffmpeg", "ffprobe", "aria2"] {
            assert!(kinds.contains(&kind), "缺少 {kind}：{kinds:?}");
        }
        let (missing, stale) = summarize(&snapshot.results);
        assert!(!missing.iter().any(|k| k == "ffprobe" || k == "aria2"));
        let _ = stale;
    }

    #[test]
    fn last_line_picks_non_empty_trailing_line() {
        assert_eq!(last_line("first\nsecond\n\n"), "second");
        assert_eq!(last_line("  only  "), "only");
        assert_eq!(last_line(""), "");
    }
}
