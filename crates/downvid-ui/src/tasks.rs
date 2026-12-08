//! 把核心的下载执行器接到界面上。
//!
//! 这里只做三件事：**发现 yt-dlp**、**翻译进度事件**、**在 UI 线程上更新模型**。
//! 真正的进程管理在 `downvid_core::runner`，界面这一层不持有任何状态机。
//!
//! # 为什么进度要经通道回到 UI 线程
//!
//! Slint 的属性不是线程安全的：从下载线程直接 `set_tasks` 是未定义行为。
//! 所以下载线程只往通道里塞「快照」，UI 线程用 `Timer` 定期取，取到才写模型。
//! Timer 而不是 `invoke_from_event_loop`：后者每个进度行（每秒几十条）都会
//! 唤醒一次事件循环，进度条反而变卡。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use downvid_core::appdir::{Env, find_tool};
use downvid_core::download_args::{BuildContext, Options as ArgsOptions, build_args};
use downvid_core::progress::Event;
use downvid_core::runner::{RunOptions, Runner};

use crate::Task;
use crate::i18n::Strings;

/// 一条任务的运行状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Downloading,
    Merging,
    Completed,
    Failed,
    Paused,
}

impl TaskState {
    fn kind(self) -> i32 {
        match self {
            // 与 result_view.slint 的 Task.kind 约定一致：
            // 0 下载中 / 1 暂停 / 2 完成 / 3 合并
            Self::Downloading => 0,
            Self::Paused => 1,
            Self::Completed => 2,
            Self::Merging => 3,
            // 失败暂时复用「暂停」的视觉（灰），文案区分
            Self::Failed => 1,
        }
    }
}

/// 一条任务在内存里的状态。
#[derive(Debug, Clone)]
pub struct TaskEntry {
    pub id: String,
    pub title: String,
    pub meta: String,
    pub state: TaskState,
    /// 0..1
    pub progress: f64,
    pub detail: String,
    pub accent_ok: bool,
}

/// UI 线程与下载线程之间的消息。
enum Message {
    Update(TaskEntry),
    /// 请求结束：`run` 已返回。
    ///
    /// `file_path` 与 `error` 由 UI 层显示（完成时给路径，失败时给原因），
    /// 不参与任务行本身——那两栏已经由 `Update` 填好了。
    Done {
        id: String,
        file_path: String,
        error: Option<String>,
    },
}

/// 一条待汇报的完成/失败通知。
#[derive(Debug, Clone)]
pub struct Finished {
    #[allow(dead_code)] // 保留 id 便于将来按任务定位（例如「打开所在文件夹」）
    pub id: String,
    pub file_path: String,
    pub error: Option<String>,
}

/// 任务管理器。UI 持有它，下载线程持有它。
pub struct Tasks {
    entries: Arc<Mutex<BTreeMap<String, TaskEntry>>>,
    order: Arc<Mutex<Vec<String>>>,
    runner: Arc<Runner>,
    tx: Sender<Message>,
    /// `Receiver` 不是 `Sync`，而 `Tasks` 要跨线程共享（下载线程 + UI 线程）。
    /// 包一层 `Mutex` 就够了：`drain` 本来就需要独占接收端。
    rx: Mutex<Receiver<Message>>,
    /// 已标记暂停的任务：`run` 返回后据此决定状态。
    paused: Arc<Mutex<std::collections::HashSet<String>>>,
    /// 待汇报的结束通知。
    finished: Arc<Mutex<Vec<Finished>>>,
    /// 已结束的任务 id。
    ///
    /// 用来**丢弃迟到的进度消息**：`run` 返回后通道里可能还压着几条 Update，
    /// 它们会把已完成的条目改回「下载中」，界面就永远停在 99%。
    /// 这是跑测试时抓到的真实竞态，不是测试写法问题。
    done_ids: Arc<Mutex<std::collections::HashSet<String>>>,
    pub ytdlp_path: Option<PathBuf>,
    pub aria2_path: Option<PathBuf>,
    pub ffmpeg_dir: Option<PathBuf>,
}

impl Tasks {
    /// 按 `appdir` 的规则发现依赖。找不到 yt-dlp 时管理仍能创建，
    /// 只在真正下载时给出明确错误。
    pub fn new(env: &Env) -> Self {
        let manual = BTreeMap::new();
        let ytdlp_path = find_tool(env, "yt-dlp", &manual);
        let aria2_path = find_tool(env, "aria2", &manual);
        let ffmpeg_dir =
            find_tool(env, "ffmpeg", &manual).and_then(|p| p.parent().map(|d| d.to_path_buf()));
        let (tx, rx) = channel();
        Self {
            entries: Arc::new(Mutex::new(BTreeMap::new())),
            order: Arc::new(Mutex::new(Vec::new())),
            runner: Arc::new(Runner::default()),
            tx,
            rx: Mutex::new(rx),
            paused: Arc::new(Mutex::new(std::collections::HashSet::new())),
            finished: Arc::new(Mutex::new(Vec::new())),
            done_ids: Arc::new(Mutex::new(std::collections::HashSet::new())),
            ytdlp_path,
            aria2_path,
            ffmpeg_dir,
        }
    }

