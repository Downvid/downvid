//! DownVid 在磁盘上的位置。
//!
//! 对应 `app/internal/appdir`。桌面壳与 CLI 必须看到同一份数据：`~/.downvid`
//! 放运行依赖与历史，系统 userData 放设置、Cookie 与解析缓存。路径规则只留这里
//! 一份，两边各自拼路径迟早会出现「GUI 装好的 yt-dlp，CLI 找不到」。
//!
//! # 为什么把环境变量做成参数
//!
//! 原实现直接读 `os.Getenv` / `runtime.GOOS`，所以「Windows 分支」只能在 Windows
//! 上验证。这里把环境快照抽成 [`Env`]：三个平台的路径规则在任意机器上都能测，
//! 而 [`Env::from_process`] 负责真正读环境。行为与 Go 版逐字一致。

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// 目标平台。与 Go 的 `runtime.GOOS` 三分法一致（其余都是 Other）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Os {
    Darwin,
    Windows,
    /// 默认值：测试里不显式指定平台时按 Linux 处理。
    #[default]
    Other,
}

impl Os {
    /// 当前编译目标的平台。
    pub fn current() -> Self {
        match std::env::consts::OS {
            "macos" => Self::Darwin,
            "windows" => Self::Windows,
            _ => Self::Other,
        }
    }
}

/// 一次环境快照。
///
/// 字段都是 `Option<OsString>` 而不是 `String`：路径在 Windows 上不保证是合法
/// UTF-8，用 `String` 会在中文用户名下直接 panic 或回退到错误的目录。
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub os: Os,
    /// 等价于 Go 的 `os.UserHomeDir()`：Unix 是 `HOME`，Windows 是 `USERPROFILE`。
    pub home: Option<OsString>,
    /// Windows 的 `%APPDATA%`。
    pub app_data: Option<OsString>,
    /// `XDG_CONFIG_HOME`（仅 Linux/BSD 生效）。
    pub xdg_config_home: Option<OsString>,
    /// `DOWNVID_HOME`：开发/测试时把整个数据根挪到临时目录。
    pub downvid_home: Option<OsString>,
    /// 等价于 `os.TempDir()`。
    pub temp: PathBuf,
}

impl Env {
    /// 读取当前进程的真实环境。
    pub fn from_process() -> Self {
        let os = Os::current();
        let home = match os {
            Os::Windows => non_empty(std::env::var_os("USERPROFILE")),
            _ => non_empty(std::env::var_os("HOME")),
        };
        Self {
            os,
            home,
            app_data: non_empty(std::env::var_os("APPDATA")),
            xdg_config_home: non_empty(std::env::var_os("XDG_CONFIG_HOME")),
            downvid_home: non_empty(std::env::var_os("DOWNVID_HOME")),
            temp: std::env::temp_dir(),
        }
    }

    /// 用户目录；不可用时退化成 `.`，与 Go 版一致。
    fn home_dir(&self) -> PathBuf {
        match &self.home {
            Some(home) if !home.is_empty() => PathBuf::from(home),
            _ => PathBuf::from("."),
        }
    }

    fn override_root(&self) -> Option<PathBuf> {
        self.downvid_home
            .as_ref()
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
    }

    /// DownVid 自己的数据根：`~/.downvid`，三端统一。
    ///
    /// 运行依赖（yt-dlp / ffmpeg / 边车本体）都落在这里：系统数据目录在三个平台上
    /// 各不相同，跨平台排障时「依赖到底装哪了」全靠猜。
    pub fn home(&self) -> PathBuf {
        if let Some(root) = self.override_root() {
            return root.join(".downvid");
        }
        clean_join(&self.home_dir(), &[".downvid"])
    }

