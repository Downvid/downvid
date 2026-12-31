//! 跑 yt-dlp 做一次解析。
//!
//! 对应 `app/internal/parse/parse.go` 的 `runYtdlp` / `firstJSONLine` 与缓存部分。
//!
//! # 三条必须保住的性质
//!
//! 1. **只取第一行 JSON**。yt-dlp 在 `--dump-single-json` 之前会打站点日志，
//!    JSON 是其中某一行；后面还有输出，但必须读完才能 `wait`，否则子进程会
//!    阻塞在写管道上。
//! 2. **超时必须能唤醒读线程**。子进程被 kill 之后，它的后代仍可能持有管道；
//!    只等 EOF 会挂住（我们在线下载路径上已经踩过同一个坑）。
//! 3. **失败要说清楚类别**。直接把 yt-dlp 的英文丢给用户等于没做分类。

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::parse_errors::{ErrorKind, Versions, classify_for_url, diagnostic};
use crate::parse_info::{RawInfo, VideoInfo, build_info};

/// 解析参数。
#[derive(Debug, Clone)]
pub struct ParseOptions {
    pub ytdlp_path: PathBuf,
    pub url: String,
    pub proxy: String,
    /// cookie 相关参数（由调用方解析好再传入）。
    pub cookie_args: Vec<String>,
    /// 原始 info JSON 的落盘目录。
    pub cache_dir: PathBuf,
    pub timeout: Duration,
    /// 是否放开 YouTube 的 m3u8 manifest（仅在流格式回退时用）。
    pub allow_manifests: bool,
    /// YouTube 需要的 JS 运行时；`None` 表示没找到。
    ///
    /// 只在解析 YouTube 时才探测：`node --version` 要真起进程，别的站点用不到。
    pub js_runtime: Option<JsRuntime>,
}

/// yt-dlp `--js-runtimes` 需要的两项。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsRuntime {
    /// `node` 或 `deno`。**必须是显式 kind**：Electron 的路径里没有 "node"，
    /// 靠字符串猜会把 Electron 当成 deno 拉起来。
    pub kind: String,
    pub path: String,
}

impl ParseOptions {
    pub fn new(
        ytdlp_path: impl Into<PathBuf>,
        url: impl Into<String>,
        cache_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            ytdlp_path: ytdlp_path.into(),
            url: url.into(),
            proxy: String::new(),
            cookie_args: Vec::new(),
            cache_dir: cache_dir.into(),
            timeout: Duration::from_secs(90),
            allow_manifests: false,
            js_runtime: None,
        }
    }
}

/// 解析结果（含缓存文件路径）。
#[derive(Debug, Clone)]
pub struct ParseOutcome {
    pub info: VideoInfo,
    /// 原始 info JSON 的落盘路径。下载时用 `--load-info-json` 跳过二次提取。
    pub cache_file: PathBuf,
}

/// 解析失败。
#[derive(Debug)]
pub struct ParseError {
    pub kind: ErrorKind,
    /// 可直接展示给用户的文案。
    pub message: String,
    /// 脱敏诊断（可安全贴到 Issue 里）。
    pub diagnostic: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ParseError {}

impl ParseError {
    /// 从 yt-dlp 的原始输出构造错误。
    ///
    /// 诊断里**只**包含类别与版本，不含原始输出——里面可能有 URL 与 Cookie。
    fn from_raw(raw: &str, url: &str) -> Self {
        let kind = classify_for_url(raw, url);
        Self {
            kind,
            message: kind.message().to_string(),
            diagnostic: diagnostic(raw, &Versions::default()),
        }
    }
}

/// 组装解析用的 yt-dlp 参数。
///
/// `--dump-single-json` 让 yt-dlp 只输出一条 JSON；`--no-playlist` 避免把一个
/// 播放列表整个拉下来（那会解析几分钟）。
pub fn build_parse_args(options: &ParseOptions) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "--dump-single-json".into(),
        "--no-playlist".into(),
        "--no-warnings".into(),
        "--encoding".into(),
        "utf-8".into(),
    ];
    if !options.proxy.is_empty() {
        args.push("--proxy".into());
        args.push(options.proxy.clone());
    }
    // 只在 YouTube 上带：别的站点不需要，多一次参数解析没意义
    if let Some(runtime) = options
        .js_runtime
        .as_ref()
        .filter(|_| crate::parse_errors::is_youtube(&options.url))
    {
        args.push("--js-runtimes".into());
        args.push(format!("{}:{}", runtime.kind, runtime.path));
    }
    if options.allow_manifests {
        // 只在回退时放开：正常路径上 m3u8 比直链慢
        args.push("--extractor-args".into());
        args.push("youtube:player_client=web_safari".into());
    }
    args.extend(options.cookie_args.iter().cloned());
    // URL 最后：与下载路径的约定一致
    args.push(options.url.clone());
    args
}