    /// 起一个真实下载。返回任务 id。
    ///
    /// `url` 与 `format_id` 来自界面；`output_dir` 来自设置。
    pub fn start(
        &self,
        id: String,
        title: String,
        url: String,
        format_id: String,
        output_dir: PathBuf,
        streams: i64,
    ) -> Result<(), String> {
        let Some(ytdlp) = self.ytdlp_path.clone() else {
            return Err("找不到 yt-dlp，请先在「设置 → 运行依赖」里安装".to_string());
        };

        let mut options = ArgsOptions::new(url.clone(), format_id.clone());
        options.task_id = id.clone();
        let ctx = BuildContext {
            aria2_path: self
                .aria2_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            ffmpeg_location: self
                .ffmpeg_dir
                .as_ref()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(),
            js_runtime: None,
            extractor_args: Vec::new(),
        };
        let args = build_args(&options, &output_dir, &ctx);

        let mut run_options = RunOptions::new(&ytdlp, url, &output_dir);
        run_options.args = args;
        run_options.streams = streams.max(1);
        run_options.want_subtitles = options.subtitles.clone();

        {
            let mut entries = self.entries.lock().expect("tasks mutex");
            entries.insert(
                id.clone(),
                TaskEntry {
                    id: id.clone(),
                    title,
                    meta: format_id.clone(),
                    state: TaskState::Downloading,
                    progress: 0.0,
                    detail: String::new(),
                    accent_ok: false,
                },
            );
            let mut order = self.order.lock().expect("order mutex");
            if !order.contains(&id) {
                order.push(id.clone());
            }
        }

        let entries = Arc::clone(&self.entries);
        let tx = self.tx.clone();
        let runner = Arc::clone(&self.runner);
        let paused = Arc::clone(&self.paused);
        let done_ids = Arc::clone(&self.done_ids);
        let task_id = id.clone();

        std::thread::spawn(move || {
            // 进度事件在**这个线程**上累积，只在有意义的变化时发消息，
            // 避免每秒几十条把 UI 线程刷爆
            let mut last_sent = std::time::Instant::now();
            let mut pending_update: Option<TaskEntry> = None;

            let result = runner.run(&task_id, &run_options, |event| {
                let Some(entry) = entries
                    .lock()
                    .ok()
                    .and_then(|mut map| map.get_mut(&task_id).cloned())
                else {
                    return;
                };
                let mut entry = entry;
                match event {
                    Event::Progress {
                        overall_percent,
                        speed,
                        eta,
                        ..
                    } => {
                        entry.state = TaskState::Downloading;
                        entry.progress = (overall_percent / 100.0).clamp(0.0, 1.0);
                        entry.detail = match (speed.is_empty(), eta.is_empty()) {
                            (false, false) => format!("{speed} · 剩余 {eta}"),
                            (false, true) => speed,
                            (true, false) => format!("剩余 {eta}"),
                            (true, true) => String::new(),
                        };
                    }
                    Event::Merging { message } => {
                        entry.state = TaskState::Merging;
                        entry.progress = 0.99;
                        entry.detail = message.message_zh().to_string();
                    }
                    Event::File { .. } => {
                        entry.progress = 1.0;
                    }
                    Event::Ignored => return,
                }
                if let Ok(mut map) = entries.lock() {
                    map.insert(task_id.clone(), entry.clone());
                }
                pending_update = Some(entry);

                // 每 120ms 最多推一次：进度条不需要 60fps 的更新
                if last_sent.elapsed() >= std::time::Duration::from_millis(120) {
                    last_sent = std::time::Instant::now();
                    if let Some(entry) = pending_update.take() {
                        let _ = tx.send(Message::Update(entry));
                    }
                }
            });

            // 先把需要的字段摘出来：后面会 move `result` 进 match
            let file_path = result
                .as_ref()
                .map(|r| r.file_path.clone())
                .unwrap_or_default();

            // 收尾：把最终状态推给 UI
            let (final_entry, error) = match result {
                Ok(result) if result.paused => {
                    let paused_by_user = paused
                        .lock()
                        .map(|set| set.contains(&task_id))
                        .unwrap_or(false);
                    let state = if paused_by_user {
                        TaskState::Paused
                    } else {
                        TaskState::Failed
                    };
                    (
                        TaskEntry {
                            id: task_id.clone(),
                            title: String::new(),
                            meta: String::new(),
                            state,
                            progress: 0.0,
                            detail: if paused_by_user {
                                "已暂停"
                            } else {
                                "已中断"
                            }
                            .to_string(),
                            accent_ok: false,
                        },
                        None,
                    )
                }
                Ok(result) if result.code == Some(0) => (
                    TaskEntry {
                        id: task_id.clone(),
                        title: String::new(),
                        meta: String::new(),
                        state: TaskState::Completed,
                        progress: 1.0,
                        detail: "已完成".to_string(),
                        accent_ok: true,
                    },
                    None,
                ),
                Ok(result) => (
                    TaskEntry {
                        id: task_id.clone(),
                        title: String::new(),
                        meta: String::new(),
                        state: TaskState::Failed,
                        progress: 0.0,
                        detail: format!("失败（退出码 {:?}）", result.code),
                        accent_ok: false,
                    },
                    Some(
                        result
                            .start_error()
                            .unwrap_or_else(|| "下载失败".to_string()),
                    ),
                ),
                Err(err) => (
                    TaskEntry {
                        id: task_id.clone(),
                        title: String::new(),
                        meta: String::new(),
                        state: TaskState::Failed,
                        progress: 0.0,
                        detail: err.to_string(),
                        accent_ok: false,
                    },
                    Some(err.to_string()),
                ),
            };

            // 先登记「已结束」，再写最终状态：这样 drain 里任何迟到的
            // Update 都会被丢掉
            if let Ok(mut set) = done_ids.lock() {
                set.insert(task_id.clone());
            }

            // 合并最终状态到已有条目上：title / meta 由 UI 侧维护，
            // 这里只覆盖状态字段
            if let Ok(mut map) = entries.lock() {
                if let Some(existing) = map.get_mut(&task_id) {
                    existing.state = final_entry.state;
                    existing.progress = final_entry.progress;
                    existing.detail = final_entry.detail;
                    existing.accent_ok = final_entry.accent_ok;
                }
            }

            let _ = tx.send(Message::Done {
                id: task_id,
                file_path,
                error,
            });
        });

        Ok(())
    }

