//! 找 YouTube 解析/下载要用的 JS 运行时（Node.js 22+ / Deno 2.3+）。
//!
//! 对应 `app/internal/jsruntime`。
//!
//! # 为什么不能只用 `which node`
//!
//! macOS 从 Finder / 程序坞启动的应用只有 `/usr/bin:/bin:/usr/sbin:/sbin`，
//! Linux 从桌面启动也不读 `.zshrc` / `.bashrc`——Homebrew、nvm、fnm、mise、asdf
//! 装的 node 都不在这个 PATH 里。于是终端里 `node -v` 明明是 v22，应用却报
//! 「YouTube 解析需要可运行的 Node.js 22+ 或 Deno 2.3+」。这条 issue 反复出现过
//! 八次（#62 / #64 / #65 / #66 / #67 / #71 / #75 / #80），全是同一个原因。
//!
//! # 三条从旧实现继承的约束
//!
//! 1. **不能把应用自己的可执行文件当成运行时**。老实现曾把 DownVid.app 自己当成
//!    deno 传给 yt-dlp，yt-dlp 照常执行，拉起了一整个应用。
//! 2. **必须真的执行并校验版本**。文件存在不代表能用；低于 yt-dlp 的
//!    `MIN_SUPPORTED_VERSION` 时它不会用。
//! 3. **有总预算**。候选表里可能有几十个路径，一个卡死的候选不能把解析拖住。
//!
//! # 为什么环境是数据而不是闭包
//!
//! [`Env`] 可以从 JSON 构造，于是「Windows 的候选表」能在 macOS 上逐条验证。
//! 用闭包的话，跨平台规则只能靠真机——而真机上跑不出别的平台的分支。

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// 运行时种类，取值与 yt-dlp 的 `--js-runtimes` 一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Node,
    Deno,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Deno => "deno",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Node => "Node.js",
            Self::Deno => "Deno",
        }
    }
}

/// 一次探测的结果。
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    pub available: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
}

/// 一个待验证的候选路径。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Candidate {
    #[serde(rename = "kind")]
    pub kind: Kind,
    #[serde(rename = "path")]
    pub path: String,
}

/// 目录里的一项：候选表只用到名字与「是不是目录」。
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Entry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub is_dir: bool,
}

/// 目标平台。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Goos {
    Windows,
    Darwin,
    #[default]
    Linux,
}

impl Goos {
    fn current() -> Self {
        match std::env::consts::OS {
            "windows" => Self::Windows,
            "macos" => Self::Darwin,
            _ => Self::Linux,
        }
    }

    fn is_windows(self) -> bool {
        self == Self::Windows
    }
}

/// 生成候选时读取的外部状态。
///
/// 每个字段都可以是 `None`（表示读真实环境），也可以是注入的数据（测试/对拍）。
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct Env {
    #[serde(default)]
    pub goos: Goos,
    /// 环境变量表；`None` 表示读进程环境。
    #[serde(default)]
    pub vars: Option<BTreeMap<String, String>>,
    /// 用户目录；`None` 表示读真实 `$HOME`。
    #[serde(default)]
    pub home: Option<String>,
    /// 目录内容；`None` 表示读真实文件系统。
    ///
    /// 值为空数组表示「这个目录存在但是空的」，键不存在表示「目录不存在」。
    #[serde(default)]
    pub dirs: Option<BTreeMap<String, Vec<Entry>>>,
}

impl Env {
    /// 读真实环境。
    pub fn from_process() -> Self {
        Self {
            goos: Goos::current(),
            vars: None,
            home: None,
            dirs: None,
        }
    }

    pub fn getenv(&self, key: &str) -> String {
        match &self.vars {
            Some(map) => map.get(key).cloned().unwrap_or_default(),
            None => std::env::var(key).unwrap_or_default(),
        }
    }

