//! 用户设置。
//!
//! 对应 `app/internal/settings`。
//!
//! # 这个模块最重要的约束：不能删也不能改字段
//!
//! 设置字段是**跨版本承诺**。删除或重命名字段属于 MAJOR 变更——老用户的设置会
//! 静默失效，表现为「升级后所有选项回到默认」，而且没有任何报错。所以：
//!
//!   * 字段名与 JSON 键（camelCase）与 Go 版逐字一致
//!   * 默认值与 `Defaults()` 一致
//!   * 只新增字段，读取时用默认值补齐
//!
//! 迁到 Rust 时这一点尤其危险：`serde` 的 `#[serde(default)]` 会让缺失字段静默
//! 变成默认值——看起来「兼容」，实际会把旧版本里没写过的字段当成默认值再写回去。
//! 这里刻意保留与 Go 相同的字段全集，靠 [`Settings::normalize`] 兜底。

use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use serde::{Deserialize, Serialize};

/// 依赖种类，与 `shared/acceleration.ts` 的 `DEP_KINDS` 一致。
pub const DEP_KINDS: [&str; 4] = ["yt-dlp", "ffmpeg", "ffprobe", "aria2"];

/// 加速设置。
///
/// `enabled` 用 `Option<bool>` 表达三态：TS 侧的语义是「只有显式 false 才关闭」。
/// `bool` 的零值是 false，直接用会让「未设置」被误判成「关闭」。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Acceleration {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max_connections: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub aria2_path: String,
}

fn is_zero(value: &i64) -> bool {
    *value == 0
}

impl Default for Acceleration {
    fn default() -> Self {
        Self {
            enabled: Some(true),
            max_connections: 8,
            aria2_path: String::new(),
        }
    }
}

/// 全部用户设置。字段顺序与 Go 结构体一致——JSON 落盘按声明顺序输出，
/// 顺序变了会让 diff 变得难读。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub download_dir: String,
    #[serde(default)]
    pub filename_template: String,
    #[serde(default)]
    pub preferred_quality: String,
    #[serde(default)]
    pub cookie_mode: String,
    #[serde(default)]
    pub cookies_file: String,
    #[serde(default)]
    pub proxy: String,
    #[serde(default)]
    pub acceleration: Acceleration,
    #[serde(default)]
    pub dep_paths: BTreeMap<String, String>,
    #[serde(default)]
    pub auto_check_update: bool,
    #[serde(default)]
    pub auto_download_update: bool,
    #[serde(default)]
    pub dep_mirror: String,
    #[serde(default)]
    pub update_source: String,
    #[serde(default)]
    pub language: String,
    /// 让**解析与下载**不走上面那个代理。
    ///
    /// 为什么要它：开着 TUN/透明代理的机器上，再给 yt-dlp 传 `--proxy` 等于双重
    /// 代理——实测同一条 YouTube 视频，有代理时解析多花 1.6 秒、速度波动到
    /// 0.7 MB/s，而不传反而稳定在 6.8 MB/s。
    #[serde(default, skip_serializing_if = "is_false")]
    pub bypass_proxy: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl Default for Settings {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Settings {
    /// 默认设置。与 TS 的 `DEFAULT_SETTINGS` 逐字一致，改这里等于改所有新用户的
    /// 初始体验。
    pub fn defaults() -> Self {
        Self {
            download_dir: String::new(),
            filename_template: "%(title)s.%(ext)s".to_string(),
            preferred_quality: "best".to_string(),
            cookie_mode: "auto".to_string(),
            cookies_file: String::new(),
            proxy: String::new(),
            acceleration: Acceleration::default(),
            dep_paths: BTreeMap::new(),
            // 默认开：不检查更新会让用户长期停在旧版本
            auto_check_update: true,
            // 默认关：移动网络/计费流量下更友好
            auto_download_update: false,
            dep_mirror: "auto".to_string(),
            update_source: "github".to_string(),
            language: "auto".to_string(),
            bypass_proxy: false,
        }
    }

    /// 清洗一份可能被改坏的设置。
    ///
    /// 存档数据可能来自旧版本、被手工改过、或是别的程序写的。每一项都要么落到
    /// 合法值，要么回退默认——**绝不能原样透传**：「一个非法值」的后果往往是
    /// 功能静默不生效（比如 `updateSource: "github "`）。
    pub fn normalize(self) -> Self {
        let def = Self::defaults();
        let mut out = self;

        // 空模板会让文件名变成 "@/path/.mp4"，必须回退；其余字符串字段空串合法
        if out.filename_template.trim().is_empty() {
            out.filename_template = def.filename_template.clone();
        }
        if out.preferred_quality.trim().is_empty() {
            out.preferred_quality = def.preferred_quality.clone();
        }

        if out.cookie_mode != "auto" && out.cookie_mode != "manual" {
            out.cookie_mode = def.cookie_mode.clone();
        }

        out.dep_paths = normalize_dep_paths(out.dep_paths);
        out.acceleration = normalize_acceleration(out.acceleration);

        // 回退成「一个源都不试」会让更新永久失灵，而用户看不出原因
        if !known_update_source(&out.update_source) {
            out.update_source = def.update_source.clone();
        }
        if !known_dep_mirror(&out.dep_mirror) {
            out.dep_mirror = def.dep_mirror.clone();
        }
        if out.language != "auto" && out.language != "zh-CN" && out.language != "en-US" {
            out.language = def.language.clone();
        }
        out
    }
}

/// 只保留已知种类的**非空字符串**。
///
/// 存档里可能是数组、字符串、null。早先只判断「是对象」，于是 `[]` 会被当成
/// 合法值留下，后续按对象使用取不到任何路径——表现为「手动填的路径没生效」且无报错。
fn normalize_dep_paths(raw: BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for kind in DEP_KINDS {
        if let Some(value) = raw.get(kind) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                out.insert(kind.to_string(), trimmed.to_string());
            }
        }
    }
    out
}

