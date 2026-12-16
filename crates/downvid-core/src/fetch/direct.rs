//! 抖音 / 快手直链下载器。
//!
//! 对应 `app/internal/fetch/direct.go`（原实现是 `electron/download/direct.ts`）。
//! 分段规划与续传判据在 [`super::direct_state`]，这里只负责「发请求、写文件、
//! 报进度、收尾」。
//!
//! ## 为什么这两家要走独立路径
//!
//! 解析器拿到的是平台 CDN 的直链，**有效期很短**（实测几分钟）。交给 yt-dlp
//! 会二次请求平台接口，不仅更慢，还可能拿不到同一份地址。所以直接对着 CDN 拉。
//!
//! ## 与 yt-dlp 路径的行为对齐
//!
//! - 支持 Range 时按分块队列调度（默认 8 路，最多 16）；不支持的服务器退回单流
//! - `.part` + `.part.json` 保存逐段进度，暂停后恢复只请求尚未写入的范围
//! - 429/503 降并发（对半砍），并遵守 `Retry-After`
//! - 分段失败从**已写入位置**重试，而不是重下整段
//! - 返回 HTML / JSON / HLS 等非媒体内容时拒绝产出最终文件

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::direct_state::{
    Checkpoint, Resource, Segment, can_resume_direct, create_direct_segments, matches_direct_range,
};

/// 抖音 / 快手的防盗链：不带 UA + Referer 会直接 403 或返回占位图。
pub const DIRECT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) \
AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// 单个分段的重试次数上限（首次尝试之后还能重试 3 次）。
pub const DIRECT_RETRIES: usize = 3;

/// 多久没读到数据就判定连接已死。
pub const READ_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// 进度回调节流间隔。
pub const EMIT_THROTTLE: Duration = Duration::from_millis(200);

/// 一次进度更新。
#[derive(Debug, Clone, PartialEq)]
pub struct DirectProgress {
    pub percent: f64,
    pub total: i64,
    pub downloaded: i64,
    pub speed_bps: f64,
    pub eta_sec: i64,
    /// 为 true 表示这次是从检查点续传（总进度里有一部分不是本次下的）。
    pub resumed: bool,
}

/// 下载结果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectResult {
    pub path: String,
    /// 字节数（服务器没给 Content-Length 时为 0）。
    pub total: i64,
}

/// 进度回调类型。
pub type DirectProgressCallback = Arc<dyn Fn(DirectProgress) + Send + Sync>;

/// 跨线程共享的取消标记。暂停时调用 [`Cancel::cancel`]，下载会尽快返回
/// [`DirectError::Cancelled`] 并保留 `.part` 与检查点。
#[derive(Debug, Clone, Default)]
pub struct Cancel {
    flag: Arc<AtomicBool>,
}

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.flag.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::Acquire)
    }
}

/// 直链下载的失败原因。
#[derive(Debug)]
pub enum DirectError {
    /// 缺少 CDN 地址或输出路径。
    MissingInput,
    /// 代理配置不可用（例如 SOCKS5 不能用于内置 HTTP 客户端）。
    Proxy(String),
    /// 请求/读取网络失败。`timeout` 为 true 时是超时。
    Network { detail: String, timeout: bool },
    /// 非预期的 HTTP 状态码。
    HttpStatus { code: u16, reason: String },
    /// 429/503 限流，`retry_after` 来自服务器响应头。
    Throttled { code: u16, retry_after: Duration },
    /// 服务器接受了探测，却拒绝实际分段请求；调用方应退回单流。
    RangeUnavailable,
    /// 206 的分段范围与请求不符。**不可重试**。
    RangeMismatch,
    /// 响应不是媒体文件（HTML 拦截页、HLS 文本等）。
    NotMedia,
    /// 数据未写完/长度不符。
    Incomplete { written: i64, total: i64 },
    /// 本地文件读写失败。
    Io(io::Error),
    /// 用户取消（暂停）。
    Cancelled,
    /// 其它错误，消息已可展示。
    Other(String),
}

