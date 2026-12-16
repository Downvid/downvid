use super::*;
use crate::fetch::UNIT;

use std::collections::HashMap;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::AtomicI32;
use std::sync::mpsc;

struct HttpRequest {
    #[allow(dead_code)]
    method: String,
    #[allow(dead_code)]
    path: String,
    headers: HashMap<String, String>,
}

impl HttpRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

struct HttpResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResponse {
    fn new(status: u16, body: Vec<u8>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body,
        }
    }

    fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_string(), value.into()));
        self
    }
}

type Handler = dyn Fn(&HttpRequest) -> HttpResponse + Send + Sync + 'static;

struct ServerHandle {
    addr: String,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl ServerHandle {
    fn start(handler: impl Fn(&HttpRequest) -> HttpResponse + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        listener.set_nonblocking(true).expect("nonblocking");
        let addr = format!("http://{}", listener.local_addr().expect("addr"));
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let handler: Arc<Handler> = Arc::new(handler);
        let join = thread::spawn(move || {
            while !stop_thread.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let handler = Arc::clone(&handler);
                        thread::spawn(move || {
                            let _ = handle_connection(stream, handler.as_ref());
                        });
                    }
                    Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            addr,
            stop,
            join: Some(join),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.addr)
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn handle_connection(mut stream: TcpStream, handler: &Handler) -> io::Result<()> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut raw = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let read = stream.read(&mut buf)?;
        if read == 0 {
            return Ok(());
        }
        raw.extend_from_slice(&buf[..read]);
        if raw.windows(4).any(|chunk| chunk == b"\r\n\r\n") {
            break;
        }
        if raw.len() > 64 * 1024 {
            return Ok(());
        }
    }
    let text = String::from_utf8_lossy(&raw);
    let mut lines = text.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let path = parts.next().unwrap_or("").to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((key, value)) = line.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let request = HttpRequest {
        method,
        path,
        headers,
    };
    let response = handler(&request);

    let reason = match response.status {
        200 => "OK",
        206 => "Partial Content",
        400 => "Bad Request",
        403 => "Forbidden",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        429 => "Too Many Requests",
        503 => "Service Unavailable",
        _ => "OK",
    };
    let mut head = format!("HTTP/1.1 {} {}\r\n", response.status, reason);
    for (name, value) in &response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        response.body.len()
    ));
    let _ = stream.write_all(head.as_bytes());
    if !response.body.is_empty() {
        let _ = stream.write_all(&response.body);
    }
    let _ = stream.flush();
    Ok(())
}

struct RangeState {
    data: Vec<u8>,
    etag: String,
    throttle: AtomicI32,
    range_starts: Mutex<Vec<i64>>,
    requested_beyond_half: AtomicBool,
}

impl RangeState {
    fn new(data: Vec<u8>) -> Arc<Self> {
        Arc::new(Self {
            data,
            etag: "\"v1\"".to_string(),
            throttle: AtomicI32::new(0),
            range_starts: Mutex::new(Vec::new()),
            requested_beyond_half: AtomicBool::new(false),
        })
    }

    fn handle(&self, request: &HttpRequest) -> HttpResponse {
        let range_header = request.header("range").unwrap_or("");
        if !range_header.is_empty() && !self.data.is_empty() {
            if let Some((start, end)) = parse_range(range_header) {
                if !(start == 0 && end == 0) {
                    self.range_starts.lock().unwrap().push(start);
                }
                if start >= self.data.len() as i64 / 2 {
                    self.requested_beyond_half.store(true, Ordering::Release);
                }
            }
        }

        let remaining = self.throttle.load(Ordering::SeqCst);
        if remaining > 0 {
            self.throttle.fetch_sub(1, Ordering::SeqCst);
            return HttpResponse::new(503, Vec::new()).header("Retry-After", "0");
        }

        if let Some(if_range) = request.header("if-range") {
            if !if_range.is_empty() && if_range != self.etag {
                return HttpResponse::new(200, self.data.clone()).header("Etag", self.etag.clone());
            }
        }

        if range_header.is_empty() {
            return HttpResponse::new(200, self.data.clone()).header("Etag", self.etag.clone());
        }
        let Some((start, mut end)) = parse_range(range_header) else {
            return HttpResponse::new(400, Vec::new());
        };
        let total = self.data.len() as i64;
        if start < 0 || start >= total {
            return HttpResponse::new(416, Vec::new());
        }
        if end >= total {
            end = total - 1;
        }
        if end < start {
            return HttpResponse::new(400, Vec::new());
        }
        let body = self.data[start as usize..=end as usize].to_vec();
        HttpResponse::new(206, body)
            .header("Etag", self.etag.clone())
            .header("Accept-Ranges", "bytes")
            .header("Content-Range", format!("bytes {start}-{end}/{total}"))
    }
}