    /// 复刻 Electron `app.getPath('userData')` 的位置。
    ///
    /// 必须与旧版本一致，否则用户升级后历史、Cookie、托管依赖全部「消失」。
    pub fn user_data(&self) -> PathBuf {
        if let Some(root) = self.override_root() {
            return root.join("userData");
        }
        const APP_NAME: &str = "downvid";
        match self.os {
            Os::Darwin => self
                .home_dir()
                .join("Library")
                .join("Application Support")
                .join(APP_NAME),
            Os::Windows => match &self.app_data {
                Some(dir) if !dir.is_empty() => PathBuf::from(dir).join(APP_NAME),
                _ => self
                    .home_dir()
                    .join("AppData")
                    .join("Roaming")
                    .join(APP_NAME),
            },
            Os::Other => match &self.xdg_config_home {
                Some(dir) if !dir.is_empty() => PathBuf::from(dir).join(APP_NAME),
                _ => self.home_dir().join(".config").join(APP_NAME),
            },
        }
    }

    /// 默认下载目录。用户目录不可用时**不要**写进启动目录（它可能是源码仓库）。
    pub fn downloads_dir(&self) -> PathBuf {
        match &self.home {
            Some(home) if !home.is_empty() => PathBuf::from(home).join("Downloads"),
            _ => self.temp.join("DownVid").join("Downloads"),
        }
    }

    /// `settings.json` 的位置。
    pub fn settings_path(&self, user_data: &Path) -> PathBuf {
        user_data.join("settings.json")
    }

    /// 解析出的原始 info JSON 的落盘目录。
    pub fn parse_cache_dir(&self, user_data: &Path) -> PathBuf {
        user_data.join("parse-cache")
    }

    /// 下载历史的位置：`~/.downvid/download-history.json`。
    ///
    /// 旧版本把它放在系统数据目录，**升级时必须搬**，否则用户的历史「凭空消失」。
    pub fn history_path(&self, user_data: Option<&Path>) -> PathBuf {
        let target = self.home().join("download-history.json");
        if let Some(dir) = user_data {
            migrate_file(&dir.join("download-history.json"), &target);
        }
        target
    }

    /// 依赖托管目录（`~/.downvid/runtime/bin`），顺带把旧位置搬过来。
    pub fn managed_bin_dir(&self, user_data: Option<&Path>) -> PathBuf {
        let fixed = self.home().join("runtime").join("bin");
        if let Some(dir) = user_data {
            migrate_tree(&dir.join("runtime").join("bin"), &fixed);
        }
        fixed
    }
}