impl std::fmt::Display for DirectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingInput => f.write_str("缺少 CDN 地址或输出路径"),
            Self::Proxy(detail) => f.write_str(detail),
            Self::Network { detail, timeout } => {
                if *timeout {
                    write!(f, "请求超时：{detail}")
                } else {
                    write!(f, "网络请求失败：{detail}")
                }
            }
            Self::HttpStatus { code, reason } => write!(f, "HTTP {code}：{reason}"),
            Self::Throttled { code, .. } => write!(f, "服务器限流（HTTP {code}）"),
            Self::RangeUnavailable => f.write_str("服务器不接受分段请求"),
            Self::RangeMismatch => f.write_str("服务器返回的分段范围与请求不符"),
            Self::NotMedia => f.write_str("直链返回的不是视频文件，请重新复制可播放的视频文件链接"),
            Self::Incomplete { written, total } => {
                if *total > 0 {
                    write!(f, "下载数据不完整：{written} / {total} 字节")
                } else {
                    f.write_str("分段数据不完整")
                }
            }
            Self::Io(err) => write!(f, "文件读写失败：{err}"),
            Self::Cancelled => f.write_str("下载已取消"),
            Self::Other(detail) => f.write_str(detail),
        }
    }
}

impl std::error::Error for DirectError {}

impl From<io::Error> for DirectError {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

/// 一次直链下载的参数。
pub struct DirectOptions {
    /// 解析器给出的 CDN 直链。
    pub cdn_url: String,
    /// 原页面地址，用来推 Referer（快手与抖音的防盗链不同）。
    pub page_url: String,
    /// 最终产物路径（临时文件是它的 `.part`）。
    pub output_path: String,
    /// 并发连接数（来自加速设置，1 表示单流）。
    pub connections: i64,
    /// 代理地址；空串表示直连。这里不读系统代理环境变量。
    pub proxy: String,
    pub cancel: Cancel,
    pub on_progress: Option<DirectProgressCallback>,
}

struct ProbeResult {
    range_supported: bool,
    resource: Resource,
}

/// 执行一次直链下载。
///
/// `cancel` 被触发 = 用户暂停：保留 `.part` 与检查点，下次从已有位置继续。
pub fn download_direct(options: &DirectOptions) -> Result<DirectResult, DirectError> {
    if options.cdn_url.is_empty() || options.output_path.is_empty() {
        return Err(DirectError::MissingInput);
    }
    let connections = options.connections.max(1);
    let agent = build_agent(&options.proxy)?;

    let temp_path = format!("{}.part", options.output_path);
    let checkpoint_path = format!("{temp_path}.json");
    let mut progress = ProgressReporter::new(options.on_progress.clone());

    // 1) 探测：只请求 1 个字节，看服务器支不支持 Range、总大小是多少
    let mut probe = probe_direct(&agent, options);
    if options.cancel.is_cancelled() {
        return Err(DirectError::Cancelled);
    }

    if probe.range_supported {
        match download_segmented(
            &agent,
            options,
            connections,
            &probe.resource,
            &temp_path,
            &checkpoint_path,
            &progress,
        ) {
            Ok(()) => {}
            Err(DirectError::RangeUnavailable) => {
                // CDN 接受探测但拒绝分段：退回单流，进度重新计时
                probe.range_supported = false;
                progress = ProgressReporter::new(options.on_progress.clone());
            }
            Err(err) => return Err(err),
        }
    }
    if !probe.range_supported {
        download_single_stream(&agent, options, &temp_path, &checkpoint_path, &progress)?;
        // 单流时探测阶段拿不到总大小（服务器不支持 Range），
        // 它在下载过程中才知道——用实际写入的字节数覆盖掉探测值。
        if let Ok(meta) = std::fs::metadata(&temp_path) {
            probe.resource.total = meta.len() as i64;
        }
    }

    if options.cancel.is_cancelled() {
        return Err(DirectError::Cancelled);
    }
    if let Err(err) = check_media_file(Path::new(&temp_path)) {
        if matches!(err, DirectError::NotMedia) {
            let _ = std::fs::remove_file(&checkpoint_path);
            let _ = std::fs::remove_file(&temp_path);
        }
        return Err(err);
    }

    // 原子收尾：先 rename 再删检查点。反过来的话，rename 失败会留下
    // 一个「没有检查点的 .part」，那段数据就永远续不上了。
    std::fs::rename(&temp_path, &options.output_path)
        .map_err(|err| DirectError::Other(format!("重命名产物失败：{err}")))?;
    let _ = std::fs::remove_file(&checkpoint_path);

    progress.flush();
    Ok(DirectResult {
        path: options.output_path.clone(),
        total: probe.resource.total,
    })
}

fn build_agent(proxy: &str) -> Result<ureq::Agent, DirectError> {
    let mut builder = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(READ_IDLE_TIMEOUT))
        .timeout_per_read(Some(READ_IDLE_TIMEOUT));