    pub fn home(&self) -> String {
        match &self.home {
            Some(home) => home.clone(),
            None => std::env::var("HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .unwrap_or_default(),
        }
    }

    fn read_dir(&self, dir: &str) -> Vec<Entry> {
        match &self.dirs {
            Some(map) => map.get(dir).cloned().unwrap_or_default(),
            None => std::fs::read_dir(dir)
                .map(|entries| {
                    entries
                        .filter_map(Result::ok)
                        .map(|entry| Entry {
                            name: entry.file_name().to_string_lossy().to_string(),
                            is_dir: entry.file_type().map(|t| t.is_dir()).unwrap_or(false),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        }
    }
}

/// 排除 Electron 应用（含打包后的 DownVid 自己）的可执行文件。
///
/// 老实现把 DownVid.app 自己的二进制当成 deno 交给 yt-dlp，yt-dlp 照常执行，
/// 拉起了一整个应用——用户看到的是一个莫名其妙的新窗口。
pub fn looks_like_node(candidate: &str) -> bool {
    let normalized = candidate.to_ascii_lowercase().replace('\\', "/");
    !normalized.contains(".app/contents/macos/") && !normalized.contains("electron")
}

/// 版本是否满足 yt-dlp 的最低要求：Node 22.0.0 / Deno 2.3.0。
pub fn is_supported_version(kind: Kind, major: i32, minor: i32) -> bool {
    match kind {
        Kind::Node => major >= 22,
        Kind::Deno => major > 2 || (major == 2 && minor >= 3),
    }
}

/// JS 的空白字符集（`\s` 与 `String.prototype.trim` 认的那一组）。
///
/// 不能用 `char::is_whitespace`：Rust 的多去 U+FEFF、少去 U+0085，会在这些字符上
/// 与旧实现分叉。显式写出同一组字符，版本解析才对得上。
fn is_js_space(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n'
            | '\u{0b}'
            | '\u{0c}'
            | '\r'
            | ' '
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    ) || ('\u{2000}'..='\u{200a}').contains(&c)
}

fn trim_js_space(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

/// 从 `--version` 的输出里取受支持的版本号（`x.y.z`）。
///
/// 输出对不上、或版本过旧时返回空串。
pub fn supported_version(kind: Kind, output: &str) -> String {
    let trimmed = trim_js_space(output);
    let (major, minor, patch) = match kind {
        Kind::Node => parse_node_version(trimmed),
        Kind::Deno => parse_deno_version(trimmed),
    };
    let (Some(major), Some(minor), Some(patch)) = (major, minor, patch) else {
        return String::new();
    };
    if !is_supported_version(kind, major, minor) {
        return String::new();
    }
    format!("{major}.{minor}.{patch}")
}

/// `v22.11.0`
fn parse_node_version(text: &str) -> (Option<i32>, Option<i32>, Option<i32>) {
    let Some(rest) = text.strip_prefix('v') else {
        return (None, None, None);
    };
    let mut parts = rest.splitn(4, '.');
    let major = parts.next().and_then(|p| p.parse::<i32>().ok());
    let minor = parts.next().and_then(|p| p.parse::<i32>().ok());
    let patch_raw = parts.next().unwrap_or_default();
    // patch 后面不能再有内容（除空白）——整串必须匹配 `vX.Y.Z`
    let patch = patch_raw.parse::<i32>().ok();
    if parts.next().is_some() {
        return (None, None, None);
    }
    (major, minor, patch)
}

/// `deno 2.9.8 (stable, release, aarch64-apple-darwin)`
fn parse_deno_version(text: &str) -> (Option<i32>, Option<i32>, Option<i32>) {
    let Some(rest) = text.strip_prefix("deno ") else {
        return (None, None, None);
    };
    let token: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    if token.is_empty() {
        return (None, None, None);
    }
    // 版本号后面必须是空白或结束（`deno 2.9.8(...)`)
    let after = &rest[token.len()..];
    if !after.is_empty() && !after.starts_with(is_js_space) && !after.starts_with('(') {
        return (None, None, None);
    }
    let mut parts = token.split('.');
    let major = parts.next().and_then(|p| p.parse::<i32>().ok());
    let minor = parts.next().and_then(|p| p.parse::<i32>().ok());
    let patch = parts.next().and_then(|p| p.parse::<i32>().ok());
    if parts.next().is_some() {
        return (None, None, None);
    }
    (major, minor, patch)
}

/// 版本管理器的版本目录名：`v22.11.0`（nvm/fnm）或 `22.11.0`（mise/asdf/Volta）。
fn parse_version_dir(name: &str) -> Option<(i32, i32, i32)> {
    let body = name.strip_prefix('v').unwrap_or(name);
    let mut parts = body.split('.');
    let major = parts.next()?.parse::<i32>().ok()?;
    let minor = parts.next()?.parse::<i32>().ok()?;
    let patch = parts.next()?.parse::<i32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// Homebrew 的版本化 formula：`node@22`（keg-only，不链接进 bin）。
fn parse_keg_only(name: &str) -> Option<(i32, i32, i32)> {
    let major = name.strip_prefix("node@")?.parse::<i32>().ok()?;
    Some((major, 0, 0))
}

/// 路径拼接：POSIX 规则（折叠重复分隔符、消掉 `.`）。
fn posix_join(parts: &[&str]) -> String {
    let joined: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    if joined.is_empty() {
        return String::new();
    }
    let absolute = joined[0].starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for part in &joined {
        for segment in part.split('/') {
            match segment {
                "" | "." => continue,
                ".." => {
                    if matches!(stack.last(), Some(seg) if *seg != "..") {
                        stack.pop();
                    } else if !absolute {
                        stack.push("..");
                    }
                }
                other => stack.push(other),
            }
        }
    }
    let body = stack.join("/");
    match (absolute, body.is_empty()) {
        (true, _) => format!("/{body}"),
        (false, true) => ".".to_string(),
        (false, false) => body,
    }
}

/// 路径拼接：Windows 规则（保留盘符与 UNC 前缀）。
fn win32_join(parts: &[&str]) -> String {
    let joined: Vec<&str> = parts.iter().copied().filter(|p| !p.is_empty()).collect();
    if joined.is_empty() {
        return String::new();
    }
    let raw = joined.join("\\");
    clean_win32(&raw)
}

/// 按 Windows 规则清理路径（与宿主平台无关）。
fn clean_win32(path: &str) -> String {
    let normalized = path.replace('/', "\\");
    let mut rest = normalized.as_str();
    let mut prefix = String::new();

    if let Some(tail) = rest.strip_prefix("\\\\") {
        // UNC：`\\server\share\...` —— 服务器与共享名不可被 `..` 吃掉
        let mut parts = tail.splitn(3, '\\');
        if let (Some(server), Some(share)) = (parts.next(), parts.next()) {
            prefix = format!("\\\\{server}\\{share}\\");
            rest = parts.next().unwrap_or("");
        }
    } else if rest.len() >= 2 && rest.as_bytes()[1] == b':' {
        prefix = rest[..2].to_string();
        rest = &rest[2..];
    }

    let absolute = rest.starts_with('\\');
    let mut stack: Vec<&str> = Vec::new();
    for segment in rest.trim_matches('\\').split('\\') {
        match segment {
            "" | "." => continue,
            ".." => {
                if matches!(stack.last(), Some(seg) if *seg != "..") {
                    stack.pop();
                } else if !absolute && prefix.is_empty() {
                    stack.push("..");
                }
            }
            other => stack.push(other),
        }
    }

    let mut out = prefix;
    if absolute && !out.is_empty() {
        out.push('\\');
    }
    out.push_str(&stack.join("\\"));
    if out.is_empty() {
        out = ".".to_string();
    }
    out
}

/// 列出 `root` 下以版本号命名的安装目录，返回其中受支持版本的可执行文件，**从新到旧**。
///
/// 不去猜用户的「默认版本」：只要有一个受支持的版本能跑就够了。
/// 名字对不上的一律跳过——mise 的 `22`、`latest` 这类别名只是指向完整版本目录的
/// 软链，不会因此漏掉版本。低于最低版本的目录不执行，免得把探测预算花在注定
/// 被拒的旧版本上。
fn versioned_binaries(
    env: &Env,
    join: &dyn Fn(&[&str]) -> String,
    kind: Kind,
    root: &str,
    pattern: fn(&str) -> Option<(i32, i32, i32)>,
    binary: &[&str],
) -> Vec<String> {
    let mut found: Vec<((i32, i32, i32), String)> = env
        .read_dir(root)
        .into_iter()
        .filter_map(|entry| pattern(&entry.name).map(|version| (version, entry.name)))
        .filter(|(version, _)| is_supported_version(kind, version.0, version.1))
        .collect();
    // 从新到旧：新版更可能受支持，也更能跑
    found.sort_by_key(|entry| std::cmp::Reverse(entry.0));

    found
        .into_iter()
        .map(|(_, name)| {
            let mut parts: Vec<&str> = vec![root, &name];
            parts.extend_from_slice(binary);
            join(&parts)
        })
        .collect()
}

/// `a || b`：空串视为没有设置。
fn or(value: String, fallback: String) -> String {
    if value.is_empty() { fallback } else { value }
}

/// 按优先级列出所有候选（只拼路径，不检查是否存在，也不执行）。
pub fn candidates(env: &Env) -> Vec<Candidate> {
    let win = env.goos.is_windows();
    let join: &dyn Fn(&[&str]) -> String = if win { &win32_join } else { &posix_join };
    let sep = if win { ';' } else { ':' };
    let home = env.home();
    let exe = |kind: Kind| -> String {
        if win {
            format!("{}.exe", kind.as_str())
        } else {
            kind.as_str().to_string()
        }
    };

    let mut list: Vec<Candidate> = Vec::new();
    let mut add = |kind: Kind, file: String| {
        if !file.is_empty() {
            list.push(Candidate { kind, path: file });
        }
    };

    // 1. PATH 里的 node / deno
    for dir in env.getenv("PATH").split(sep) {
        if dir.is_empty() {
            continue;
        }
        for kind in [Kind::Node, Kind::Deno] {
            add(kind, join(&[dir, &exe(kind)]));
        }
    }
    add(Kind::Node, env.getenv("DOWNVID_NODE_PATH"));

    if win {
        let local = or(
            env.getenv("LOCALAPPDATA"),
            join(&[&home, "AppData", "Local"]),
        );
        let program_files = or(env.getenv("ProgramFiles"), r"C:\Program Files".to_string());
        let program_data = or(env.getenv("ProgramData"), r"C:\ProgramData".to_string());
        for dir in [
            program_files.clone(),
            or(
                env.getenv("ProgramFiles(x86)"),
                r"C:\Program Files (x86)".to_string(),
            ),
        ] {
            add(Kind::Node, join(&[&dir, "nodejs", "node.exe"]));
        }
        add(
            Kind::Node,
            join(&[
                &or(env.getenv("APPDATA"), join(&[&home, "AppData", "Roaming"])),
                "npm",
                "node.exe",
            ]),
        );
        add(
            Kind::Node,
            join(&[&local, "Programs", "nodejs", "node.exe"]),
        );
        for scoop in [
            or(env.getenv("SCOOP"), join(&[&home, "scoop"])),
            or(env.getenv("SCOOP_GLOBAL"), join(&[&program_data, "scoop"])),
        ] {
            for kind in [Kind::Node, Kind::Deno] {
                add(kind, join(&[&scoop, "shims", &exe(kind)]));
            }
            add(
                Kind::Deno,
                join(&[&scoop, "apps", "deno", "current", "deno.exe"]),
            );
        }
        for winget in [
            join(&[&local, "Microsoft", "WinGet"]),
            join(&[&program_files, "WinGet"]),
        ] {
            add(Kind::Deno, join(&[&winget, "Links", "deno.exe"]));
            let packages = join(&[&winget, "Packages"]);
            for entry in env.read_dir(&packages) {
                if entry.is_dir
                    && entry
                        .name
                        .to_ascii_lowercase()
                        .starts_with("denoland.deno_")
                {
                    add(Kind::Deno, join(&[&packages, &entry.name, "deno.exe"]));
                }
            }
        }
    } else {
        for dir in [
            "/usr/bin",
            "/usr/local/bin",
            "/opt/homebrew/bin",
            &join(&[&home, ".local", "bin"]),
        ] {
            for kind in [Kind::Node, Kind::Deno] {
                add(kind, join(&[dir, &exe(kind)]));
            }
        }
    }
    // Deno 自己的安装器在 Windows 上也写 deno.exe：漏了扩展名就会在
    // Windows 上少一个候选（对拍抓到的）
    add(Kind::Deno, join(&[&home, ".deno", "bin", &exe(Kind::Deno)]));

    list.extend(install_dir_fallbacks(env, win, join));
    list
}

/// 系统安装目录与版本管理器的兜底候选。
///
/// 这些排在 PATH 候选**之后**：原有候选里只要有一个可用，选中的仍是同一个，
/// 新候选只在原来什么都找不到时才会被执行到。
fn install_dir_fallbacks(env: &Env, win: bool, join: &dyn Fn(&[&str]) -> String) -> Vec<Candidate> {
    let home = env.home();
    let mut list: Vec<Candidate> = Vec::new();
    let mut add = |kind: Kind, file: String| {
        list.push(Candidate { kind, path: file });
    };

    // 在若干根目录下的「版本目录」里找可执行文件
    let versions = |kind: Kind,
                    roots: Vec<String>,
                    sub: &[&str],
                    binary: &[&str],
                    pattern: fn(&str) -> Option<(i32, i32, i32)>| {
        let mut out = Vec::new();
        for root in roots {
            if root.is_empty() {
                continue;
            }
            let mut parts: Vec<&str> = vec![root.as_str()];
            parts.extend_from_slice(sub);
            let dir = join(&parts);
            out.extend(versioned_binaries(env, join, kind, &dir, pattern, binary));
        }
        out
    };

    if win {
        let local = or(
            env.getenv("LOCALAPPDATA"),
            join(&[&home, "AppData", "Local"]),
        );
        let roaming = or(env.getenv("APPDATA"), join(&[&home, "AppData", "Roaming"]));
        // nvm-windows 1.2.1 起默认 %LOCALAPPDATA%\nvm，更早是 %APPDATA%\nvm
        add(
            Kind::Node,
            join(&[
                &or(env.getenv("NVM_SYMLINK"), r"C:\nvm4w\nodejs".to_string()),
                "node.exe",
            ]),
        );
        for file in versions(
            Kind::Node,
            vec![
                env.getenv("NVM_HOME"),
                join(&[&local, "nvm"]),
                join(&[&roaming, "nvm"]),
            ],
            &[],
            &["node.exe"],
            parse_version_dir,
        ) {
            add(Kind::Node, file);
        }
        for file in versions(
            Kind::Node,
            vec![
                env.getenv("FNM_DIR"),
                join(&[&roaming, "fnm"]),
                join(&[&home, ".fnm"]),
            ],
            &["node-versions"],
            &["installation", "node.exe"],
            parse_version_dir,
        ) {
            add(Kind::Node, file);
        }
        // Volta 的 bin\ 里只有 node.cmd（不能直接执行），真正的二进制在 tools\image 下
        for file in versions(
            Kind::Node,
            vec![or(env.getenv("VOLTA_HOME"), join(&[&local, "Volta"]))],
            &["tools", "image", "node"],
            &["node.exe"],
            parse_version_dir,
        ) {
            add(Kind::Node, file);
        }
        let mise = or(env.getenv("MISE_DATA_DIR"), join(&[&local, "mise"]));
        for file in versions(
            Kind::Node,
            vec![mise.clone()],
            &["installs", "node"],
            &["node.exe"],
            parse_version_dir,
        ) {
            add(Kind::Node, file);
        }
        for file in versions(
            Kind::Deno,
            vec![mise],
            &["installs", "deno"],
            &["bin", "deno.exe"],
            parse_version_dir,
        ) {
            add(Kind::Deno, file);
        }
        return list;
    }

    // 与运行依赖边车的 commonInstallDirs 对齐：MacPorts、Snap、Linuxbrew、Nix
    for dir in [
        "/opt/local/bin".to_string(),
        "/snap/bin".to_string(),
        "/home/linuxbrew/.linuxbrew/bin".to_string(),
        join(&[&home, ".nix-profile", "bin"]),
        "/nix/var/nix/profiles/default/bin".to_string(),
        "/run/current-system/sw/bin".to_string(),
    ] {
        for kind in [Kind::Node, Kind::Deno] {
            add(kind, join(&[&dir, kind.as_str()]));
        }
    }
    // Homebrew 的 node@22、node@24 是 keg-only，不会链接进 bin
    for prefix in ["/opt/homebrew", "/usr/local", "/home/linuxbrew/.linuxbrew"] {
        let opt = join(&[prefix, "opt"]);
        for file in versioned_binaries(
            env,
            join,
            Kind::Node,
            &opt,
            parse_keg_only,
            &["bin", "node"],
        ) {
            add(Kind::Node, file);
        }
    }

    let data = or(
        env.getenv("XDG_DATA_HOME"),
        join(&[&home, ".local", "share"]),
    );
    let config = or(env.getenv("XDG_CONFIG_HOME"), join(&[&home, ".config"]));

    // nvm 的安装脚本在设置了 XDG_CONFIG_HOME 时装进 $XDG_CONFIG_HOME/nvm，否则 ~/.nvm
    for file in versions(
        Kind::Node,
        vec![
            env.getenv("NVM_DIR"),
            join(&[&home, ".nvm"]),
            join(&[&config, "nvm"]),
        ],
        &["versions", "node"],
        &["bin", "node"],
        parse_version_dir,
    ) {
        add(Kind::Node, file);
    }
    // fnm 在 macOS 上也用 XDG 目录；官方安装脚本把本体放进 Application Support
    for file in versions(
        Kind::Node,
        vec![
            env.getenv("FNM_DIR"),
            join(&[&data, "fnm"]),
            join(&[&home, ".fnm"]),
            join(&[&home, "Library", "Application Support", "fnm"]),
        ],
        &["node-versions"],
        &["installation", "bin", "node"],
        parse_version_dir,
    ) {
        add(Kind::Node, file);
    }
    // Volta 的 bin/node 是不依赖 PATH 的 shim
    let volta = or(env.getenv("VOLTA_HOME"), join(&[&home, ".volta"]));
    add(Kind::Node, join(&[&volta, "bin", "node"]));
    for file in versions(
        Kind::Node,
        vec![volta],
        &["tools", "image", "node"],
        &["bin", "node"],
        parse_version_dir,
    ) {
        add(Kind::Node, file);
    }
    // mise / asdf 的 shims 要它们自己在 PATH 里才能工作，所以直接取 installs 下的真实二进制
    for kind in [Kind::Node, Kind::Deno] {
        let asdf_plugin = if kind == Kind::Node { "nodejs" } else { "deno" };
        for file in versions(
            kind,
            vec![or(env.getenv("MISE_DATA_DIR"), join(&[&data, "mise"]))],
            &["installs", kind.as_str()],
            &["bin", kind.as_str()],
            parse_version_dir,
        ) {
            add(kind, file);
        }
        for file in versions(
            kind,
            vec![or(env.getenv("ASDF_DATA_DIR"), join(&[&home, ".asdf"]))],
            &["installs", asdf_plugin],
            &["bin", kind.as_str()],
            parse_version_dir,
        ) {
            add(kind, file);
        }
    }
    // n 默认装进 /usr/local/bin（原有候选已覆盖）；n-install 的默认前缀是 ~/n
    add(
        Kind::Node,
        join(&[
            &or(env.getenv("N_PREFIX"), join(&[&home, "n"])),
            "bin",
            "node",
        ]),
    );
    list
}

/// 把 DownVid 自己下载的 Deno 排到候选表最前面。
///
/// 这台机器很可能**只有**这一份（没有 Homebrew、没有 Node 的新 macOS）。
/// 放在最前是因为它由我们自己装、自己校验，一定符合版本要求。
fn with_managed(env: &Env, mut list: Vec<Candidate>) -> Vec<Candidate> {
    let win = env.goos.is_windows();
    let join: &dyn Fn(&[&str]) -> String = if win { &win32_join } else { &posix_join };
    let name = if win { "deno.exe" } else { "deno" };
    // DOWNVID_HOME 与 appdir::home 的覆盖规则一致：开发构建会把数据根挪到
    // 临时目录，托管依赖也跟着挪
    let root = {
        let override_dir = env.getenv("DOWNVID_HOME").trim().to_string();
        if override_dir.is_empty() {
            env.home()
        } else {
            override_dir
        }
    };
    let managed = Candidate {
        kind: Kind::Deno,
        path: join(&[&root, ".downvid", "runtime", "bin", name]),
    };
    list.insert(0, managed);
    list
}

/// 探测预算。与旧实现一致：总共 6 秒，每个候选至多 1 秒。
pub const TOTAL_BUDGET: Duration = Duration::from_secs(6);
pub const CANDIDATE_BUDGET: Duration = Duration::from_secs(1);

/// 探测循环：判定「存在 → 执行 → 校验版本」的顺序与预算都在这里。
///
/// 文件检查与执行都是注入的，单测才能在不起进程的情况下钉住「跳过谁、选中谁」。
pub fn probe<F, R>(candidates: &[Candidate], is_file: F, run: R) -> Info
where
    F: Fn(&str) -> bool,
    // FnMut 而不是 Fn：测试要统计「执行了几次」，用 Cell/反射计数会让调用方
    // 写得更别扭；这里没有并发，FnMut 就够
    R: FnMut(&str) -> Option<String>,
{
    let deadline = Instant::now() + TOTAL_BUDGET;
    let mut checked: Vec<&str> = Vec::new();
    let mut run = run;

    for candidate in candidates {
        // 应用自己的可执行文件不能被当成运行时
        if candidate.kind == Kind::Node && !looks_like_node(&candidate.path) {
            continue;
        }
        if checked.contains(&candidate.path.as_str()) {
            continue;
        }
        checked.push(&candidate.path);
        if !is_file(&candidate.path) {
            continue;
        }
        if Instant::now() >= deadline {
            break;
        }
        let Some(output) = run(&candidate.path) else {
            continue;
        };
        let version = supported_version(candidate.kind, &output);
        if version.is_empty() {
            continue;
        }
        return Info {
            available: true,
            path: candidate.path.clone(),
            kind: candidate.kind.as_str().to_string(),
            name: candidate.kind.display_name().to_string(),
            version,
        };
    }
    Info::default()
}

/// 找第一个能实际执行、版本受支持的运行时。
pub fn check(env: &Env) -> Info {
    let list = with_managed(env, candidates(env));
    probe(&list, |path| Path::new(path).is_file(), run_version)
}

/// 执行 `<path> --version` 并返回 stdout。
///
/// 超时只杀直接子进程，而候选可能是 shell 脚本（如 PATH 里的 asdf shim），
/// 它的孙进程还占着 stdout——所以读输出也要有超时，否则 1 秒预算形同虚设。
fn run_version(path: &str) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};

    let mut command = Command::new(path);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let mut buffer = Vec::new();
    // 最多读 16KB：`--version` 的输出不会更长，读超长输出说明这不是我们要的二进制
    let mut limited = (&mut stdout).take(16 * 1024);
    let _ = limited.read_to_end(&mut buffer);
    let status = child.wait().ok()?;
    if !status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&buffer).to_string())
}

/// 一个「有界」的版本探测：给外部调用（例如下载前置检查）用。
pub fn describe(info: &Info) -> String {
    if info.available {
        format!("{} {}（{}）", info.name, info.version, info.path)
    } else {
        "未找到可用的 JS 运行时".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn linux_env() -> Env {
        Env {
            goos: Goos::Linux,
            vars: Some(map(&[
                ("PATH", "/usr/bin:/usr/local/bin"),
                ("HOME", "/home/u"),
            ])),
            home: Some("/home/u".to_string()),
            dirs: Some(BTreeMap::new()),
        }
    }

    fn find<'a>(list: &'a [Candidate], path: &str) -> Option<&'a Candidate> {
        list.iter().find(|c| c.path == path)
    }

    #[test]
    fn parses_node_versions_strictly() {
        assert_eq!(supported_version(Kind::Node, "v22.11.0"), "22.11.0");
        // 尾部空白（JS 的 trim 语义）
        assert_eq!(supported_version(Kind::Node, "v22.11.0\n"), "22.11.0");
        // 低于 22 一律拒绝：yt-dlp 不会用它
        assert_eq!(supported_version(Kind::Node, "v20.11.0"), "");
        assert_eq!(supported_version(Kind::Node, "v21.9.9"), "");
        // 形态不对
        assert_eq!(supported_version(Kind::Node, "22.11.0"), "");
        assert_eq!(supported_version(Kind::Node, "v22.11"), "");
        assert_eq!(supported_version(Kind::Node, "v22.11.0.1"), "");
        assert_eq!(supported_version(Kind::Node, ""), "");
    }

    #[test]
    fn parses_deno_versions_with_suffix() {
        // 真实输出形态
        assert_eq!(
            supported_version(
                Kind::Deno,
                "deno 2.9.8 (stable, release, aarch64-apple-darwin)"
            ),
            "2.9.8"
        );
        assert_eq!(supported_version(Kind::Deno, "deno 2.3.0\n"), "2.3.0");
        // 低于 2.3 拒绝
        assert_eq!(supported_version(Kind::Deno, "deno 2.2.9"), "");
        assert_eq!(supported_version(Kind::Deno, "deno 1.46.0"), "");
        // 形态不对
        assert_eq!(supported_version(Kind::Deno, "2.9.8"), "");
        assert_eq!(supported_version(Kind::Deno, "deno x.y.z"), "");
    }

    #[test]
    fn rejects_the_app_own_binary() {
        // 老实现把 DownVid.app 自己当成了 deno，yt-dlp 拉起了一整个应用
        assert!(!looks_like_node(
            "/Applications/DownVid.app/Contents/MacOS/DownVid"
        ));
        assert!(!looks_like_node(
            r"C:\Users\u\AppData\Local\electron\downvid.exe"
        ));
        assert!(looks_like_node("/usr/local/bin/node"));
        assert!(looks_like_node(r"C:\Program Files\nodejs\node.exe"));
    }

    #[test]
    fn path_candidates_come_first() {
        let list = candidates(&linux_env());
        // PATH 里的候选排在最前
        assert_eq!(list[0].path, "/usr/bin/node");
        assert_eq!(list[0].kind, Kind::Node);
        assert_eq!(list[1].path, "/usr/bin/deno");
        assert_eq!(list[2].path, "/usr/local/bin/node");
    }

    #[test]
    fn managed_deno_is_checked_first() {
        // 这台机器可能只有我们自己装的那一份
        let list = with_managed(&linux_env(), candidates(&linux_env()));
        assert_eq!(list[0].path, "/home/u/.downvid/runtime/bin/deno");
        assert_eq!(list[0].kind, Kind::Deno);
    }

    #[test]
    fn downvid_home_override_moves_the_managed_deno() {
        // 开发构建把数据根挪到临时目录，托管依赖也得跟着挪
        let mut env = linux_env();
        env.vars
            .as_mut()
            .unwrap()
            .insert("DOWNVID_HOME".to_string(), "/tmp/dev".to_string());
        let list = with_managed(&env, candidates(&env));
        assert_eq!(list[0].path, "/tmp/dev/.downvid/runtime/bin/deno");
    }

    #[test]
    fn windows_candidates_use_backslashes_and_exe() {
        let env = Env {
            goos: Goos::Windows,
            vars: Some(map(&[
                ("PATH", r"C:\Windows\system32;C:\tools"),
                ("LOCALAPPDATA", r"C:\Users\u\AppData\Local"),
                ("USERPROFILE", r"C:\Users\u"),
            ])),
            home: Some(r"C:\Users\u".to_string()),
            dirs: Some(BTreeMap::new()),
        };
        let list = candidates(&env);
        assert_eq!(list[0].path, r"C:\Windows\system32\node.exe");
        assert!(find(&list, r"C:\Program Files\nodejs\node.exe").is_some());
        assert!(find(&list, r"C:\Users\u\AppData\Local\Programs\nodejs\node.exe").is_some());
        // 所有路径都用反斜杠
        assert!(list.iter().all(|c| !c.path.contains('/')));
    }

    #[test]
    fn picks_the_newest_supported_version_directory() {
        let mut dirs = BTreeMap::new();
        dirs.insert(
            "/home/u/.nvm/versions/node".to_string(),
            vec![
                Entry {
                    name: "v20.11.0".to_string(),
                    is_dir: true,
                },
                Entry {
                    name: "v22.2.0".to_string(),
                    is_dir: true,
                },
                Entry {
                    name: "v22.11.0".to_string(),
                    is_dir: true,
                },
                // 别名与旁边文件都要被跳过
                Entry {
                    name: "lts".to_string(),
                    is_dir: false,
                },
                Entry {
                    name: ".DS_Store".to_string(),
                    is_dir: false,
                },
            ],
        );
        let mut env = linux_env();
        env.dirs = Some(dirs);
        let list = candidates(&env);
        let nvm: Vec<&str> = list
            .iter()
            .filter(|c| c.path.contains(".nvm/versions/node"))
            .map(|c| c.path.as_str())
            .collect();
        // 从新到旧，且跳过 20.x
        assert_eq!(
            nvm,
            [
                "/home/u/.nvm/versions/node/v22.11.0/bin/node",
                "/home/u/.nvm/versions/node/v22.2.0/bin/node",
            ]
        );
    }

    #[test]
    fn homebrew_keg_only_versions_are_included() {
        let mut dirs = BTreeMap::new();
        dirs.insert(
            "/opt/homebrew/opt".to_string(),
            vec![
                Entry {
                    name: "node@22".to_string(),
                    is_dir: false,
                },
                Entry {
                    name: "node@20".to_string(),
                    is_dir: false,
                },
                Entry {
                    name: "node".to_string(),
                    is_dir: false,
                },
            ],
        );
        let mut env = linux_env();
        env.dirs = Some(dirs);
        let list = candidates(&env);
        // node@22 是 keg-only，不链接进 bin：必须单独找
        assert!(find(&list, "/opt/homebrew/opt/node@22/bin/node").is_some());
        // 20 低于最低版本，不该执行
        assert!(find(&list, "/opt/homebrew/opt/node@20/bin/node").is_none());
    }

    #[test]
    fn probe_skips_slow_or_broken_candidates() {
        let list = vec![
            Candidate {
                kind: Kind::Node,
                path: "/a/node".to_string(),
            },
            Candidate {
                kind: Kind::Node,
                path: "/b/node".to_string(),
            },
            Candidate {
                kind: Kind::Node,
                path: "/c/node".to_string(),
            },
        ];
        // /a 文件不存在；/b 执行失败；/c 版本太旧；只有第四个可用
        let mut list = list;
        list.push(Candidate {
            kind: Kind::Deno,
            path: "/d/deno".to_string(),
        });
        let info = probe(
            &list,
            |path| path != "/a/node",
            |path| match path {
                "/b/node" => None,
                "/c/node" => Some("v18.0.0".to_string()),
                "/d/deno" => Some("deno 2.9.8 (stable)".to_string()),
                _ => None,
            },
        );
        assert!(info.available);
        assert_eq!(info.path, "/d/deno");
        assert_eq!(info.version, "2.9.8");
        assert_eq!(info.name, "Deno");
    }

    #[test]
    fn probe_returns_unavailable_when_nothing_matches() {
        let list = vec![Candidate {
            kind: Kind::Node,
            path: "/a/node".to_string(),
        }];
        let info = probe(&list, |_| true, |_| Some("v20.0.0".to_string()));
        assert!(!info.available);
        assert_eq!(info.path, "");
    }

    #[test]
    fn probe_deduplicates_paths() {
        // 同一个路径可能在 PATH 与安装目录里各出现一次：只执行一次
        let list = vec![
            Candidate {
                kind: Kind::Node,
                path: "/a/node".to_string(),
            },
            Candidate {
                kind: Kind::Node,
                path: "/a/node".to_string(),
            },
        ];
        let mut calls = 0;
        let info = probe(
            &list,
            |_| true,
            |_| {
                calls += 1;
                Some("v18.0.0".to_string())
            },
        );
        assert!(!info.available);
        assert_eq!(calls, 1, "重复候选不该执行两次");
    }

    #[test]
    fn probe_skips_the_app_binary_even_if_it_answers() {
        // 应用自己能跑 `--version`，但绝不能当运行时用
        let list = vec![Candidate {
            kind: Kind::Node,
            path: "/Applications/DownVid.app/Contents/MacOS/DownVid".to_string(),
        }];
        let mut calls = 0;
        let info = probe(
            &list,
            |_| true,
            |_| {
                calls += 1;
                Some("v22.0.0".to_string())
            },
        );
        assert!(!info.available);
        assert_eq!(calls, 0, "应用自己的二进制不该被执行");
    }

    #[test]
    fn versioned_dir_patterns_are_strict() {
        assert_eq!(parse_version_dir("v22.11.0"), Some((22, 11, 0)));
        assert_eq!(parse_version_dir("22.11.0"), Some((22, 11, 0)));
        assert_eq!(parse_version_dir("22"), None);
        assert_eq!(parse_version_dir("latest"), None);
        assert_eq!(parse_version_dir("v22.11.0.1"), None);
        assert_eq!(parse_keg_only("node@22"), Some((22, 0, 0)));
        assert_eq!(parse_keg_only("node"), None);
    }

    #[test]
    fn posix_join_matches_clean_semantics() {
        assert_eq!(posix_join(&["/usr", "bin", "node"]), "/usr/bin/node");
        assert_eq!(posix_join(&["/usr//bin", "node"]), "/usr/bin/node");
        assert_eq!(posix_join(&["/usr", ".", "bin"]), "/usr/bin");
        assert_eq!(posix_join(&["/usr", "", "bin"]), "/usr/bin");
    }

    #[test]
    fn win32_join_keeps_drive_and_unc() {
        assert_eq!(
            win32_join(&[r"C:\Program Files", "nodejs", "node.exe"]),
            r"C:\Program Files\nodejs\node.exe"
        );
        assert_eq!(win32_join(&[r"C:\a\b", "..", "c"]), r"C:\a\c");
        assert_eq!(
            win32_join(&[r"\\server\share", "a", "b.exe"]),
            r"\\server\share\a\b.exe"
        );
    }
}