    /// 暂停：结束整棵进程树。
    pub fn pause(&self, id: &str) -> bool {
        if let Ok(mut set) = self.paused.lock() {
            set.insert(id.to_string());
        }
        let ok = self.runner.pause(id);
        if ok {
            if let Ok(mut map) = self.entries.lock() {
                if let Some(entry) = map.get_mut(id) {
                    entry.state = TaskState::Paused;
                    entry.detail = "已暂停".to_string();
                }
            }
        }
        ok
    }

    /// 取走自上次以来的所有消息，应用到条目上，返回要渲染的列表。
    pub fn drain(&self, strings: &Strings) -> Vec<Task> {
        let Ok(rx) = self.rx.lock() else {
            return Vec::new();
        };
        while let Ok(message) = rx.try_recv() {
            match message {
                Message::Update(patch) => {
                    // 迟到的进度消息不能覆盖已完成的条目
                    let already_done = self
                        .done_ids
                        .lock()
                        .map(|set| set.contains(&patch.id))
                        .unwrap_or(false);
                    if already_done {
                        continue;
                    }
                    if let Ok(mut map) = self.entries.lock() {
                        if let Some(entry) = map.get_mut(&patch.id) {
                            entry.state = patch.state;
                            entry.progress = patch.progress;
                            if !patch.detail.is_empty() {
                                entry.detail = patch.detail;
                            }
                        }
                    }
                }
                Message::Done {
                    id,
                    file_path,
                    error,
                } => {
                    if let Ok(mut list) = self.finished.lock() {
                        list.push(Finished {
                            id,
                            file_path,
                            error,
                        });
                    }
                }
            }
        }

        let order = self.order.lock().map(|o| o.clone()).unwrap_or_default();
        let entries = self.entries.lock().map(|e| e.clone()).unwrap_or_default();
        order
            .iter()
            .filter_map(|id| entries.get(id))
            .map(|entry| Task {
                title: entry.title.clone().into(),
                meta: entry.meta.clone().into(),
                progress: entry.progress as f32,
                state_text: state_text(entry.state, strings).into(),
                detail: entry.detail.clone().into(),
                kind: entry.state.kind(),
                accent_ok: entry.accent_ok,
            })
            .collect()
    }

    /// 取走待汇报的结束通知（完成给路径、失败给原因）。
    pub fn take_finished(&self) -> Vec<Finished> {
        self.finished
            .lock()
            .map(|mut list| std::mem::take(&mut *list))
            .unwrap_or_default()
    }

    /// 当前任务 id 的顺序（界面按行号索引）。
    pub fn task_ids(&self) -> Vec<String> {
        self.order.lock().map(|o| o.clone()).unwrap_or_default()
    }

    pub fn has_running(&self) -> bool {
        self.runner.running_count() > 0
    }
}