    let proxy = proxy.trim();
    if !proxy.is_empty() {
        let lower = proxy.to_ascii_lowercase();
        if lower.starts_with("socks") {
            return Err(DirectError::Proxy(
                "socks5 代理只对 yt-dlp 生效；应用内置下载与更新检查需要 http(s) 代理".to_string(),
            ));
        }
        let parsed = ureq::Proxy::new(proxy)
            .map_err(|err| DirectError::Proxy(format!("代理地址无法解析：{err}")))?;
        builder = builder.proxy(Some(parsed));
    }
    let agent: ureq::Agent = builder.build().into();
    Ok(agent)
}

fn map_ureq_error(err: ureq::Error) -> DirectError {
    let timeout = matches!(&err, ureq::Error::Timeout(_));
    DirectError::Network {
        detail: err.to_string(),
        timeout,
    }
}

fn map_read_error(err: io::Error) -> DirectError {
    let timeout = err.kind() == io::ErrorKind::TimedOut
        || err.to_string().to_ascii_lowercase().contains("timeout");
    DirectError::Network {
        detail: err.to_string(),
        timeout,
    }
}

fn header_value(response: &ureq::http::Response<ureq::Body>, name: &str) -> String {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.trim().to_string())
        .unwrap_or_default()
}

fn with_direct_headers(
    mut request: ureq::RequestBuilder<ureq::typestate::WithoutBody>,
    page_url: &str,
) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    let referer = if page_url.contains("kuaishou") {
        "https://www.kuaishou.com/"
    } else {
        "https://www.douyin.com/"
    };
    request = request.header("User-Agent", DIRECT_USER_AGENT);
    request = request.header("Referer", referer);
    request.header("Accept-Encoding", "identity")
}

fn get_direct_request(
    agent: &ureq::Agent,
    url: &str,
    page_url: &str,
) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    with_direct_headers(agent.get(url), page_url)
}

// ===== 探测 =====

fn probe_direct(agent: &ureq::Agent, options: &DirectOptions) -> ProbeResult {
    let fallback = |options: &DirectOptions| ProbeResult {
        range_supported: false,
        resource: Resource {
            url: options.cdn_url.clone(),
            ..Resource::default()
        },
    };

    for attempt in 0..=DIRECT_RETRIES {
        if options.cancel.is_cancelled() {
            return fallback(options);
        }
        let request = get_direct_request(agent, &options.cdn_url, &options.page_url)
            .header("Range", "bytes=0-0");
        let mut response = match request.call() {
            Ok(response) => response,
            Err(_) => return fallback(options),
        };
        let status = response.status().as_u16();
        if status == 429 || status == 503 {
            let retry_after = parse_retry_after(&header_value(&response, "retry-after"));
            let _ = response.body_mut().with_config().limit(1024).read_to_vec();
            if attempt >= DIRECT_RETRIES {
                return fallback(options);
            }
            let wait = if retry_after.is_zero() {
                Duration::from_millis(200 * (attempt as u64 + 1))
            } else {
                retry_after
            };
            if !sleep_interruptible(wait, &options.cancel, None) {
                return fallback(options);
            }
            continue;
        }

        let volume = header_value(&response, "content-range");
        let total = parse_content_range_total(&volume);
        let resource = Resource {
            url: options.cdn_url.clone(),
            total,
            etag: header_value(&response, "etag"),
            last_modified: header_value(&response, "last-modified"),
        };
        let supported = status == 206 && total > 0 && matches_direct_range(&volume, 0, 1, total);
        return ProbeResult {
            range_supported: supported,
            resource,
        };
    }
    fallback(options)
}

/// 从 `bytes 0-0/12345` 里取出 12345。
fn parse_content_range_total(header: &str) -> i64 {
    if header.is_empty() {
        return 0;
    }
    let Some((_, tail)) = header.rsplit_once('/') else {
        return 0;
    };
    let tail = tail.trim();
    if tail.is_empty() || tail == "*" {
        return 0;
    }
    tail.parse::<i64>().unwrap_or(0)
}

// ===== 单流（不支持 Range）=====

