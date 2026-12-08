//! 更新链路的端到端测试：本地起一个 HTTP 服务，跑真实的请求与下载。
//!
//! 为什么要真服务器而不是 mock 客户端：这条链路的风险集中在「选错产物」
//! 「哈希没校验」「下载路径没交回来」「回退顺序不对」——它们都在真实 I/O
//! 边界上发生，而 mock 掉的正是这个边界。
//!
//! 服务器用 `std::net::TcpListener` 手写：一个测试用的 HTTP/1.1 静态服务器
//! 二十行就够，不必为此引入依赖。

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use downvid_core::asset::Platform;
use downvid_core::update::{self, CheckOptions, Source, UpdateError};
use sha2::{Digest, Sha256};

/// 一个极简 HTTP 服务器：路径 → (状态码, 内容)。
struct TestServer {
    base: String,
}

type Routes = HashMap<String, (u16, Vec<u8>)>;

/// 起服务器。`make_routes` 在端口确定后调用，因此能拼出绝对地址。
fn spawn_server<F>(make_routes: F) -> TestServer
where
    F: FnOnce(&str) -> Routes,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let routes = make_routes(&base);

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request_line = String::new();
            if reader.read_line(&mut request_line).is_err() {
                continue;
            }
            // 请求头读到空行为止，否则客户端写完就等响应时会卡在未读数据上
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
            }
            let path = request_line
                .split_whitespace()
                .nth(1)
                .unwrap_or("/")
                .to_string();
            let (status, body) = routes
                .get(&path)
                .cloned()
                .unwrap_or((404, b"not found".to_vec()));
            let reason = if status == 200 { "OK" } else { "Not Found" };
            let header = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(&body);
            let _ = stream.flush();
        }
    });

    TestServer { base }
}

impl TestServer {
    fn urls(&self, paths: &[&str]) -> Vec<String> {
        paths.iter().map(|p| format!("{}{p}", self.base)).collect()
    }
}

fn sha256(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// 一份合法清单。其余字段固定，只让调用方控制产物。
fn manifest(version: &str, name: &str, url: &str, sha: &str, size: usize) -> Vec<u8> {
    let os = Platform::current().as_str();
    format!(
        r#"{{
  "schema_version": 1,
  "app_id": "com.downvid.downvid",
  "channel": "stable",
  "version": "{version}",
  "published_at": "2026-12-08T00:00:00Z",
  "notes": "test",
  "assets": [
    {{"name": "{name}", "os": "{os}", "arch": "universal", "url": "{url}",
      "sha256": "{sha}", "size": {size}}}
  ]
}}"#
    )
    .into_bytes()
}

/// 当前平台可自动安装的产物名。
fn installable_name(version: &str) -> String {
    match Platform::current() {
        Platform::Darwin => format!("DownVid-mac-universal-{version}.zip"),
        Platform::Windows => format!("DownVid-windows-x64-{version}-installer.exe"),
        Platform::Linux => format!("DownVid-linux-x64-{version}.AppImage"),
    }
}

fn tmp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "downvid-update-{}-{}-{tag}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(current: &str, urls: Vec<String>) -> CheckOptions {
    let mut map = HashMap::new();
    map.insert(Source::GitHub, urls);
    CheckOptions {
        current_version: current.into(),
        sources: vec![Source::GitHub],
        timeout: Duration::from_secs(10),
        manifest_urls: Some(map),
    }
}

/// 每个源给一组地址（两个源各不相同）。
fn options_multi(current: &str, github: Vec<String>, cnb: Vec<String>) -> CheckOptions {
    let mut map = HashMap::new();
    map.insert(Source::GitHub, github);
    map.insert(Source::Cnb, cnb);
    CheckOptions {
        current_version: current.into(),
        sources: vec![Source::GitHub, Source::Cnb],
        timeout: Duration::from_secs(10),
        manifest_urls: Some(map),
    }
}

