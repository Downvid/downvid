//! 子进程 PATH 整理：给 GUI 应用里启动的子进程一份「能用」的 PATH。
//!
//! 从 Finder / 程序坞启动的 macOS 应用只有极简 PATH（`/usr/bin:/bin:/usr/sbin:/sbin`）：
//! 托管目录里的 yt-dlp 是 zipapp，shebang 是 `#!/usr/bin/env python3`——PATH 里只有
//! 系统自带的 Python 3.9 时，它在启动瞬间就报
//! `ImportError: Only Python versions 3.11 and above are supported`，界面上只得到一句
//! 「无法解析该链接」。
//!
//! 规则与 `backend/internal/runtime` 的 `EnsureChildPath` 一致：
//!   1. 合并当前 PATH 与登录 shell 的 PATH（保留顺序、去重）
//!   2. 把第一个能跑、且是 3.11+ 的 `python3` 所在目录提到最前
//!
//! Go 那边直接 `os.Setenv("PATH", …)`；Rust 2024 的 `set_var` 是 unsafe，而本 crate
//! `deny(unsafe_code)`——所以不改进程环境，由调用方在起子进程时
//! `.env("PATH", downvid_core::envpath::child_path())`。

use std::ffi::OsString;
use std::sync::LazyLock;

/// 合并并修好的子进程 PATH（同进程只算一次：要起登录 shell，不该每次重复跑）。
pub fn child_path() -> OsString {
    static CACHE: LazyLock<OsString> = LazyLock::new(compute);
    CACHE.clone()
}

#[cfg(unix)]
fn compute() -> OsString {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let current = current.to_string_lossy().into_owned();
    let merged = merge_path(&current, &login_shell_path());
    OsString::from(ensure_modern_python(merged))
}

#[cfg(not(unix))]
fn compute() -> OsString {
    // Windows 不做登录 shell 合并（与 Go 的 EnsureChildPath 一致）
    std::env::var_os("PATH").unwrap_or_default()
}

/// 把 extra 并入 current：去空、去重、保留顺序。
#[cfg(unix)]
fn merge_path(current: &str, extra: &[String]) -> String {
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for dir in current.split(':').chain(extra.iter().map(String::as_str)) {
        let dir = dir.trim();
        if dir.is_empty() || !seen.insert(dir.to_string()) {
            continue;
        }
        out.push(dir);
    }
    out.join(":")
}

/// 登录 shell 的 PATH（`$SHELL -l -c 'printf %s "$PATH"'`；超时放弃，不阻塞）。
#[cfg(unix)]
fn login_shell_path() -> Vec<String> {
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string());
    let mut cmd = std::process::Command::new(shell);
    cmd.args(["-l", "-c", "printf %s \"$PATH\""]);
    match run_output_timeout(&mut cmd, std::time::Duration::from_secs(3)) {
        Some(out) => out
            .trim()
            .split(':')
            .map(|dir| dir.trim().to_string())
            .filter(|dir| !dir.is_empty())
            .collect(),
        None => Vec::new(),
    }
}

/// 把满足 yt-dlp 要求的 python3 所在目录提到 PATH 最前。
///
/// 光合并登录 shell 的 PATH 不够：`/usr/bin` 通常排第一，里面有系统自带的 Python 3.9，
/// zipapp 的 shebang 会先命中它。一个 3.11+ 都找不到时原样返回（交给后续错误如实报告）。
#[cfg(unix)]
fn ensure_modern_python(path: String) -> String {
    for (index, dir) in path.split(':').enumerate() {
        let dir = dir.trim();
        if dir.is_empty() {
            continue;
        }
        let candidate = std::path::Path::new(dir).join("python3");
        let Ok(meta) = std::fs::metadata(&candidate) else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let mut cmd = std::process::Command::new(&candidate);
        cmd.arg("--version");
        let suitable = run_output_timeout(&mut cmd, std::time::Duration::from_secs(2))
            .is_some_and(|out| python_suitable(&out));
        if !suitable {
            continue;
        }
        if index == 0 {
            return path;
        }
        return format!("{dir}:{path}");
    }
    path
}

/// `python3 --version` 的输出是否满足 yt-dlp 的要求（3.11+）。
#[cfg(unix)]
fn python_suitable(out: &str) -> bool {
    let mut fields = out.split_whitespace();
    if fields.next() != Some("Python") {
        return false;
    }
    let Some(version) = fields.next() else {
        return false;
    };
    let mut parts = version.split('.');
    let major: u32 = match parts.next().and_then(|p| p.parse().ok()) {
        Some(value) => value,
        None => return false,
    };
    let minor: u32 = match parts.next().and_then(|p| p.parse().ok()) {
        Some(value) => value,
        None => return false,
    };
    major > 3 || (major == 3 && minor >= 11)
}

/// 跑一个命令取 stdout，带超时（超时杀掉子进程，返回 None）。
#[cfg(unix)]
fn run_output_timeout(
    cmd: &mut std::process::Command,
    timeout: std::time::Duration,
) -> Option<String> {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::Instant;

    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut stdout = child.stdout.take()?;
    let mut out = String::new();
    stdout.read_to_string(&mut out).ok()?;
    Some(out)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn python_suitable_requires_3_11() {
        assert!(python_suitable("Python 3.11.0\n"));
        assert!(python_suitable("Python 3.15.3"));
        assert!(!python_suitable("Python 3.9.6"));
        assert!(!python_suitable("Python 2.7.18"));
        assert!(!python_suitable("garbage"));
        assert!(!python_suitable(""));
    }

    #[test]
    fn merge_path_dedupes_and_keeps_order() {
        let got = merge_path(
            "/usr/bin:/bin",
            &["/opt/homebrew/bin".into(), "/bin".into()],
        );
        assert_eq!(got, "/usr/bin:/bin:/opt/homebrew/bin");
    }

    fn fake_python(dir: &std::path::Path, version_line: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("python3");
        std::fs::write(&path, format!("#!/bin/sh\necho {version_line}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn modern_python_is_moved_to_front() {
        let root = std::env::temp_dir().join(format!("downvid-envpath-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let old = root.join("old");
        let new = root.join("new");
        fake_python(&old, "Python 3.9.6");
        fake_python(&new, "Python 3.13.0");
        let path = format!("{}:{}", old.display(), new.display());
        let got = ensure_modern_python(path);
        assert_eq!(
            got,
            format!("{}:{}:{}", new.display(), old.display(), new.display())
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_modern_python_leaves_path_untouched() {
        let root = std::env::temp_dir().join(format!("downvid-envpath-old-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let old = root.join("old");
        fake_python(&old, "Python 3.9.6");
        let path = old.display().to_string();
        assert_eq!(ensure_modern_python(path.clone()), path);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_dirs_are_skipped() {
        let path = "/nonexistent-downvid-dir-xyz:/another-missing".to_string();
        assert_eq!(ensure_modern_python(path.clone()), path);
    }
}