fn download_single_stream(
    agent: &ureq::Agent,
    options: &DirectOptions,
    temp_path: &str,
    checkpoint_path: &str,
    progress: &ProgressReporter,
) -> Result<(), DirectError> {
    let request = get_direct_request(agent, &options.cdn_url, &options.page_url);
    let mut response = request.call().map_err(map_ureq_error)?;
    let status = response.status().as_u16();
    let content_range = header_value(&response, "content-range");
    let total_range = parse_content_range_total(&content_range);
    let full_range = status == 206
        && total_range > 0
        && matches_direct_range(&content_range, 0, total_range, total_range);
    let accepted = (status == 200 && content_range.is_empty()) || full_range;
    if !accepted {
        let reason = response
            .status()
            .canonical_reason()
            .unwrap_or("")
            .to_string();
        return Err(DirectError::HttpStatus {
            code: status,
            reason,
        });
    }
    if !media_content_type(&header_value(&response, "content-type")) {
        return Err(DirectError::NotMedia);
    }

    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(temp_path)?;
    // 完整请求确实可用后才丢弃旧分段状态，403 等失败不会清空续传记录。
    let _ = std::fs::remove_file(checkpoint_path);

    let content_length = header_value(&response, "content-length")
        .parse::<i64>()
        .ok()
        .unwrap_or(-1);
    let total = if full_range {
        total_range
    } else {
        content_length.max(0)
    };
    progress.set_total(total);

    let mut reader = response.body_mut().as_reader();
    let mut buffer = [0u8; 64 * 1024];
    let mut written: i64 = 0;
    loop {
        if options.cancel.is_cancelled() {
            return Err(DirectError::Cancelled);
        }
        let read = match reader.read(&mut buffer) {
            Ok(read) => read,
            Err(err) => return Err(map_read_error(err)),
        };
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read])?;
        written += read as i64;
        progress.advance(read as i64);
    }

    if total > 0 && written != total {
        return Err(DirectError::Incomplete { written, total });
    }
    if written == 0 {
        return Err(DirectError::NotMedia);
    }
    file.flush()?;
    Ok(())
}

// ===== 分段 =====

struct GateState {
    active: i64,
    limit: i64,
    stopped: bool,
}

/// 并发闸门：`limit` 会在遇到 429/503 时被砍半（见 [`fetch_segment`]）。
struct Gate {
    state: Mutex<GateState>,
    cv: Condvar,
}

impl Gate {
    fn new(limit: i64) -> Self {
        Self {
            state: Mutex::new(GateState {
                active: 0,
                limit: limit.max(1),
                stopped: false,
            }),
            cv: Condvar::new(),
        }
    }

    fn acquire(&self, cancel: &Cancel, stop: &AtomicBool) -> bool {
        let mut state = self.state.lock().expect("gate mutex poisoned");
        while state.active >= state.limit && !state.stopped {
            if cancel.is_cancelled() || stop.load(Ordering::Acquire) {
                return false;
            }
            let (guard, _) = self
                .cv
                .wait_timeout(state, Duration::from_millis(50))
                .expect("gate condvar poisoned");
            state = guard;
        }
        if state.stopped || cancel.is_cancelled() || stop.load(Ordering::Acquire) {
            return false;
        }
        state.active += 1;
        true
    }

    fn release(&self) {
        let mut state = self.state.lock().expect("gate mutex poisoned");
        state.active -= 1;
        self.cv.notify_all();
    }

    fn stop_all(&self) {
        let mut state = self.state.lock().expect("gate mutex poisoned");
        state.stopped = true;
        self.cv.notify_all();
    }

    fn shrink(&self) {
        let mut state = self.state.lock().expect("gate mutex poisoned");
        if state.limit > 1 {
            state.limit /= 2;
        }
        self.cv.notify_all();
    }
}