/// 复刻 `shared/acceleration.ts` 的 `normalizeAcceleration`。
///
/// 规则：enabled 只有显式 false 才算关闭；maxConnections 非正数取默认 8，
/// 超过 16 截到 16（clamp 而不是拒绝——用户手填 100 时给 16 比给 1 更符合意图）。
fn normalize_acceleration(raw: Acceleration) -> Acceleration {
    let mut out = Acceleration {
        enabled: Some(raw.enabled.unwrap_or(true)),
        max_connections: 8,
        aria2_path: raw.aria2_path.trim().to_string(),
    };
    if raw.max_connections > 0 {
        out.max_connections = raw.max_connections.min(16);
    }
    out
}

/// 必须与 `shared/update-sources.ts` 的 `UPDATE_SOURCE_IDS` 一致。
///
/// 更新源现在只支持 GitHub；旧存档里的 auto / cnb / gitee 等值
/// 在 normalize 时回退默认 `github`。
fn known_update_source(value: &str) -> bool {
    value == "github"
}

/// 必须与 `shared/acceleration.ts` 的 `DEP_MIRROR_IDS` 一致。
///
/// 这里写 `gitee` 是历史错误：真实的镜像表用的是 `ghproxy-net`，选它会被判非法，
/// 依赖下载永远走 auto。
fn known_dep_mirror(value: &str) -> bool {
    matches!(
        value,
        "auto" | "direct" | "ghproxy" | "ghproxy-net" | "ghfast"
    )
}

/// 设置文件损坏。
#[derive(Debug)]
pub struct Corrupt {
    /// 备份文件的位置，调用方可以提示用户「原文件还在」。
    pub backup: PathBuf,
    pub detail: String,
}

impl fmt::Display for Corrupt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "设置文件损坏（已备份到 {}）：{}",
            self.backup.display(),
            self.detail
        )
    }
}

impl std::error::Error for Corrupt {}