fn state_text(state: TaskState, strings: &Strings) -> &'static str {
    match state {
        TaskState::Downloading => strings.state_downloading,
        TaskState::Merging => strings.state_merging,
        TaskState::Completed => strings.state_completed,
        TaskState::Paused => strings.state_paused,
        TaskState::Failed => strings.state_failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use downvid_core::appdir::Os;

    /// 造一份「HOME 指向临时目录」的环境，并在 `~/.downvid/runtime/bin/` 放一个假的 yt-dlp。
    ///
    /// 这样 `Tasks::new` 会走与真实环境完全相同的发现逻辑，而不是注入一个路径。
    #[cfg(unix)]
    fn env_with_fake_ytdlp(dir: &std::path::Path, script: &str) -> Env {
        use std::os::unix::fs::PermissionsExt;
        let bin = dir.join(".downvid").join("runtime").join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let path = bin.join("yt-dlp");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        Env {
            os: Os::Other,
            home: Some(dir.as_os_str().to_owned()),
            temp: std::env::temp_dir(),
            ..Env::default()
        }
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "downvid-tasks-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(unix)]
    #[test]
    fn discovers_managed_ytdlp() {
        let dir = tmp_dir("discover");
        let env = env_with_fake_ytdlp(&dir, "exit 0");
        let tasks = Tasks::new(&env);
        assert!(
            tasks.ytdlp_path.is_some(),
            "应发现 ~/.downvid/runtime/bin/yt-dlp"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_ytdlp_fails_with_an_actionable_message() {
        let dir = tmp_dir("missing");
        let env = Env {
            os: Os::Other,
            home: Some(dir.as_os_str().to_owned()),
            temp: std::env::temp_dir(),
            ..Env::default()
        };
        let mut tasks = Tasks::new(&env);
        // 显式清掉：这台机器的 PATH 里可能就有 yt-dlp，
        // 依赖「机器上没装」的测试会在开发机上假通过、在 CI 上又可能反过来
        tasks.ytdlp_path = None;
        let err = tasks
            .start(
                "t".into(),
                "title".into(),
                "https://example.com/v".into(),
                "137".into(),
                dir.clone(),
                1,
            )
            .expect_err("没有 yt-dlp 时必须报错");
        // 报错要能指向下一步动作，而不是只说「失败」
        assert!(err.contains("yt-dlp"), "{err}");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn runs_a_real_download_and_reports_progress_then_completion() {
        // 端到端：发现 → 起进程 → 解析进度 → 消息传回 → 应用到条目
        let dir = tmp_dir("e2e");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let script = r#"echo "[dvp]5242880|10485760|NA|2097152|12|NA|NA"
echo "[dvpp]Merger|started" >&2
echo "[dvfile]/tmp/done.mp4"
exit 0"#;
        let env = env_with_fake_ytdlp(&dir, script);
        let tasks = Tasks::new(&env);
        let strings = crate::i18n::strings(crate::i18n::Lang::ZhCn);

        tasks
            .start(
                "t1".into(),
                "示例视频".into(),
                "https://example.com/v".into(),
                "137".into(),
                out,
                1,
            )
            .expect("应能开始");

        // 轮询到任务完成（最多 10 秒）
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut finished = Vec::new();
        while std::time::Instant::now() < deadline {
            finished = tasks.take_finished();
            let _ = tasks.drain(&strings);
            if !finished.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        assert!(!finished.is_empty(), "下载结束后应收到通知");
        let done = &finished[0];
        assert!(done.error.is_none(), "不该失败：{:?}", done.error);
        assert_eq!(done.file_path, "/tmp/done.mp4", "应带出产物路径");

        // 条目状态应变成已完成
        let rows = tasks.drain(&strings);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, 2, "完成态的 kind 是 2");
        assert!(rows[0].accent_ok);
        assert_eq!(rows[0].title.as_str(), "示例视频");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn failure_is_reported_with_the_reason() {
        let dir = tmp_dir("fail");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        // 没开始下就失败：调用方需要拿到原因
        let env = env_with_fake_ytdlp(&dir, r#"echo "ERROR: Unsupported URL" >&2; exit 1"#);
        let tasks = Tasks::new(&env);
        let strings = crate::i18n::strings(crate::i18n::Lang::ZhCn);

        tasks
            .start(
                "t2".into(),
                "坏链接".into(),
                "https://example.com/bad".into(),
                "137".into(),
                out,
                1,
            )
            .expect("进程能起来");

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut finished = Vec::new();
        while std::time::Instant::now() < deadline {
            finished = tasks.take_finished();
            let _ = tasks.drain(&strings);
            if !finished.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        assert!(!finished.is_empty());
        let err = finished[0].error.as_deref().unwrap_or_default();
        assert!(
            err.contains("Unsupported URL") || err.contains("退出码"),
            "{err}"
        );

        let _ = std::fs::remove_dir_all(dir);
    }
}