#[allow(clippy::too_many_arguments)]
fn download_segmented(
    agent: &ureq::Agent,
    options: &DirectOptions,
    connections: i64,
    resource: &Resource,
    temp_path: &str,
    checkpoint_path: &str,
    progress: &ProgressReporter,
) -> Result<(), DirectError> {
    let mut state = Checkpoint {
        resource: resource.clone(),
        segments: create_direct_segments(resource.total, connections),
    };
    let mut resume = false;

    // 尝试读回检查点。**任何不一致都要放弃续传**（而不是「尽力而为」）：
    // 把两个不同文件的片段拼起来会产出损坏视频，比丢进度更糟。
    if let Some(saved) = load_checkpoint(checkpoint_path, resource, temp_path) {
        state = saved;
        resume = true;
    }

    let mut open = OpenOptions::new();
    open.read(true).write(true).create(true);
    if !resume {
        open.truncate(true);
    }
    let file = Arc::new(open.open(temp_path)?);
    if !resume {
        // 预分配到最终大小：避免边下边扩导致的碎片化，
        // 也让「暂停后文件大小」与最终产物一致（用户看的是这个数）
        let _ = file.set_len(resource.total as u64);
    }

    progress.set_total(resource.total);
    let mut done: i64 = 0;
    for segment in &state.segments {
        done += segment.offset - segment.start;
    }
    if resume {
        progress.set_baseline(done);
    }

    let segments: Arc<Vec<Mutex<Segment>>> =
        Arc::new(state.segments.iter().cloned().map(Mutex::new).collect());
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let first_error: Mutex<Option<DirectError>> = Mutex::new(None);
    let gate = Gate::new(connections);
    let workers = connections.max(1).min(segments.len().max(1) as i64) as usize;

    let next_ref = &next;
    let stop_ref = &stop;
    let first_error_ref = &first_error;
    let gate_ref = &gate;
    let cancel_ref = &options.cancel;
    let segments_ref = &segments;
    let file_ref = &file;

    thread::scope(|scope| {
        for _ in 0..workers {
            let segments = Arc::clone(segments_ref);
            let file = Arc::clone(file_ref);
            scope.spawn(move || {
                loop {
                    if cancel_ref.is_cancelled() || stop_ref.load(Ordering::Acquire) {
                        return;
                    }
                    let index = next_ref.fetch_add(1, Ordering::SeqCst);
                    if index >= segments.len() {
                        return;
                    }
                    let (start, end) = {
                        let segment = segments[index].lock().expect("segment mutex poisoned");
                        (segment.start, segment.end)
                    };
                    let mut attempt = 0usize;

                    while current_offset(&segments[index]) < end {
                        if cancel_ref.is_cancelled() || stop_ref.load(Ordering::Acquire) {
                            return;
                        }
                        if !gate_ref.acquire(cancel_ref, stop_ref) {
                            return;
                        }
                        let result = fetch_segment(
                            agent, options, resource, index, start, end, &segments, &file,
                            progress, cancel_ref, stop_ref, gate_ref,
                        );
                        gate_ref.release();

                        match result {
                            Ok(()) => break,
                            Err(DirectError::Cancelled) => return,
                            Err(err) => {
                                if cancel_ref.is_cancelled() || stop_ref.load(Ordering::Acquire) {
                                    return;
                                }
                                let retry_after = match &err {
                                    DirectError::Throttled { retry_after, .. } => *retry_after,
                                    _ => Duration::ZERO,
                                };
                                let retryable = !matches!(
                                    err,
                                    DirectError::RangeMismatch
                                        | DirectError::RangeUnavailable
                                        | DirectError::NotMedia
                                );
                                if !retryable || attempt >= DIRECT_RETRIES {
                                    record_failure(first_error_ref, stop_ref, gate_ref, err);
                                    return;
                                }
                                let mut wait = Duration::from_secs(attempt as u64 + 1);
                                if retry_after > wait {
                                    wait = retry_after;
                                }
                                if wait > Duration::from_secs(30) {
                                    wait = Duration::from_secs(30);
                                }
                                if !sleep_interruptible(wait, cancel_ref, Some(stop_ref)) {
                                    return;
                                }
                            }
                        }
                        attempt += 1;
                    }
                }
            });
        }
    });

    // 无论成功还是失败都要把检查点写下去：暂停时它就是「下次从哪继续」的唯一依据。
    // 用 `.tmp` + rename，避免进程被杀时留下半个 JSON（那会让整段进度作废）。
    state.segments = segments
        .iter()
        .map(|segment| segment.lock().expect("segment mutex poisoned").clone())
        .collect();
    save_checkpoint(checkpoint_path, &state);

    // 同步到磁盘再返回：调用方（暂停）必须等数据真的落盘，
    // 否则恢复时会读到还没写完的区域。
    file.sync_all()?;
    if let Some(err) = first_error.into_inner().expect("error mutex poisoned") {
        return Err(err);
    }
    if cancel_ref.is_cancelled() {
        return Err(DirectError::Cancelled);
    }
    Ok(())
}

fn current_offset(segment: &Mutex<Segment>) -> i64 {
    segment.lock().expect("segment mutex poisoned").offset
}