/// 读取设置失败的原因。
#[derive(Debug)]
pub enum LoadError {
    /// 文件损坏，且我们留了备份。调用方应提示用户而不是静默用默认值。
    Corrupt(Corrupt),
    /// 其它 I/O 失败（权限、磁盘）。
    Io(io::Error),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Corrupt(err) => write!(f, "{err}"),
            Self::Io(err) => write!(f, "读取设置失败：{err}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// 负责读写设置文件。
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    cache: Mutex<Option<Settings>>,
}

impl Store {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            cache: Mutex::new(None),
        }
    }

    /// 设置文件路径（排障时用）。
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 读取设置。文件不存在时返回默认值（不创建文件，等用户真的改了才写）。
    ///
    /// 损坏时**不是**静默返回默认值：留一份 `.corrupt` 备份并返回可识别的错误，
    /// 让调用方能提示用户。
    pub fn load(&self) -> Result<Settings, LoadError> {
        let raw = match std::fs::read(&self.path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                let def = Settings::defaults();
                self.remember(def.clone());
                return Ok(def);
            }
            Err(err) => return Err(LoadError::Io(err)),
        };

        match serde_json::from_slice::<Settings>(&raw) {
            Ok(parsed) => {
                let out = parsed.normalize();
                self.remember(out.clone());
                Ok(out)
            }
            Err(err) => {
                // 留备份：设置文件里可能有用户手填的路径、代理地址，直接丢掉可惜
                let backup = self.corrupt_backup_path();
                let _ = std::fs::write(&backup, &raw);
                Err(LoadError::Corrupt(Corrupt {
                    backup,
                    detail: err.to_string(),
                }))
            }
        }
    }

    fn corrupt_backup_path(&self) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(".corrupt");
        PathBuf::from(name)
    }

    fn remember(&self, value: Settings) {
        if let Ok(mut cache) = self.cache.lock() {
            *cache = Some(value);
        }
    }

    /// 原子写入设置。
    ///
    /// 「临时文件 + rename」：写到一半崩溃会让设置文件变半截 JSON，下次读取解析
    /// 失败 → 用户所有设置回到默认。
    pub fn save(&self, next: Settings) -> io::Result<()> {
        let clean = next.normalize();

        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let data = serde_json::to_vec_pretty(&clean)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        let tmp = temp_path(parent);

        {
            use std::io::Write;
            let mut file = std::fs::File::create(&tmp)?;
            // Sync 再 rename：否则内容可能还在 page cache，断电即丢
            let result = file.write_all(&data).and_then(|_| file.sync_all());
            if let Err(err) = result {
                drop(file);
                let _ = std::fs::remove_file(&tmp);
                return Err(err);
            }
        }

        if let Err(err) = std::fs::rename(&tmp, &self.path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(err);
        }

        self.remember(clean);
        Ok(())
    }

    /// 合并写入：只改传入的字段，其余保持不变。
    ///
    /// **这是唯一的写入入口**。整体覆盖会把别的组件写的字段抹掉——历史事故：
    /// 在设置面板点一次「保存」，`depPaths` 就没了。
    pub fn update<F>(&self, patch: F) -> io::Result<Settings>
    where
        F: FnOnce(&mut Settings),
    {
        let cached = self.cache.lock().ok().and_then(|cache| cache.clone());
        let mut current = match cached {
            Some(value) => value,
            None => match self.load() {
                Ok(value) => value,
                // 损坏时在默认值上打补丁：用户还能改回可用状态
                Err(LoadError::Corrupt(_)) => Settings::defaults(),
                Err(LoadError::Io(err)) => return Err(err),
            },
        };
        patch(&mut current);
        self.save(current.clone())?;
        Ok(current)
    }
}

