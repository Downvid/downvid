//! 执行下载：起进程、按行解析、暂停时结束整棵进程树。
//!
//! 对应 `app/internal/download/run.go` + `process_tree*.go`。
//!
//! # 并发模型
//!
//! **一个任务 = 一个子进程，用完即死**。不是常驻 worker，也不是连接池：
//! yt-dlp 每次运行都要重新解析站点、协商格式、断点续传，进程复用没有意义。
//!
//! 并发上限放在**这里**而不是界面。原因：界面重启过一次之后，它记的「在跑几个」
//! 和真实进程数会脱节——界面以为空着 3 个槽，实际还有 3 个进程在吃带宽，
//! 结果同时跑 6 个。上限由持有进程的一方强制，才不会因为界面状态漂移而失效。
//!
//! # 暂停 = 杀进程树
//!
//! `Child::kill()` 只给直接子进程发信号。而启用 aria2 时是这样跑的：
//!
//! ```text
//! DownVid ──spawn──▶ yt-dlp ──spawn──▶ aria2c
//! ```
//!
//! 只杀 yt-dlp 之后 aria2c 变孤儿继续把文件下完：
//!
//! 1. 暂停后 `.part` 还在被写，界面显示的大小继续涨；
//! 2. 恢复时 `.aria2` 控制文件已过时/写坏，判定无法续传 → **从零重下**；
//! 3. 用户点了暂停却仍吃满带宽。
//!
//! POSIX 用进程组解决（`process_group(0)` + `kill(-pid)`）；Windows 没有进程组
//! 信号，只能 `taskkill /T /F`。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use crate::download_args::Options;
use crate::progress::{Event, LineState, parse_line};

/// 默认并发上限。与前端原来的 `maxConcurrentTasks` 一致。
pub const DEFAULT_MAX_CONCURRENT: usize = 3;

/// 结束进程树时的宽限期。
///
/// aria2c 需要时间把 `.aria2` 控制文件写完；直接 SIGKILL 会让它停在上一次
/// auto-save 的状态，恢复时丢最后几秒进度。
pub const KILL_GRACE: Duration = Duration::from_secs(3);

/// 一次下载的执行参数。
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// yt-dlp 可执行文件。
    pub ytdlp_path: PathBuf,
    /// `build_args` 的结果（不含 URL 与 cookie 参数）。
    pub args: Vec<String>,
    /// 目标地址，拼在参数最后。
    pub url: String,
    /// cookie 参数，拼在 URL 之前。
    pub cookie_args: Vec<String>,
    pub output_dir: PathBuf,
    /// 预估流数，用于把两条流的进度合成一个整体百分比。
    pub streams: i64,
    /// 要优先选中的字幕语言。
    pub want_subtitles: Vec<String>,
}

impl RunOptions {
    pub fn new(
        ytdlp_path: impl Into<PathBuf>,
        url: impl Into<String>,
        output_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            ytdlp_path: ytdlp_path.into(),
            args: Vec::new(),
            url: url.into(),
            cookie_args: Vec::new(),
            output_dir: output_dir.into(),
            streams: 1,
            want_subtitles: Vec::new(),
        }
    }

    /// 用 [`crate::download_args::Options`] 填好 URL / 流数 / 字幕语言。
    pub fn with_download_options(mut self, options: &Options) -> Self {
        self.url = options.url.clone();
        self.streams = crate::download_args::expected_streams(options);
        self.want_subtitles = options.subtitles.clone();
        self
    }
}

/// 一次下载的结果。
#[derive(Debug, Clone, Default)]
pub struct RunResult {
    /// 退出码。进程被信号杀死时为 None。
    pub code: Option<i32>,
    /// stderr 全文（诊断用）。
    pub stderr: String,
    /// yt-dlp 报出的产物路径（`[dvfile]` / `[dvsubs]`）。
    pub file_path: String,
    /// 是否是「被暂停」结束的。
    pub paused: bool,
    /// 是否看到过进度。为 false 且退出码非 0 表示**没开始下就失败了**。
    pub started: bool,
}

impl RunResult {
    /// 「尚未开始下载就失败」：调用方据此回退为按 URL 重试。
    ///
    /// 解析阶段缓存的 info JSON 里是 CDN 直链，几小时就过期；拿过期直链起步
    /// 注定失败，退回完整提取比直接报错好。
    pub fn start_error(&self) -> Option<String> {
        match (self.started, self.paused, self.code) {
            (false, false, Some(code)) if code != 0 => {
                Some(format!("yt-dlp 退出码 {code}：{}", tail(&self.stderr, 300)))
            }
            _ => None,
        }
    }
}