fn record_failure(
    first_error: &Mutex<Option<DirectError>>,
    stop: &AtomicBool,
    gate: &Gate,
    err: DirectError,
) {
    let mut slot = first_error.lock().expect("error mutex poisoned");
    if slot.is_none() {
        *slot = Some(err);
    }
    drop(slot);
    stop.store(true, Ordering::Release);
    gate.stop_all();
}

/// 拉取一个分段的剩余部分。
#[allow(clippy::too_many_arguments)]
fn fetch_segment(
    agent: &ureq::Agent,
    options: &DirectOptions,
    resource: &Resource,
    index: usize,
    _start: i64,
    end: i64,
    segments: &[Mutex<Segment>],
    file: &File,
    progress: &ProgressReporter,
    cancel: &Cancel,
    stop: &AtomicBool,
    gate: &Gate,
) -> Result<(), DirectError> {
    let mut offset = current_offset(&segments[index]);
    if offset >= end {
        return Ok(());
    }

    let request = get_direct_request(agent, &options.cdn_url, &options.page_url)
        .header("Range", format!("bytes={offset}-{}", end - 1));
    let request = match range_validator(resource) {
        Some(validator) => request.header("If-Range", validator),
        None => request,
    };
    let mut response = request.call().map_err(map_ureq_error)?;
    let status = response.status().as_u16();

    if status == 429 || status == 503 {
        gate.shrink(); // 服务器在限流：降低并发，别把它惹更急
        let retry_after = parse_retry_after(&header_value(&response, "retry-after"));
        let _ = response.body_mut().with_config().limit(1024).read_to_vec();
        return Err(DirectError::Throttled {
            code: status,
            retry_after,
        });
    }

    let content_range = header_value(&response, "content-range");
    let content_type = header_value(&response, "content-type");
    match status {
        200 | 400 | 403 | 405 | 416 => return Err(DirectError::RangeUnavailable),
        206 => {}
        _ => {
            return Err(DirectError::Other(format!(
                "下载范围不可用（HTTP {status}）"
            )));
        }
    }
    if !matches_direct_range(&content_range, offset, end, resource.total) {
        return Err(DirectError::RangeMismatch);
    }
    if !media_content_type(&content_type) {
        return Err(DirectError::NotMedia);
    }

    let mut reader = response.body_mut().as_reader();
    let mut buffer = vec![0u8; 64 * 1024];
    while offset < end {
        if cancel.is_cancelled() || stop.load(Ordering::Acquire) {
            return Err(DirectError::Cancelled);
        }
        let remaining = end - offset;
        let want = buffer.len().min(remaining as usize);
        let read = match reader.read(&mut buffer[..want]) {
            Ok(read) => read,
            Err(err) => return Err(map_read_error(err)),
        };
        if read == 0 {
            break;
        }
        // 写到分段的绝对位置，多路并发各写各的区间，不需要全局锁
        write_at(file, &buffer[..read], offset)?;
        offset += read as i64;
        {
            let mut segment = segments[index].lock().expect("segment mutex poisoned");
            segment.offset = offset;
        }
        progress.advance(read as i64);
    }
    if offset != end {
        return Err(DirectError::Incomplete {
            written: offset - _start,
            total: end - _start,
        });
    }
    Ok(())
}

// ===== 辅助 =====

fn media_content_type(header: &str) -> bool {
    let typ = header
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    // 有的 CDN 只给 application/octet-stream 或 text/plain，不能要求 video/*。
    typ != "text/html"
        && typ != "application/xhtml+xml"
        && typ != "text/xml"
        && typ != "application/xml"
        && !typ.ends_with("+xml")
        && typ != "application/json"
        && !typ.ends_with("+json")
        && !typ.starts_with("image/")
        && typ != "application/vnd.apple.mpegurl"
        && typ != "application/x-mpegurl"
}

fn check_media_file(path: &Path) -> Result<(), DirectError> {
    let mut file = File::open(path)?;
    let mut prefix = [0u8; 512];
    let mut total = 0usize;
    while total < prefix.len() {
        let read = match file.read(&mut prefix[total..]) {
            Ok(0) => break,
            Ok(read) => read,
            Err(err) => return Err(DirectError::Io(err)),
        };
        total += read;
    }
    // 即使 CDN 把验证页面标成二进制，也不能把它重命名成成功的视频。
    if total == 0 || !media_content_type(detect_content_type(&prefix[..total])) {
        return Err(DirectError::NotMedia);
    }
    let text = String::from_utf8_lossy(&prefix[..total]);
    if text.trim_start().starts_with("#EXTM3U") {
        return Err(DirectError::NotMedia);
    }
    Ok(())
}