/// 与 Go 的 `os.CreateTemp(dir, ".settings-*.tmp")` 等价：同一目录，进程内唯一。
fn temp_path(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".settings-{}-{seq}.tmp", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "downvid-settings-{}-{}-{tag}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_match_the_go_side() {
        let def = Settings::defaults();
        assert_eq!(def.filename_template, "%(title)s.%(ext)s");
        assert_eq!(def.preferred_quality, "best");
        assert_eq!(def.cookie_mode, "auto");
        assert_eq!(def.acceleration.enabled, Some(true));
        assert_eq!(def.acceleration.max_connections, 8);
        assert!(def.auto_check_update);
        assert!(!def.auto_download_update);
        assert_eq!(def.dep_mirror, "auto");
        assert_eq!(def.update_source, "github");
        assert_eq!(def.language, "auto");
        assert!(!def.bypass_proxy);
    }

    #[test]
    fn writes_the_same_json_shape_as_go() {
        // 字段名是跨版本承诺：写成 snake_case 会让老客户端读不到设置
        let json = serde_json::to_string(&Settings::defaults()).unwrap();
        for key in [
            "\"downloadDir\"",
            "\"filenameTemplate\"",
            "\"preferredQuality\"",
            "\"cookieMode\"",
            "\"cookiesFile\"",
            "\"acceleration\"",
            "\"maxConnections\"",
            "\"depPaths\"",
            "\"autoCheckUpdate\"",
            "\"autoDownloadUpdate\"",
            "\"depMirror\"",
            "\"updateSource\"",
            "\"language\"",
        ] {
            assert!(json.contains(key), "缺少 {key}：{json}");
        }
        // 默认值下 bypassProxy 为 false，与 Go 的 omitempty 一致
        assert!(!json.contains("bypassProxy"));
    }

    #[test]
    fn normalize_rejects_illegal_values() {
        let broken = Settings {
            filename_template: "   ".to_string(),
            preferred_quality: String::new(),
            cookie_mode: "sometimes".to_string(),
            update_source: "github ".to_string(),
            dep_mirror: "gitee".to_string(),
            language: "fr-FR".to_string(),
            ..Settings::defaults()
        };
        let fixed = broken.normalize();
        assert_eq!(fixed.filename_template, "%(title)s.%(ext)s");
        assert_eq!(fixed.preferred_quality, "best");
        assert_eq!(fixed.cookie_mode, "auto");
        // 尾随空格必须被判非法：统一回退 github
        assert_eq!(fixed.update_source, "github");
        assert_eq!(fixed.dep_mirror, "auto");
        assert_eq!(fixed.language, "auto");
    }

    #[test]
    fn normalize_keeps_legal_values() {
        let ok = Settings {
            cookie_mode: "manual".to_string(),
            update_source: "github".to_string(),
            dep_mirror: "ghproxy-net".to_string(),
            language: "zh-CN".to_string(),
            ..Settings::defaults()
        };
        assert_eq!(ok.clone().normalize(), ok);
    }

    #[test]
    fn acceleration_is_clamped_not_rejected() {
        let high = Acceleration {
            enabled: Some(false),
            max_connections: 100,
            aria2_path: "  /opt/aria2c  ".to_string(),
        };
        let fixed = normalize_acceleration(high);
        assert_eq!(fixed.max_connections, 16);
        assert_eq!(fixed.enabled, Some(false));
        assert_eq!(fixed.aria2_path, "/opt/aria2c");

        let zero = Acceleration {
            enabled: None,
            max_connections: 0,
            aria2_path: String::new(),
        };
        let fixed = normalize_acceleration(zero);
        assert_eq!(fixed.max_connections, 8);
        // 未设置 = 默认开启（不是关闭）
        assert_eq!(fixed.enabled, Some(true));
    }

    #[test]
    fn dep_paths_keep_only_known_non_empty_entries() {
        let mut raw = BTreeMap::new();
        raw.insert("yt-dlp".to_string(), "  /opt/yt-dlp  ".to_string());
        raw.insert("ffmpeg".to_string(), "   ".to_string());
        raw.insert("unknown".to_string(), "/opt/unknown".to_string());
        let fixed = normalize_dep_paths(raw);
        assert_eq!(fixed.len(), 1);
        assert_eq!(fixed.get("yt-dlp").map(String::as_str), Some("/opt/yt-dlp"));
    }

    #[test]
    fn load_missing_file_returns_defaults_without_creating_it() {
        let dir = temp_dir("missing");
        let store = Store::new(dir.join("settings.json"));
        let loaded = store.load().unwrap();
        assert_eq!(loaded, Settings::defaults());
        assert!(!dir.join("settings.json").exists(), "首次启动不该写文件");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn save_then_load_roundtrips() {
        let dir = temp_dir("roundtrip");
        let store = Store::new(dir.join("settings.json"));
        let mut next = Settings::defaults();
        next.download_dir = "/Users/u/Videos".to_string();
        next.update_source = "github".to_string();
        next.bypass_proxy = true;
        store.save(next.clone()).unwrap();

        let loaded = Store::new(dir.join("settings.json")).load().unwrap();
        assert_eq!(loaded, next);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_reported() {
        let dir = temp_dir("corrupt");
        let path = dir.join("settings.json");
        std::fs::write(&path, b"{ not json").unwrap();

        let store = Store::new(&path);
        match store.load() {
            Err(LoadError::Corrupt(err)) => {
                assert!(err.backup.exists(), "必须留备份");
                assert_eq!(std::fs::read(&err.backup).unwrap(), b"{ not json");
            }
            other => panic!("应报告损坏，实际 {other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn update_preserves_untouched_fields() {
        // 历史事故：设置面板保存一次，depPaths 就没了
        let dir = temp_dir("update");
        let store = Store::new(dir.join("settings.json"));
        let mut initial = Settings::defaults();
        initial
            .dep_paths
            .insert("yt-dlp".to_string(), "/opt/yt-dlp".to_string());
        store.save(initial).unwrap();

        let updated = store
            .update(|s| {
                s.language = "en-US".to_string();
            })
            .unwrap();
        assert_eq!(updated.language, "en-US");
        assert_eq!(
            updated.dep_paths.get("yt-dlp").map(String::as_str),
            Some("/opt/yt-dlp"),
            "没被 patch 的字段必须保留"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn save_is_atomic_no_temp_files_left() {
        let dir = temp_dir("atomic");
        let store = Store::new(dir.join("settings.json"));
        store.save(Settings::defaults()).unwrap();
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "残留临时文件：{leftovers:?}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