fn parse_range(header: &str) -> Option<(i64, i64)> {
    let rest = header.strip_prefix("bytes=")?;
    let (start, end) = rest.split_once('-')?;
    Some((start.parse().ok()?, end.parse().ok()?))
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "downvid-fetch-{}-{}-{tag}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn payload() -> Vec<u8> {
    let mut out = Vec::with_capacity(5120);
    for _ in 0..20 {
        for byte in 0..=255u8 {
            out.push(byte);
        }
    }
    out
}

fn prng_data(len: usize, seed: u32) -> Vec<u8> {
    let mut out = vec![0u8; len];
    let mut state = seed;
    for slot in &mut out {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *slot = (state >> 24) as u8;
    }
    out
}

fn base_options(output_path: &str) -> DirectOptions {
    DirectOptions {
        cdn_url: String::new(),
        page_url: "https://www.douyin.com/video/1".to_string(),
        output_path: output_path.to_string(),
        connections: 4,
        proxy: String::new(),
        cancel: Cancel::new(),
        on_progress: None,
    }
}

#[test]
fn segmented_download_matches_source() {
    let data = payload();
    let state = RangeState::new(data.clone());
    let server_state = Arc::clone(&state);
    let server = ServerHandle::start(move |request| server_state.handle(request));

    let dir = temp_dir("segmented");
    let out = dir.join("video.mp4");
    let last_percent = Arc::new(Mutex::new(0.0_f64));
    let last_percent_cb = Arc::clone(&last_percent);

    let mut options = base_options(&out.to_string_lossy());
    options.cdn_url = server.url("/v.mp4");
    options.connections = 4;
    options.on_progress = Some(Arc::new(move |progress: DirectProgress| {
        *last_percent_cb.lock().unwrap() = progress.percent;
    }));

    let result = download_direct(&options).expect("下载失败");
    assert_eq!(result.total, data.len() as i64);
    assert_eq!(std::fs::read(&out).unwrap(), data);
    assert!(
        *last_percent.lock().unwrap() >= 99.9,
        "结束时百分比应到 100"
    );
    for leftover in [
        format!("{}.part", out.display()),
        format!("{}.part.json", out.display()),
    ] {
        assert!(
            !Path::new(&leftover).exists(),
            "下载完成后残留了 {leftover}"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn pause_keeps_checkpoint() {
    let data = vec![0xAB_u8; 2 * UNIT as usize];
    let state = RangeState::new(data.clone());
    let server_state = Arc::clone(&state);
    let server = ServerHandle::start(move |request| server_state.handle(request));

    let dir = temp_dir("pause");
    let out = dir.join("big.mp4");
    let mut options = base_options(&out.to_string_lossy());
    options.cdn_url = server.url("/big.mp4");
    options.connections = 2;

    let cancel = options.cancel.clone();
    let cancel_cb = cancel.clone();
    options.on_progress = Some(Arc::new(move |progress: DirectProgress| {
        if progress.downloaded > 0 {
            cancel_cb.cancel();
        }
    }));

    let err = download_direct(&options);
    assert!(matches!(err, Err(DirectError::Cancelled)), "{err:?}");

    let checkpoint_raw = std::fs::read_to_string(format!("{}.part.json", out.display()))
        .expect("暂停后必须留下检查点");
    let checkpoint: Checkpoint = serde_json::from_str(&checkpoint_raw).unwrap();
    assert!(!checkpoint.segments.is_empty());
    assert!(!out.exists(), "未完成下载不该产生最终产物");
    let part = std::fs::metadata(format!("{}.part", out.display())).expect("应保留 .part");
    assert_eq!(part.len(), data.len() as u64, ".part 应预分配到完整大小");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn resume_skips_completed_ranges() {
    let data = prng_data(3 * UNIT as usize, 42);
    let state = RangeState::new(data.clone());
    let server_state = Arc::clone(&state);
    let server = ServerHandle::start(move |request| server_state.handle(request));

    let dir = temp_dir("resume");
    let out = dir.join("resume.mp4");
    let part_path = format!("{}.part", out.display());
    let checkpoint_path = format!("{}.part.json", out.display());

    // 先造一个「下载了一半」的现场：预分配 + 前两段已完成
    std::fs::write(&part_path, vec![0u8; data.len()]).unwrap();
    let segments = create_direct_segments(data.len() as i64, 2);
    assert!(segments.len() >= 3);
    let mut segments = segments;
    for segment in segments.iter_mut().take(2) {
        segment.offset = segment.end;
    }
    let done = segments[1].end as usize;
    {
        let mut file = OpenOptions::new().write(true).open(&part_path).unwrap();
        file.write_all(&data[..done]).unwrap();
    }
    let checkpoint = Checkpoint {
        resource: Resource {
            url: server.url("/v.mp4"),
            total: data.len() as i64,
            etag: "\"v1\"".to_string(),
            last_modified: String::new(),
        },
        segments: segments.clone(),
    };
    std::fs::write(&checkpoint_path, serde_json::to_vec(&checkpoint).unwrap()).unwrap();

    let mut options = base_options(&out.to_string_lossy());
    options.cdn_url = server.url("/v.mp4");
    options.connections = 2;
    download_direct(&options).expect("续传失败");
    assert_eq!(std::fs::read(&out).unwrap(), data);

    let resume_from = segments[1].end;
    let starts = state.range_starts.lock().unwrap().clone();
    for start in starts {
        assert!(
            start >= resume_from,
            "续传时重新请求了已完成的区间（起点 {start} < {resume_from}）"
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn retries_throttled_segments() {
    let data = payload();
    let state = RangeState::new(data.clone());
    state.throttle.store(2, Ordering::SeqCst);
    let server_state = Arc::clone(&state);
    let server = ServerHandle::start(move |request| server_state.handle(request));

    let dir = temp_dir("throttle");
    let out = dir.join("throttled.mp4");
    let mut options = base_options(&out.to_string_lossy());
    options.cdn_url = server.url("/v.mp4");
    options.connections = 2;
    download_direct(&options).expect("遇到 503 应该重试而不是失败");
    assert_eq!(std::fs::read(&out).unwrap(), data);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn falls_back_to_single_stream() {
    let data = payload();
    let body = data.clone();
    let server = ServerHandle::start(move |_request| HttpResponse::new(200, body.clone()));
    let dir = temp_dir("single");
    let out = dir.join("single.mp4");
    let mut options = base_options(&out.to_string_lossy());
    options.cdn_url = server.url("/v.mp4");
    options.connections = 8;
    let result = download_direct(&options).expect("单流下载失败");
    assert_eq!(std::fs::read(&out).unwrap(), data);
    assert_eq!(result.total, data.len() as i64);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn rejects_mismatched_range() {
    let data = prng_data(2 * UNIT as usize, 7);
    let total = data.len() as i64;
    let lying_data = data.clone();
    let server = ServerHandle::start(move |request| {
        let range = request.header("range").unwrap_or("");
        if let Some((start, end)) = parse_range(range) {
            if start == 0 && end == 0 {
                return HttpResponse::new(206, lying_data[..1].to_vec())
                    .header("Etag", "\"v1\"")
                    .header("Content-Range", format!("bytes 0-0/{total}"));
            }
            // 故意忽略起点，永远给前 512KB
            return HttpResponse::new(206, lying_data[..524_288].to_vec())
                .header("Etag", "\"v1\"")
                .header("Content-Range", format!("bytes 0-524287/{total}"));
        }
        HttpResponse::new(200, lying_data.clone())
    });

    let dir = temp_dir("lying");
    let out = dir.join("lying.mp4");
    let mut options = base_options(&out.to_string_lossy());
    options.cdn_url = server.url("/v.mp4");
    options.connections = 4;
    let err = download_direct(&options).expect_err("服务器返回错位区间却报告成功");
    assert!(
        err.to_string().contains("范围"),
        "错误信息应指出范围不符：{err}"
    );
    assert!(!out.exists());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn does_not_publish_invalid_responses() {
    let cases = [
        (
            "HTML 拦截页",
            "text/html",
            "<html>验证</html>",
            "",
            200,
            false,
        ),
        (
            "伪装成二进制的拦截页",
            "application/octet-stream",
            "<html>验证</html>",
            "",
            200,
            false,
        ),
        (
            "HLS 文本不是 MP4",
            "application/octet-stream",
            "#EXTM3U\n#EXT-X-VERSION:3",
            "",
            200,
            false,
        ),
        (
            "JSON 报错",
            "application/problem+json",
            r#"{"message":"expired"}"#,
            "",
            200,
            false,
        ),
        ("空响应", "video/mp4", "", "", 200, false),
        ("截断的 206", "video/mp4", "abcd", "bytes 0-3/8", 206, false),
        (
            "覆盖整文件的 206",
            "video/mp4",
            "abcdefgh",
            "bytes 0-7/8",
            206,
            true,
        ),
    ];

    for (name, mime, body, content_range, status, ok) in cases {
        let mime = mime.to_string();
        let body_owned = body.as_bytes().to_vec();
        let content_range = content_range.to_string();
        let server = ServerHandle::start(move |request| {
            if request.header("range").is_some() {
                return HttpResponse::new(416, Vec::new());
            }
            let mut response =
                HttpResponse::new(status, body_owned.clone()).header("Content-Type", mime.clone());
            if !content_range.is_empty() {
                response = response.header("Content-Range", content_range.clone());
            }
            response
        });
        let dir = temp_dir("invalid");
        let out = dir.join("test.mp4");
        let mut options = base_options(&out.to_string_lossy());
        options.cdn_url = server.url("/v.mp4");
        let result = download_direct(&options);
        if ok {
            let file = std::fs::read(&out).unwrap_or_else(|err| panic!("{name}：{err}"));
            assert_eq!(file, body.as_bytes(), "{name}：完整视频应该保存");
            assert!(result.is_ok(), "{name}：{result:?}");
        } else {
            assert!(result.is_err(), "{name}：无效响应不应报告成功");
            assert!(!out.exists(), "{name}：无效响应不应生成最终文件");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[test]
fn requires_input_and_rejects_socks_proxy() {
    let mut options = base_options("/tmp/out.mp4");
    let err = download_direct(&options).expect_err("缺少 CDN 地址应报错");
    assert!(matches!(err, DirectError::MissingInput));

    options.cdn_url = "https://example.com/v.mp4".to_string();
    options.proxy = "socks5://127.0.0.1:1080".to_string();
    let err = download_direct(&options).expect_err("socks5 应被明确拒绝");
    assert!(matches!(err, DirectError::Proxy(_)));
    assert!(err.to_string().contains("代理"), "{err}");
}

#[test]
fn parses_content_range_and_retry_after() {
    assert_eq!(parse_content_range_total("bytes 0-0/12345"), 12345);
    assert_eq!(parse_content_range_total("bytes 100-199/500"), 500);
    assert_eq!(parse_content_range_total(""), 0);
    assert_eq!(parse_content_range_total("bytes 0-0/*"), 0);
    assert_eq!(parse_content_range_total("garbage"), 0);

    assert_eq!(parse_retry_after("3"), Duration::from_secs(3));
    assert_eq!(parse_retry_after(""), Duration::ZERO);
    assert_eq!(
        parse_retry_after("Wed, 21 Oct 2015 07:28:00 GMT"),
        Duration::ZERO,
        "过去的日期应为 0"
    );
    assert_eq!(parse_http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
}

#[test]
fn range_validator_rejects_weak_etag() {
    let weak = Resource {
        etag: "W/\"weak\"".to_string(),
        last_modified: "Wed, 21 Oct 2015 07:28:00 GMT".to_string(),
        ..Resource::default()
    };
    assert_eq!(
        range_validator(&weak),
        Some("Wed, 21 Oct 2015 07:28:00 GMT")
    );
    let strong = Resource {
        etag: "\"strong\"".to_string(),
        ..Resource::default()
    };
    assert_eq!(range_validator(&strong), Some("\"strong\""));
}

#[test]
fn progress_emits_throttled_and_final_flushes() {
    let (tx, rx) = mpsc::channel();
    let cb: DirectProgressCallback = Arc::new(move |progress| {
        let _ = tx.send(progress);
    });
    let reporter = ProgressReporter::new(Some(cb));
    reporter.set_total(1000);
    reporter.advance(100);
    reporter.advance(100);
    reporter.flush();
    let first = rx.recv_timeout(Duration::from_secs(1)).expect("应有首帧");
    assert_eq!(first.downloaded, 100);
    assert!((first.percent - 10.0).abs() < 1e-6);
    let last = rx.recv_timeout(Duration::from_secs(1)).expect("应有收尾帧");
    assert_eq!(last.downloaded, 1000);
    assert!((last.percent - 100.0).abs() < 1e-6);
}