/// 等价于 Go `http.DetectContentType` 在本项目关心的分支上的行为。
fn detect_content_type(prefix: &[u8]) -> &'static str {
    let trimmed = {
        let mut start = 0;
        while start < prefix.len() && prefix[start].is_ascii_whitespace() {
            start += 1;
        }
        &prefix[start..]
    };
    let head = String::from_utf8_lossy(trimmed);
    let lower = head.to_ascii_lowercase();
    const HTML_TAGS: [&str; 8] = [
        "<!doctype html",
        "<html",
        "<head",
        "<script",
        "<iframe",
        "<h1",
        "<div",
        "<a",
    ];
    if HTML_TAGS.iter().any(|tag| lower.starts_with(tag))
        || lower.starts_with("<!--")
        || lower.starts_with("<body")
        || lower.starts_with("<br")
        || lower.starts_with("<p")
        || lower.starts_with("<font")
        || lower.starts_with("<table")
        || lower.starts_with("<style")
        || lower.starts_with("<title")
        || lower.starts_with("<b")
    {
        return "text/html; charset=utf-8";
    }
    if lower.starts_with("<?xml") {
        return "text/xml; charset=utf-8";
    }
    if lower.starts_with('{') || lower.starts_with('[') {
        return "application/json";
    }
    if trimmed.starts_with(b"%PDF-") {
        return "application/pdf";
    }
    if prefix.starts_with(&[0xff, 0xd8, 0xff]) {
        return "image/jpeg";
    }
    if prefix.starts_with(b"\x89PNG\r\n\x1a\n") {
        return "image/png";
    }
    if prefix.starts_with(b"GIF87a") || prefix.starts_with(b"GIF89a") {
        return "image/gif";
    }
    if prefix.len() >= 12 && &prefix[..4] == b"RIFF" && &prefix[8..12] == b"WEBP" {
        return "image/webp";
    }
    if prefix.starts_with(b"BM") {
        return "image/bmp";
    }
    "application/octet-stream"
}

fn range_validator(resource: &Resource) -> Option<&str> {
    // 弱 ETag（`W/"..."`）不能用于 If-Range：RFC 7233 明确要求强校验，
    // 用弱校验值会让服务器忽略 Range 头、直接返回整个文件。
    if !resource.etag.is_empty() && !resource.etag.starts_with("W/") {
        Some(resource.etag.as_str())
    } else if !resource.last_modified.is_empty() {
        Some(resource.last_modified.as_str())
    } else {
        None
    }
}

/// 解析 `Retry-After`（秒数或 HTTP 日期）。
fn parse_retry_after(raw: &str) -> Duration {
    let raw = raw.trim();
    if raw.is_empty() {
        return Duration::ZERO;
    }
    if let Ok(seconds) = raw.parse::<i64>() {
        return if seconds >= 0 {
            Duration::from_secs(seconds as u64)
        } else {
            Duration::ZERO
        };
    }
    let Some(target) = parse_http_date(raw) else {
        return Duration::ZERO;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    if target > now {
        Duration::from_secs((target - now) as u64)
    } else {
        Duration::ZERO
    }
}

/// 解析 IMF-fixdate（`Wed, 21 Oct 2015 07:28:00 GMT`）为 Unix 秒。
fn parse_http_date(raw: &str) -> Option<i64> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() != 6 || parts[5] != "GMT" {
        return None;
    }
    let day: i64 = parts[1].parse().ok()?;
    let month = match parts[2] {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts[3].parse().ok()?;
    let clock: Vec<&str> = parts[4].split(':').collect();
    if clock.len() != 3 {
        return None;
    }
    let hour: i64 = clock[0].parse().ok()?;
    let minute: i64 = clock[1].parse().ok()?;
    let second: i64 = clock[2].parse().ok()?;

    // days_from_civil（Howard Hinnant 算法），结果相对 1970-01-01
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}

fn load_checkpoint(path: &str, resource: &Resource, temp_path: &str) -> Option<Checkpoint> {
    let raw = std::fs::read(path).ok()?;
    let saved: Checkpoint = serde_json::from_slice(&raw).ok()?;
    let meta = std::fs::metadata(temp_path).ok()?;
    can_resume_direct(&saved, resource, meta.len() as i64)
}

/// 原子地写检查点。
fn save_checkpoint(path: &str, state: &Checkpoint) {
    let Ok(raw) = serde_json::to_vec(state) else {
        return;
    };
    let tmp = format!("{path}.tmp");
    if std::fs::write(&tmp, raw).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

/// 写到文件的指定偏移。Unix 用 `pwrite`，Windows 用 `seek_write`。
fn write_at(file: &File, buffer: &[u8], offset: i64) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileExt;
        file.write_all_at(buffer, offset as u64)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt;
        let mut written = 0usize;
        while written < buffer.len() {
            let n = file.seek_write(&buffer[written..], offset as u64 + written as u64)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "写入分段时没有进展",
                ));
            }
            written += n;
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        use std::io::Seek;
        let mut cloned = file.try_clone()?;
        cloned.seek(io::SeekFrom::Start(offset as u64))?;
        cloned.write_all(buffer)
    }
}