/// 执行失败的原因。
#[derive(Debug)]
pub enum RunError {
    /// 已达并发上限。调用方负责排队，不要忙等。
    TooManyTasks { limit: usize },
    /// 同一个任务 ID 已在运行。
    AlreadyRunning,
    /// 进程起不来（路径不对、没有执行权限）。
    Spawn(String),
    /// 等待进程时出错。
    Io(String),
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooManyTasks { limit } => write!(f, "已达并发上限（{limit}），请排队"),
            Self::AlreadyRunning => f.write_str("该任务已在运行"),
            Self::Spawn(detail) => write!(f, "无法启动 yt-dlp：{detail}"),
            Self::Io(detail) => write!(f, "等待进程失败：{detail}"),
        }
    }
}

impl std::error::Error for RunError {}

#[derive(Debug)]
struct RunningTask {
    pid: u32,
    paused: bool,
    started: bool,
}

/// 下载执行器。多处共享时用 `Arc<Runner>`。
#[derive(Debug)]
pub struct Runner {
    running: Mutex<HashMap<String, RunningTask>>,
    max_concurrent: usize,
}

impl Default for Runner {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_CONCURRENT)
    }
}

impl Runner {
    pub fn new(max_concurrent: usize) -> Self {
        Self {
            running: Mutex::new(HashMap::new()),
            max_concurrent: max_concurrent.max(1),
        }
    }

    pub fn max_concurrent(&self) -> usize {
        self.max_concurrent
    }

    /// 当前在跑的任务数（暂停中的任务已经结束进程，不占槽）。
    pub fn running_count(&self) -> usize {
        self.running.lock().map(|map| map.len()).unwrap_or(0)
    }

    pub fn is_running(&self, task_id: &str) -> bool {
        self.running
            .lock()
            .map(|map| map.contains_key(task_id))
            .unwrap_or(false)
    }

    /// 执行一次下载，阻塞到进程退出。
    ///
    /// 事件在**调用线程**上回调：Go 版从 stdin/stdout 两个协程里各自回调，
    /// 调用方必须自己加锁（我们之前修过这个竞态）。这里两个读线程只把行送进
    /// 通道，解析与回调全在调用线程，天然没有并发问题。
    pub fn run(
        &self,
        task_id: &str,
        options: &RunOptions,
        mut on_event: impl FnMut(Event),
    ) -> Result<RunResult, RunError> {
        // 先占位：同一个 task_id 重复调用要挡住，否则暂停会选错进程
        {
            let mut running = self.running.lock().expect("runner mutex poisoned");
            if running.contains_key(task_id) {
                return Err(RunError::AlreadyRunning);
            }
            if running.len() >= self.max_concurrent {
                return Err(RunError::TooManyTasks {
                    limit: self.max_concurrent,
                });
            }
            // 占位用 pid 0：进程起来之后再填真实 pid
            running.insert(
                task_id.to_string(),
                RunningTask {
                    pid: 0,
                    paused: false,
                    started: false,
                },
            );
        }

        let result = self.run_inner(task_id, options, &mut on_event);

        if let Ok(mut running) = self.running.lock() {
            running.remove(task_id);
        }
        result
    }