#[test]
fn check_then_download_verifies_checksum() {
    let version = "2.0.0";
    let name = installable_name(version);
    let payload = b"fake installer bytes".to_vec();
    let dir = tmp_dir("ok");

    let server = spawn_server(|base| {
        let mut routes = Routes::new();
        routes.insert(
            "/manifest.json".into(),
            (
                200,
                manifest(
                    version,
                    &name,
                    &format!("{base}/{name}"),
                    &sha256(&payload),
                    payload.len(),
                ),
            ),
        );
        routes.insert(format!("/{name}"), (200, payload.clone()));
        routes
    });

    let result =
        update::check(&options("1.15.0", server.urls(&["/manifest.json"]))).expect("检查应当成功");
    assert!(result.available, "2.0.0 应判定为新版");
    assert_eq!(result.latest_version, version);
    assert!(result.asset.is_some(), "应选中可自动安装的产物");

    let plan = update::plan(&result).unwrap();
    let mut progress = Vec::new();
    let path = plan
        .download(&dir, Duration::from_secs(10), |done, total| {
            progress.push((done, total));
        })
        .expect("下载应成功");

    assert_eq!(std::fs::read(&path).unwrap(), payload);
    assert!(path.ends_with(&name));
    assert!(!progress.is_empty(), "应当报告进度");
    // 校验通过后不该留下 .part
    assert!(!dir.join(format!("{name}.part")).exists());

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn bad_checksum_deletes_the_download() {
    let version = "2.0.0";
    let name = installable_name(version);
    let payload = b"tampered".to_vec();
    let dir = tmp_dir("badsum");

    // 故意写一个错的哈希：模拟「清单被改过」或「下载被中间人替换」
    let server = spawn_server(|base| {
        let mut routes = Routes::new();
        routes.insert(
            "/manifest.json".into(),
            (
                200,
                manifest(
                    version,
                    &name,
                    &format!("{base}/{name}"),
                    &"0".repeat(64),
                    payload.len(),
                ),
            ),
        );
        routes.insert(format!("/{name}"), (200, payload.clone()));
        routes
    });

    let result = update::check(&options("1.15.0", server.urls(&["/manifest.json"]))).unwrap();
    let plan = update::plan(&result).unwrap();

    let err = plan
        .download(&dir, Duration::from_secs(10), |_, _| {})
        .expect_err("哈希不符必须失败");
    assert!(
        matches!(err, UpdateError::Checksum { .. }),
        "实际错误：{err}"
    );
    assert_eq!(update::error_code(&err), "checksum");

    // 关键：坏包不能留在磁盘上
    assert!(!dir.join(&name).exists(), "校验失败后不应留下成品");
    assert!(
        !dir.join(format!("{name}.part")).exists(),
        "也不该留下 .part"
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn falls_back_to_the_second_manifest_url() {
    let version = "2.0.0";
    let name = installable_name(version);
    let payload = b"x".to_vec();

    let server = spawn_server(|base| {
        let mut routes = Routes::new();
        routes.insert(
            "/good.json".into(),
            (
                200,
                manifest(
                    version,
                    &name,
                    &format!("{base}/{name}"),
                    &sha256(&payload),
                    payload.len(),
                ),
            ),
        );
        routes
    });

    // 第一条 404，第二条正常：回退必须生效，否则域名挂一次就全量失效
    let result = update::check(&options(
        "1.15.0",
        server.urls(&["/missing.json", "/good.json"]),
    ))
    .expect("第二条地址应当兜住");
    assert_eq!(result.latest_version, version);
    assert!(
        result.failed_sources.is_empty(),
        "回退成功不算失败源，否则界面会误报「部分源不可用」"
    );
}

#[test]
fn all_sources_down_is_an_error_not_up_to_date() {
    let server = spawn_server(|_| Routes::new());
    let opts = options_multi(
        "1.15.0",
        server.urls(&["/nope.json"]),
        server.urls(&["/nope.json"]),
    );

    let err = update::check(&opts).expect_err("全部 404 时必须是错误");
    assert!(matches!(err, UpdateError::NoSource(_)));
    assert_eq!(update::error_code(&err), "source");
}

#[test]
fn same_version_with_a_failed_source_is_incomplete() {
    let version = "1.15.0";
    let name = installable_name(version);
    let payload = b"x".to_vec();

    let server = spawn_server(|base| {
        let mut routes = Routes::new();
        routes.insert(
            "/ok.json".into(),
            (
                200,
                manifest(
                    version,
                    &name,
                    &format!("{base}/{name}"),
                    &sha256(&payload),
                    payload.len(),
                ),
            ),
        );
        routes
    });

    // GitHub 完全不可用，CNB 返回「同版本」：
    // 不能说「已是最新」，因为失败的源可能才是最新的
    let opts = options_multi(
        version,
        server.urls(&["/missing.json"]),
        server.urls(&["/ok.json"]),
    );
    let result = update::check(&opts).unwrap();

    assert!(!result.available);
    assert!(result.incomplete, "有失败源且无新版时必须标记不完整");
    assert_eq!(result.failed_sources.len(), 1, "应记录失败的源");
}

#[test]
fn picks_the_newest_of_several_sources() {
    let payload = b"x".to_vec();
    let old = "2.0.0";
    let new = "2.1.0";
    let old_name = installable_name(old);
    let new_name = installable_name(new);

    let server = spawn_server(|base| {
        let mut routes = Routes::new();
        routes.insert(
            "/old.json".into(),
            (
                200,
                manifest(
                    old,
                    &old_name,
                    &format!("{base}/{old_name}"),
                    &sha256(&payload),
                    1,
                ),
            ),
        );
        routes.insert(
            "/new.json".into(),
            (
                200,
                manifest(
                    new,
                    &new_name,
                    &format!("{base}/{new_name}"),
                    &sha256(&payload),
                    1,
                ),
            ),
        );
        routes
    });

    // 两个源各给不同版本：必须取最高的那个，而不是「先响应的那个」。
    // 早先的实现按首个成功响应判定，旧镜像会挡住新版。
    let result = update::check(&options_multi(
        "1.15.0",
        server.urls(&["/old.json"]),
        server.urls(&["/new.json"]),
    ))
    .unwrap();
    assert_eq!(result.latest_version, new, "应取较高版本");
}

#[test]
fn discovery_only_manifest_has_no_plan() {
    let version = "2.0.0";
    // 只有「只能手动装」的形态 → 不该给出下载计划
    let name = match Platform::current() {
        Platform::Darwin => format!("DownVid-mac-universal-{version}.dmg"),
        Platform::Windows => format!("DownVid-windows-x64-{version}.zip"),
        Platform::Linux => format!("DownVid-linux-x64-{version}.deb"),
    };

    let server = spawn_server(|base| {
        let mut routes = Routes::new();
        routes.insert(
            "/m.json".into(),
            (
                200,
                manifest(
                    version,
                    &name,
                    &format!("{base}/{name}"),
                    &"a".repeat(64),
                    1,
                ),
            ),
        );
        routes
    });

    let result = update::check(&options("1.15.0", server.urls(&["/m.json"]))).unwrap();
    assert!(result.available, "版本更新要说出来");
    assert!(result.asset.is_none(), "但不能给出可自动安装的产物");

    let err = update::plan(&result).expect_err("没有可安装产物时不能生成计划");
    assert!(matches!(err, UpdateError::NoInstallableAsset { .. }));
    assert_eq!(update::error_code(&err), "no_asset");
}