/// 等价于 Go 的 `filepath.Join`：`base` 是 `.` 时不产生 `./` 前缀。
///
/// `PathBuf::push` 不做这件事，`Path::new(".").join(".downvid")` 会得到
/// `./.downvid`。测试断言和日志里两个写法都能用，但落盘路径带 `./` 会让
/// 「依赖装哪了」这类排障时多一层困惑。
fn clean_join(base: &Path, parts: &[&str]) -> PathBuf {
    let mut out = if base == Path::new(".") {
        PathBuf::new()
    } else {
        base.to_path_buf()
    };
    for part in parts {
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn non_empty(value: Option<OsString>) -> Option<OsString> {
    value.filter(|v| !v.is_empty())
}

/// 设置里的 kind → 可执行文件名。注意 aria2 的键是 `aria2`，二进制却叫 `aria2c`。
pub fn tool_name(kind: &str) -> &str {
    match kind {
        "yt-dlp" => "yt-dlp",
        "ffmpeg" => "ffmpeg",
        "ffprobe" => "ffprobe",
        "aria2" => "aria2c",
        other => other,
    }
}

/// 按「设置里的手动路径 → `~/.downvid/runtime/bin` → PATH」找依赖。
///
/// GUI 走边车探测（能读版本、判过期）；CLI 只需要一个可执行的路径，
/// 这条顺序与托管目录的约定一致即可。
pub fn find_tool(
    env: &Env,
    kind: &str,
    manual: &std::collections::BTreeMap<String, String>,
) -> Option<PathBuf> {
    if let Some(path) = manual.get(kind).map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let candidate = PathBuf::from(path);
        if is_executable(env.os, &candidate) {
            return Some(candidate);
        }
    }

    let name = tool_name(kind);
    let managed = if env.os == Os::Windows {
        format!("{name}.exe")
    } else {
        name.to_string()
    };
    let candidate = env.home().join("runtime").join("bin").join(managed);
    if is_executable(env.os, &candidate) {
        return Some(candidate);
    }

    look_path(env.os, name)
}

/// Windows 上只要求是普通文件（没有 Unix 的可执行位）。
fn is_executable(os: Os, path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if os == Os::Windows {
        return true;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// 在 `PATH` 里找一个可执行文件。
fn look_path(os: Os, name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let sep = if os == Os::Windows { ';' } else { ':' };
    let mut names = vec![name.to_string()];
    if os == Os::Windows && !name.to_ascii_lowercase().ends_with(".exe") {
        // Go 的 exec.LookPath 在 Windows 上会补扩展名
        names.push(format!("{name}.exe"));
    }
    for dir in std::env::split_paths(&path_var) {
        for candidate_name in &names {
            let full = dir.join(candidate_name);
            let _ = sep;
            if is_executable(os, &full) {
                return Some(full);
            }
        }
    }
    None
}

/// 把 `src_dir` 里的每一项搬到 `dst_dir`，**不覆盖**目标已有的同名项。
///
/// 早先的实现只在 `dst_dir` 不存在时才整体搬：用户手动建过空目录、或上次搬家
/// 中途失败留下半个目录后，旧目录里的 yt-dlp/ffmpeg 会一直躺着，而探测只看新
/// 目录——用户看到依赖「消失」、白重下 80MB。所以这里按项逐搬。
pub fn migrate_tree(src_dir: &Path, dst_dir: &Path) {
    if src_dir == dst_dir {
        return;
    }
    let Ok(entries) = std::fs::read_dir(src_dir) else {
        return;
    };
    let entries: Vec<_> = entries.filter_map(Result::ok).collect();
    if entries.is_empty() {
        return;
    }
    if std::fs::create_dir_all(dst_dir).is_err() {
        return;
    }
    for entry in entries {
        let src = entry.path();
        let dst = dst_dir.join(entry.file_name());
        // 目标已有同名项：以它为准，源保留在原地（宁可多留一份，也不覆盖用户的东西）
        if dst.symlink_metadata().is_ok() {
            continue;
        }
        move_path(&src, &dst);
    }
    // 只剩空目录时删掉，免得旧路径继续存在误导排查；非空则保留
    let _ = std::fs::remove_dir(src_dir);
}

/// 把旧位置的历史文件搬到新位置，同样不覆盖。
pub fn migrate_file(src: &Path, dst: &Path) {
    if src == dst {
        return;
    }
    // 新位置已经有文件 → 以新为准，绝不用旧文件覆盖
    if dst.metadata().is_ok() {
        return;
    }
    if src.metadata().is_err() {
        return;
    }
    if let Some(parent) = dst.parent() {
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
    }
    move_path(src, dst);
}

/// 先试 rename；跨设备（EXDEV）时退回复制 + 删除。
fn move_path(src: &Path, dst: &Path) {
    if std::fs::rename(src, dst).is_ok() {
        return;
    }
    if copy_path(src, dst).is_err() {
        return;
    }
    let _ = std::fs::remove_dir_all(src);
}

/// 复制普通文件并保留权限位。
fn copy_path(src: &Path, dst: &Path) -> io::Result<()> {
    let meta = std::fs::metadata(src)?;
    if !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "不是普通文件"));
    }
    std::fs::copy(src, dst)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            dst,
            std::fs::Permissions::from_mode(meta.permissions().mode()),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_linux(home: &str) -> Env {
        Env {
            os: Os::Other,
            home: Some(OsString::from(home)),
            temp: PathBuf::from("/tmp"),
            ..Env::default()
        }
    }

    #[test]
    fn home_is_dot_downvid_on_every_platform() {
        assert_eq!(
            env_linux("/home/u").home(),
            PathBuf::from("/home/u/.downvid")
        );
        let mac = Env {
            os: Os::Darwin,
            home: Some(OsString::from("/Users/u")),
            ..Env::default()
        };
        assert_eq!(mac.home(), PathBuf::from("/Users/u/.downvid"));
    }

    #[test]
    fn user_data_matches_electron_layout() {
        let mac = Env {
            os: Os::Darwin,
            home: Some(OsString::from("/Users/u")),
            ..Env::default()
        };
        assert_eq!(
            mac.user_data(),
            PathBuf::from("/Users/u/Library/Application Support/downvid")
        );

        let win = Env {
            os: Os::Windows,
            home: Some(OsString::from(r"C:\Users\u")),
            app_data: Some(OsString::from(r"C:\Users\u\AppData\Roaming")),
            ..Env::default()
        };
        assert_eq!(
            win.user_data(),
            PathBuf::from(r"C:\Users\u\AppData\Roaming").join("downvid")
        );

        // XDG 优先于 ~/.config
        let xdg = Env {
            os: Os::Other,
            home: Some(OsString::from("/home/u")),
            xdg_config_home: Some(OsString::from("/home/u/.xdg")),
            ..Env::default()
        };
        assert_eq!(xdg.user_data(), PathBuf::from("/home/u/.xdg/downvid"));

        let plain = env_linux("/home/u");
        assert_eq!(plain.user_data(), PathBuf::from("/home/u/.config/downvid"));
    }

    #[test]
    fn downvid_home_override_wins() {
        // 覆盖时 userData 也要跟着走：开发时数据不能混进真实用户目录
        let env = Env {
            os: Os::Darwin,
            home: Some(OsString::from("/Users/u")),
            downvid_home: Some(OsString::from("/tmp/dev")),
            ..Env::default()
        };
        assert_eq!(env.home(), PathBuf::from("/tmp/dev/.downvid"));
        assert_eq!(env.user_data(), PathBuf::from("/tmp/dev/userData"));
    }

    #[test]
    fn empty_override_is_ignored() {
        // Go 用 TrimSpace 判空；空串等于没设，不能把数据根变成相对路径
        let env = Env {
            os: Os::Other,
            home: Some(OsString::from("/home/u")),
            downvid_home: Some(OsString::new()),
            ..Env::default()
        };
        assert_eq!(env.home(), PathBuf::from("/home/u/.downvid"));
    }

    #[test]
    fn missing_home_falls_back_to_relative_dot() {
        // 与 Go 一致：home="." 时 Join(".", ".downvid") 得到 ".downvid"
        let env = Env {
            os: Os::Other,
            temp: PathBuf::from("/tmp"),
            ..Env::default()
        };
        assert_eq!(env.home(), PathBuf::from(".downvid"));
        assert_eq!(
            env.downloads_dir(),
            PathBuf::from("/tmp").join("DownVid").join("Downloads")
        );
    }

    #[test]
    fn derives_settings_and_cache_paths() {
        let env = env_linux("/home/u");
        let user_data = env.user_data();
        assert_eq!(
            env.settings_path(&user_data),
            PathBuf::from("/home/u/.config/downvid/settings.json")
        );
        assert_eq!(
            env.parse_cache_dir(&user_data),
            PathBuf::from("/home/u/.config/downvid/parse-cache")
        );
        assert_eq!(
            env.history_path(Some(&user_data)),
            PathBuf::from("/home/u/.downvid/download-history.json")
        );
    }

    #[test]
    fn aria2_maps_to_aria2c_binary() {
        assert_eq!(tool_name("aria2"), "aria2c");
        assert_eq!(tool_name("yt-dlp"), "yt-dlp");
        // 未知 kind 原样使用，方便以后加工具时不改这里
        assert_eq!(tool_name("ffprobe"), "ffprobe");
    }
}