    fn run_inner(
        &self,
        task_id: &str,
        options: &RunOptions,
        on_event: &mut impl FnMut(Event),
    ) -> Result<RunResult, RunError> {
        let mut command = Command::new(&options.ytdlp_path);
        command
            .args(&options.args)
            .args(&options.cookie_args)
            .arg(&options.url)
            .current_dir(&options.output_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure_child(&mut command);

        let mut child = command
            .spawn()
            .map_err(|err| RunError::Spawn(err.to_string()))?;
        let pid = child.id();
        if let Ok(mut running) = self.running.lock() {
            if let Some(task) = running.get_mut(task_id) {
                task.pid = pid;
            }
        }

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (tx, rx) = channel::<StreamLine>();

        // 两条流各一个读线程：串行读会死锁（管道填满后子进程阻塞）
        let mut readers = Vec::new();
        if let Some(stream) = stdout {
            readers.push(spawn_reader(stream, false, tx.clone()));
        }
        if let Some(stream) = stderr {
            readers.push(spawn_reader(stream, true, tx.clone()));
        }
        drop(tx);

        let mut state = LineState::new(options.streams);
        let mut stderr_buf = String::new();
        let mut file_path = String::new();
        let mut open_streams = readers.len();

        // 主线程消费事件：解析与回调都在这里，不存在跨线程竞态。
        //
        // 这里**不能**简单地「等两个读线程都 EOF」：
        //
        //   yt-dlp ──spawn──▶ aria2c
        //
        // aria2c 继承同一个 stdout/stderr 管道。即使 yt-dlp 已经退出，只要
        // aria2c 还活着，管道就不会关闭，读线程永远等不到 EOF —— 整个
        // `run` 会挂在那里，界面表现为「下载卡住不动」。
        //
        // 所以用「带超时的收取 + 主动探测子进程退出」：进程退出后再给一小段
        // 排空窗口，然后不管管道有没有关都收工。读线程不 join，管道关闭时
        // 它们自己结束。
        let drain_window = Duration::from_millis(300);
        let mut child_exited_at: Option<Instant> = None;

        loop {
            match rx.recv_timeout(Duration::from_millis(100)) {
                Ok(item) => {
                    if item.eof {
                        open_streams = open_streams.saturating_sub(1);
                        if open_streams == 0 {
                            break;
                        }
                        continue;
                    }
                    if item.from_stderr {
                        stderr_buf.push_str(&item.line);
                        stderr_buf.push('\n');
                    }
                    let event = parse_line(&item.line, &mut state, &options.want_subtitles);
                    if let Event::File { path } = &event {
                        file_path = path.clone();
                    }
                    if !matches!(event, Event::Ignored) {
                        on_event(event);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    // 超时才是检查子进程状态的地方：不轮询管道，只问进程
                    if child_exited_at.is_none() {
                        match child.try_wait() {
                            Ok(Some(_)) => child_exited_at = Some(Instant::now()),
                            Ok(None) => {}
                            Err(err) => return Err(RunError::Io(err.to_string())),
                        }
                    }
                    if let Some(at) = child_exited_at {
                        if at.elapsed() >= drain_window {
                            // 进程已退出，排空窗口也过了：孙进程还占着管道，
                            // 但不该让调用方继续等
                            break;
                        }
                    }
                }
            }
        }

        // 读线程**不 join**：孙进程可能还占着管道，join 会永久阻塞。
        // 它们会在管道关闭时自行结束。
        drop(readers);

        let status = child.wait().map_err(|err| RunError::Io(err.to_string()))?;
        let code = status.code();

        let paused = self
            .running
            .lock()
            .map(|map| map.get(task_id).map(|t| t.paused).unwrap_or(false))
            .unwrap_or(false);

        if let Ok(mut running) = self.running.lock() {
            if let Some(task) = running.get_mut(task_id) {
                task.started = state.started;
            }
        }

        Ok(RunResult {
            code,
            stderr: stderr_buf,
            file_path,
            paused,
            started: state.started,
        })
    }

    /// 暂停：结束整棵进程树。
    ///
    /// 立即返回（信号已经发出）。调用方**不要**假设进程已经退出——真正的
    /// 清理发生在 `run` 返回时（那时槽位才释放，续传才好接着用）。
    pub fn pause(&self, task_id: &str) -> bool {
        let pid = {
            let mut running = match self.running.lock() {
                Ok(map) => map,
                Err(_) => return false,
            };
            match running.get_mut(task_id) {
                Some(task) => {
                    task.paused = true;
                    task.pid
                }
                None => return false,
            }
        };
        if pid == 0 {
            // 进程还没起来：标记已暂停，后续 run 会看到
            return true;
        }
        kill_process_tree(pid, KILL_GRACE);
        true
    }
}

/// 从子进程收到的内容：一行文本，或 EOF 标记。
struct StreamLine {
    line: String,
    from_stderr: bool,
    eof: bool,
}

fn spawn_reader(
    stream: impl Read + Send + 'static,
    from_stderr: bool,
    tx: std::sync::mpsc::Sender<StreamLine>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut buffer = Vec::new();
        loop {
            buffer.clear();
            match reader.read_until(b'\n', &mut buffer) {
                Ok(0) => break,
                Ok(_) => {
                    // 去掉行尾换行；`\r` 由解析器处理（aria2 用回车刷新同一行）
                    while matches!(buffer.last(), Some(b'\n')) {
                        buffer.pop();
                    }
                    let line = String::from_utf8_lossy(&buffer).to_string();
                    if tx
                        .send(StreamLine {
                            line,
                            from_stderr,
                            eof: false,
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                Err(_) => break,
            }
        }
        let _ = tx.send(StreamLine {
            line: String::new(),
            from_stderr,
            eof: true,
        });
    })
}

/// 平台相关的启动属性。
fn configure_child(command: &mut Command) {
    // GUI 启动的进程 PATH 只有 /usr/bin:/bin；托管 yt-dlp 是 zipapp，要靠
    // 修好的 PATH 才能找到 3.11+ 的 python3（见 envpath 模块）。
    command.env("PATH", crate::envpath::child_path());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // 成为新进程组组长：暂停时 `kill(-pid)` 能一次收掉 yt-dlp 与它的子进程
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        // CREATE_NO_WINDOW：宿主是 GUI 进程，不隐藏的话每点一次下载就弹一个黑框。
        // CREATE_NEW_PROCESS_GROUP：给 taskkill /T 一个明确的树根。
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
}

/// 结束整棵进程树：先温和信号争取落盘，宽限期后再强杀。
// `libc::kill` 是唯一一处 unsafe：结束进程组没有安全封装。
// 参数只有 pid 与信号编号，没有指针、没有所有权转移，失败也只是返回 -1。
#[allow(unsafe_code)]
pub fn kill_process_tree(pid: u32, grace: Duration) {
    if pid == 0 {
        return;
    }

    #[cfg(unix)]
    {
        // 负 pid = 整个进程组
        unsafe {
            libc::kill(-(pid as i32), libc::SIGTERM);
        }
        let deadline = Instant::now() + grace;
        while Instant::now() < deadline {
            if !is_alive(pid) {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
        if is_alive(pid) {
            // 绝不能留下孤儿进程继续吃带宽
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
    }

    #[cfg(windows)]
    {
        // 必须先 taskkill 再杀父进程：父进程先死就拿不到子进程关系了
        let _ = Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = grace; // Windows 的 taskkill /F 本身就是强杀
    }

    #[cfg(all(not(unix), not(windows)))]
    {
        let _ = grace;
        // 既不是 unix 也不是 windows：只能尽力而为
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
}

/// 进程是否还活着。
#[cfg(unix)]
#[allow(unsafe_code)]
fn is_alive(pid: u32) -> bool {
    // 信号 0 不发送任何信号，只做存在性与权限检查
    let result = unsafe { libc::kill(pid as i32, 0) };
    result == 0
}

#[cfg(not(unix))]
fn is_alive(_pid: u32) -> bool {
    false
}

/// 取字符串末尾 n 个字符（诊断用）。
fn tail(text: &str, n: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= n {
        return text.to_string();
    }
    let start = chars.len() - n;
    format!("…{}", chars[start..].iter().collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::Arc;

    /// 造一个假 yt-dlp：按脚本输出，然后按需 sleep。
    #[cfg(unix)]
    fn fake_ytdlp(dir: &Path, name: &str, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join(name);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "downvid-run-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn runs_and_collects_progress_and_file() {
        let dir = tmp_dir("ok");
        let script = r#"echo "[dvp]5242880|10485760|NA|2097152|12|NA|NA"
echo "[dvpp]Merger|started" >&2
echo "[dvfile]/tmp/out/video.mp4"
exit 0"#;
        let fake = fake_ytdlp(&dir, "yt-dlp", script);

        let runner = Runner::new(2);
        let mut options = RunOptions::new(&fake, "https://example.com/v", &dir);
        options.streams = 1;

        let mut events = Vec::new();
        let result = runner
            .run("t1", &options, |event| events.push(event))
            .expect("应执行成功");

        assert_eq!(result.code, Some(0));
        assert_eq!(result.file_path, "/tmp/out/video.mp4");
        assert!(result.started);
        assert!(!result.paused);
        assert!(result.start_error().is_none());

        // 两个进度模板行 + 合并 + file
        assert!(events.iter().any(|e| matches!(e, Event::Progress { .. })));
        assert!(events.iter().any(|e| matches!(e, Event::Merging { .. })));
        assert!(events.iter().any(|e| matches!(e, Event::File { .. })));

        // 结束后槽位必须释放
        assert_eq!(runner.running_count(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn non_zero_exit_without_progress_is_a_start_error() {
        let dir = tmp_dir("startfail");
        let fake = fake_ytdlp(&dir, "yt-dlp", r#"echo "ERROR: bad url" >&2; exit 1"#);
        let runner = Runner::new(2);
        let options = RunOptions::new(&fake, "https://example.com/v", &dir);

        let result = runner.run("t1", &options, |_| {}).expect("进程本身能跑");
        assert_eq!(result.code, Some(1));
        assert!(!result.started);
        assert!(
            result.start_error().is_some(),
            "没开始就失败要标出来，调用方据此回退为按 URL 重试"
        );
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn enforces_the_concurrency_limit() {
        let dir = tmp_dir("limit");
        let fake = fake_ytdlp(&dir, "yt-dlp", "sleep 2");
        let runner = Arc::new(Runner::new(1));

        let mut options = RunOptions::new(&fake, "https://example.com/v", &dir);
        options.args = vec![];

        let first = {
            let runner = Arc::clone(&runner);
            let options = options.clone();
            thread::spawn(move || runner.run("t1", &options, |_| {}).map(|_| ()))
        };
        // 等它真的占上槽位
        let deadline = Instant::now() + Duration::from_secs(2);
        while runner.running_count() == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }

        // 第二个任务必须被拒——上限在后端强制，界面状态漂移也不会超发
        let err = runner
            .run("t2", &options, |_| {})
            .expect_err("超过上限应被拒绝");
        assert!(matches!(err, RunError::TooManyTasks { limit: 1 }), "{err}");

        runner.pause("t1");
        let _ = first.join();
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_duplicate_task_id() {
        let dir = tmp_dir("dup");
        let fake = fake_ytdlp(&dir, "yt-dlp", "sleep 1");
        let runner = Arc::new(Runner::new(3));
        let options = RunOptions::new(&fake, "https://example.com/v", &dir);

        let handle = {
            let runner = Arc::clone(&runner);
            let options = options.clone();
            thread::spawn(move || runner.run("same", &options, |_| {}).map(|_| ()))
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        while runner.running_count() == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }

        let err = runner
            .run("same", &options, |_| {})
            .expect_err("重复 task id 应被拒绝");
        assert!(matches!(err, RunError::AlreadyRunning), "{err}");

        runner.pause("same");
        let _ = handle.join();
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn pause_kills_the_whole_process_tree() {
        // 这是本模块最重要的行为：只杀 yt-dlp 会让孙进程继续写文件，
        // 恢复时判定无法续传、从零重下。
        let dir = tmp_dir("pause");
        let marker = dir.join("grandchild-alive");
        // 假 yt-dlp 起一个孙进程往 marker 里持续写；暂停后它必须停
        let script = format!(
            r#"( while true; do echo x >> "{marker}"; sleep 0.1; done ) &
sleep 30"#,
            marker = marker.display()
        );
        let fake = fake_ytdlp(&dir, "yt-dlp", &script);
        let runner = Arc::new(Runner::new(2));
        let options = RunOptions::new(&fake, "https://example.com/v", &dir);

        let handle = {
            let runner = Arc::clone(&runner);
            let options = options.clone();
            thread::spawn(move || runner.run("p1", &options, |_| {}))
        };

        // 等孙进程开始写
        let deadline = Instant::now() + Duration::from_secs(5);
        while !marker.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(50));
        }
        assert!(marker.exists(), "孙进程应当已经开始写");

        assert!(runner.pause("p1"), "应能暂停");

        // 暂停后 run 必须在几秒内返回：孙进程即使还占着管道，也不该让
        // 调用方永远等下去（这正是「界面卡住不动」的成因）
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            let result = handle.join().unwrap().map_err(|err| err.to_string());
            let _ = tx.send(result);
        });
        let result = rx
            .recv_timeout(Duration::from_secs(15))
            .expect("暂停后 run 必须返回，不能挂在管道上")
            .expect("run 应正常返回");
        assert!(result.paused, "结果要标记为已暂停");

        // 暂停后孙进程必须停下：再等一会儿，文件大小不该继续增长
        thread::sleep(Duration::from_millis(400));
        let size_after_pause = fs::metadata(&marker).map(|m| m.len()).unwrap_or(0);
        thread::sleep(Duration::from_millis(600));
        let size_later = fs::metadata(&marker).map(|m| m.len()).unwrap_or(0);
        assert_eq!(
            size_after_pause, size_later,
            "孤儿孙进程还在写：{} → {}",
            size_after_pause, size_later
        );

        assert_eq!(runner.running_count(), 0, "结束后槽位必须释放");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn kill_with_zero_pid_is_a_noop() {
        // pid 0 表示「还没起来」，不该误伤别的进程
        kill_process_tree(0, Duration::from_millis(10));
    }

    #[test]
    fn tail_keeps_the_end_of_long_output() {
        let long = "x".repeat(400);
        let out = tail(&long, 10);
        assert!(out.starts_with('…'));
        assert_eq!(out.chars().count(), 11);
        assert_eq!(tail("short", 10), "short");
    }
}