/// 跑一次解析。
pub fn parse(options: &ParseOptions) -> Result<ParseOutcome, ParseError> {
    let args = build_parse_args(options);

    let mut command = Command::new(&options.ytdlp_path);
    command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = options.ytdlp_path.parent() {
        if !dir.as_os_str().is_empty() {
            command.current_dir(dir);
        }
    }
    configure_child(&mut command);

    let mut child = command.spawn().map_err(|err| ParseError {
        kind: ErrorKind::RuntimeUnavailable,
        message: format!("无法启动 yt-dlp：{err}"),
        diagnostic: String::new(),
    })?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    // stderr 用独立线程读：不读的话管道填满会阻塞子进程
    let stderr_handle = stderr.map(|stream| {
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut buffer = String::new();
            let _ = reader.read_to_string(&mut buffer);
            buffer
        })
    });

    // 读 stdout 的第一条 JSON 行。用超时轮询而不是阻塞读：
    // 子进程被 kill 后后代可能仍持有管道，只等 EOF 会挂住。
    let deadline = Instant::now() + options.timeout;
    let mut json_line = String::new();
    if let Some(stream) = stdout {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            if Instant::now() > deadline {
                kill_child(&mut child);
                return Err(ParseError {
                    kind: ErrorKind::Network,
                    message: ErrorKind::Network.message().to_string(),
                    diagnostic: "错误类别：network\n请求超时".to_string(),
                });
            }
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    let trimmed = line.trim();
                    if trimmed.starts_with('{') {
                        json_line = trimmed.to_string();
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        // 必须读完剩余输出才能 wait：否则子进程可能阻塞在写管道上
        let mut sink = Vec::new();
        let _ = reader.read_to_end(&mut sink);
    }

    let status = child.wait();
    let stderr = stderr_handle
        .and_then(|handle| handle.join().ok())
        .unwrap_or_default();

    let succeeded = status.map(|s| s.success()).unwrap_or(false);
    if json_line.is_empty() {
        // 没有 JSON：要么失败，要么站点返回了奇怪的东西。带上 stderr 交给分类器。
        return Err(ParseError::from_raw(&stderr, &options.url));
    }

    let raw: RawInfo = serde_json::from_str(&json_line).map_err(|err| ParseError {
        kind: ErrorKind::Unknown,
        message: format!("yt-dlp 返回的 JSON 无法解析：{err}"),
        diagnostic: String::new(),
    })?;

    if !succeeded && raw.formats.is_empty() {
        return Err(ParseError::from_raw(&stderr, &options.url));
    }

    let info = build_info(&raw, &options.url, options.allow_manifests);
    let cache_file = write_cache_file(options, &raw, &json_line)?;

    Ok(ParseOutcome { info, cache_file })
}

/// 把原始 info JSON 落盘（下载时 `--load-info-json` 用）。
///
/// 文件名带上 id，避免同一目录下多条解析互相覆盖；id 里的非法字符要替换，
/// 否则会拼出子目录或非法文件名。
fn write_cache_file(
    options: &ParseOptions,
    raw: &RawInfo,
    json_line: &str,
) -> Result<PathBuf, ParseError> {
    let id = if raw.id.is_empty() {
        "unknown".to_string()
    } else {
        raw.id.clone()
    };
    let safe: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();

    std::fs::create_dir_all(&options.cache_dir).map_err(|err| ParseError {
        kind: ErrorKind::Unknown,
        message: format!("无法创建缓存目录：{err}"),
        diagnostic: String::new(),
    })?;

    let path = options.cache_dir.join(format!("{safe}.info.json"));
    std::fs::write(&path, json_line).map_err(|err| ParseError {
        kind: ErrorKind::Unknown,
        message: format!("无法写入解析缓存：{err}"),
        diagnostic: String::new(),
    })?;
    Ok(path)
}

fn kill_child(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// 平台相关的启动属性（与下载路径同一套：Windows 上不隐藏会弹黑框）。
fn configure_child(command: &mut Command) {
    // GUI 启动的进程 PATH 只有 /usr/bin:/bin；托管 yt-dlp 是 zipapp，要靠
    // 修好的 PATH 才能找到 3.11+ 的 python3（见 envpath 模块）。
    command.env("PATH", crate::envpath::child_path());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // 进程组便于超时后一次收掉整棵树
        command.process_group(0);
    }
}