/// 可中断等待：暂停或其它 worker 失败时尽快返回 false。
fn sleep_interruptible(duration: Duration, cancel: &Cancel, stop: Option<&AtomicBool>) -> bool {
    let deadline = Instant::now() + duration;
    loop {
        if cancel.is_cancelled() {
            return false;
        }
        if let Some(stop) = stop {
            if stop.load(Ordering::Acquire) {
                return false;
            }
        }
        let now = Instant::now();
        if now >= deadline {
            return true;
        }
        let remaining = deadline - now;
        thread::sleep(remaining.min(Duration::from_millis(50)));
    }
}

// ===== 进度节流 =====

struct ProgressReporter {
    cb: Option<DirectProgressCallback>,
    start: Instant,
    inner: Mutex<ProgressInner>,
}

struct ProgressInner {
    total: i64,
    baseline: i64,
    done: i64,
    last_emit: Option<Instant>,
}

impl ProgressReporter {
    fn new(cb: Option<DirectProgressCallback>) -> Self {
        Self {
            cb,
            start: Instant::now(),
            inner: Mutex::new(ProgressInner {
                total: 0,
                baseline: 0,
                done: 0,
                last_emit: None,
            }),
        }
    }

    fn set_total(&self, total: i64) {
        self.inner.lock().expect("progress mutex poisoned").total = total;
    }

    /// 记录「续传时已经有的字节数」。
    ///
    /// 它只影响进度分母的呈现，**不计入速度**：那些字节不是本次下的，
    /// 算进速度会得到一个荒谬的瞬时值（一开始就几十 MB/s）。
    fn set_baseline(&self, done: i64) {
        let mut inner = self.inner.lock().expect("progress mutex poisoned");
        inner.baseline = done;
        inner.done = done;
    }

    fn advance(&self, n: i64) {
        let should_emit = {
            let mut inner = self.inner.lock().expect("progress mutex poisoned");
            inner.done += n;
            inner
                .last_emit
                .is_none_or(|last| last.elapsed() >= EMIT_THROTTLE)
        };
        if should_emit {
            self.emit();
        }
    }

    fn flush(&self) {
        {
            let mut inner = self.inner.lock().expect("progress mutex poisoned");
            inner.done = inner.total;
        }
        self.emit();
    }

    fn emit(&self) {
        let Some(cb) = &self.cb else {
            return;
        };
        let (done, total, baseline) = {
            let mut inner = self.inner.lock().expect("progress mutex poisoned");
            inner.last_emit = Some(Instant::now());
            (inner.done, inner.total, inner.baseline)
        };
        let elapsed = self.start.elapsed().as_secs_f64();
        // 速度只算本次下载的部分
        let fresh = done - baseline;
        let speed_bps = if elapsed > 0.0 && fresh > 0 {
            fresh as f64 / elapsed
        } else {
            0.0
        };
        let percent = if total > 0 {
            done as f64 / total as f64 * 100.0
        } else {
            0.0
        };
        let eta_sec = if speed_bps > 0.0 && total > done {
            ((total - done) as f64 / speed_bps) as i64
        } else {
            0
        };
        cb(DirectProgress {
            percent,
            total,
            downloaded: done,
            speed_bps,
            eta_sec,
            resumed: baseline > 0,
        });
    }
}

#[cfg(test)]
mod tests;