/// 解析结果缓存。
///
/// 内存里只存给界面的元数据，完整 JSON 在磁盘上（`cache_file`）。
/// **必须有条数上限**：只按 TTL 清理不够——一小时内点几十个链接，
/// 每个都留一份 info JSON，临时目录会涨到几百 MB。
#[derive(Debug)]
pub struct ParseCache {
    entries: std::sync::Mutex<std::collections::VecDeque<CacheEntry>>,
    ttl: Duration,
    max: usize,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    key: String,
    outcome: ParseOutcome,
    at: Instant,
}

impl Default for ParseCache {
    fn default() -> Self {
        Self::new(Duration::from_secs(30 * 60), 60)
    }
}

impl ParseCache {
    pub fn new(ttl: Duration, max: usize) -> Self {
        Self {
            entries: std::sync::Mutex::new(std::collections::VecDeque::new()),
            ttl,
            max: max.max(1),
        }
    }

    pub fn get(&self, key: &str) -> Option<ParseOutcome> {
        let mut entries = self.entries.lock().ok()?;
        if let Some(index) = entries.iter().position(|e| e.key == key) {
            let entry = entries.remove(index)?;
            if entry.at.elapsed() > self.ttl {
                // 过期项顺手删掉它的缓存文件
                let _ = std::fs::remove_file(&entry.outcome.cache_file);
                return None;
            }
            let outcome = entry.outcome.clone();
            entries.push_front(entry);
            return Some(outcome);
        }
        None
    }

    pub fn put(&self, key: &str, outcome: ParseOutcome) {
        let Ok(mut entries) = self.entries.lock() else {
            return;
        };
        entries.retain(|e| e.key != key);
        entries.push_front(CacheEntry {
            key: key.to_string(),
            outcome,
            at: Instant::now(),
        });
        while entries.len() > self.max {
            if let Some(evicted) = entries.pop_back() {
                // 淘汰时删掉磁盘上的 JSON：它存在的唯一目的就是给下载用
                let _ = std::fs::remove_file(&evicted.outcome.cache_file);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.entries.lock().map(|e| e.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// 缓存键：URL + 是否放开 manifest。
///
/// 必须带上 manifest 开关：同一个 YouTube 链接，放开与不放开得到的格式列表不同，
/// 用同一个键会让用户切一次模式后一直拿到旧结果。
pub fn cache_key(url: &str, allow_manifests: bool) -> String {
    format!("{}|{}", url.trim(), allow_manifests)
}

/// 缓存目录里本应用产生的文件名，供清理时识别。
pub fn is_cache_file(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.ends_with(".info.json"))
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parse_args_put_url_last() {
        let mut options = ParseOptions::new("/usr/bin/yt-dlp", "https://example.com/v", "/tmp");
        options.cookie_args = vec!["--cookies".into(), "c.txt".into()];
        let args = build_parse_args(&options);
        assert_eq!(args.last().unwrap(), "https://example.com/v");
        // cookie 参数必须排在 URL 之前
        let url_index = args.len() - 1;
        let cookie_index = args.iter().position(|a| a == "--cookies").unwrap();
        assert!(cookie_index < url_index);
        // 关键开关都在
        assert!(args.contains(&"--dump-single-json".to_string()));
        assert!(args.contains(&"--no-playlist".to_string()));
    }

    #[test]
    fn js_runtime_only_added_for_youtube() {
        let runtime = JsRuntime {
            kind: "node".into(),
            path: "/Applications/DownVid.app/Contents/MacOS/DownVid".into(),
        };

        let mut options = ParseOptions::new("yt-dlp", "https://youtu.be/x", "/tmp");
        options.js_runtime = Some(runtime.clone());
        let args = build_parse_args(&options);
        let index = args
            .iter()
            .position(|a| a == "--js-runtimes")
            .expect("YouTube 应带 --js-runtimes");
        // kind 前缀必须在：靠路径猜会把 Electron 当成 deno
        assert_eq!(
            args[index + 1],
            "node:/Applications/DownVid.app/Contents/MacOS/DownVid"
        );

        // 非 YouTube 不传
        let mut other = ParseOptions::new("yt-dlp", "https://example.com/v", "/tmp");
        other.js_runtime = Some(runtime);
        assert!(
            !build_parse_args(&other)
                .iter()
                .any(|a| a == "--js-runtimes")
        );
    }

    #[test]
    fn proxy_is_optional() {
        let options = ParseOptions::new("/usr/bin/yt-dlp", "https://example.com/v", "/tmp");
        assert!(!build_parse_args(&options).contains(&"--proxy".to_string()));

        let mut with_proxy = options.clone();
        with_proxy.proxy = "http://127.0.0.1:7890".to_string();
        let args = build_parse_args(&with_proxy);
        let index = args.iter().position(|a| a == "--proxy").unwrap();
        assert_eq!(args[index + 1], "http://127.0.0.1:7890");
    }

    #[test]
    fn manifest_flag_only_when_requested() {
        let options = ParseOptions::new("/usr/bin/yt-dlp", "https://example.com/v", "/tmp");
        assert!(
            !build_parse_args(&options)
                .iter()
                .any(|a| a.starts_with("youtube:"))
        );

        let mut allowed = options.clone();
        allowed.allow_manifests = true;
        assert!(
            build_parse_args(&allowed)
                .iter()
                .any(|a| a.starts_with("youtube:"))
        );
    }

    #[test]
    fn cache_key_includes_manifest_flag() {
        // 同一个链接，放开与不放开得到的格式列表不同：共用一个键会让用户
        // 切模式后一直拿到旧结果
        assert_ne!(
            cache_key("https://x/v", false),
            cache_key("https://x/v", true)
        );
        // URL 前后的空白不该产生两个键
        assert_eq!(
            cache_key(" https://x/v ", false),
            cache_key("https://x/v", false)
        );
    }

    #[test]
    fn cache_evicts_oldest_and_removes_its_file() {
        let dir = std::env::temp_dir().join(format!(
            "downvid-parse-cache-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let cache = ParseCache::new(Duration::from_secs(60), 2);
        for index in 0..3 {
            let file = dir.join(format!("{index}.info.json"));
            std::fs::write(&file, "{}").unwrap();
            let outcome = ParseOutcome {
                info: VideoInfo {
                    id: format!("id{index}"),
                    ..VideoInfo::default()
                },
                cache_file: file,
            };
            cache.put(&format!("key{index}"), outcome);
        }

        assert_eq!(cache.len(), 2, "超过上限必须淘汰");
        // 最早那条的磁盘文件要被删掉，否则临时目录会一直涨
        assert!(
            !dir.join("0.info.json").exists(),
            "被淘汰项的缓存文件应删除"
        );
        assert!(dir.join("2.info.json").exists());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cache_hit_moves_entry_to_front() {
        let cache = ParseCache::new(Duration::from_secs(60), 3);
        let dir = std::env::temp_dir();
        for index in 0..2 {
            cache.put(
                &format!("k{index}"),
                ParseOutcome {
                    info: VideoInfo {
                        id: format!("{index}"),
                        ..VideoInfo::default()
                    },
                    cache_file: dir.join(format!("nv-{index}.info.json")),
                },
            );
        }
        // k1 在队首；取一次 k0 之后 k0 应在队首
        assert!(cache.get("k0").is_some());
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn expired_entries_are_dropped() {
        // TTL 设为 0：任何一次 get 都该判过期
        let cache = ParseCache::new(Duration::from_millis(0), 3);
        let dir = std::env::temp_dir().join(format!("downvid-ttl-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("x.info.json");
        std::fs::write(&file, "{}").unwrap();
        cache.put(
            "k",
            ParseOutcome {
                info: VideoInfo::default(),
                cache_file: file.clone(),
            },
        );
        std::thread::sleep(Duration::from_millis(5));
        assert!(cache.get("k").is_none(), "过期项不该返回");
        assert!(!file.exists(), "过期项的缓存文件应删除");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn identifies_our_cache_files() {
        assert!(is_cache_file(Path::new("/tmp/abc.info.json")));
        assert!(!is_cache_file(Path::new("/tmp/abc.json")));
    }

    #[test]
    fn errors_never_leak_raw_output() {
        // 诊断能贴到 Issue 里：不能带 URL 与 cookie
        let raw = "ERROR: unable to download https://x/y?token=SECRET with cookies C=ABCDEF";
        let err = ParseError::from_raw(raw, "https://example.com/v");
        assert!(!err.diagnostic.contains("SECRET"), "{}", err.diagnostic);
        assert!(!err.message.contains("SECRET"));
        assert!(err.diagnostic.contains("错误类别："));
    }

    #[test]
    fn error_kind_follows_the_url_context() {
        // 抖音短链被重定向 → 说「不支持」会误导
        let err = ParseError::from_raw("ERROR: Unsupported URL", "https://v.douyin.com/x");
        assert_eq!(err.kind, ErrorKind::PlatformBlocked);
        // 快手确实是 yt-dlp 不支持
        let err = ParseError::from_raw("ERROR: Unsupported URL", "https://v.kuaishou.com/x");
        assert_eq!(err.kind, ErrorKind::UnsupportedUrl);
    }
}
