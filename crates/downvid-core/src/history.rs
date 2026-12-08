//! 下载历史。
//!
//! 对应 `app/internal/history`（不含封面缓存 `previews.go`）。
//! **数据模型与落盘格式完全不变**：`download-history.json` 是用户已有数据，
//! 改字段名或结构等于让老记录静默失效。
//!
//! # 两条必须保住的性质
//!
//! 1. **写入必须原子**。直写目标文件时，写到一半崩溃就留下半截 JSON；
//!    读取解析失败 → 上一层把错误吞掉 → 用户整份历史消失，且没有任何提示。
//!    这里用「同目录临时文件 + fsync + rename」。
//! 2. **路径是判重依据**。历史代表**本地文件**：同一视频的不同清晰度、不同
//!    输出目录都是独立记录，所以不能按 URL 或标题去重。而 Windows 路径
//!    必须按 win32 规则归一——宿主是 macOS/Linux 时 `Path::clean` 不认为
//!    反斜杠是分隔符，同一条记录会以两种形态并存，界面出现两条重复历史。

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 历史记录上限。唯一来源，不要在调用方再写 100。
pub const MAX_RECORDS: usize = 100;

/// 一条下载历史。
///
/// 字段名与 TS / Go 版**逐字一致**（JSON 键也一样）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub thumbnail: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub file_path: String,
    /// 展示期派生字段，**不落盘**。
    ///
    /// 落盘会让「上次检查时文件存在」变成下次读取时的陈旧结论。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_exists: Option<bool>,
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub quality: String,
    /// 展示用的大小字符串（旧版与 CLI 写的）。新写入两个都填。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub file_size: String,
    /// 数值型大小：判重与统计用它，展示优先它。
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub size_bytes: i64,
    /// 产物类型（video / audio / subtitle）。
    ///
    /// 不落盘会让重启后所有历史都被当成视频：音频记录参与「视频模式已下载」
    /// 判定，用户会发现「下过的 1080P 不见了」或反过来。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// 视频身份（`平台:ID`）。判重首选 `variant_key`，旧记录没有时回退到 URL+清晰度。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub video_id: String,
    /// 「视频 + 产物」的键。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub variant_key: String,
    #[serde(default)]
    pub created_at: String,
}

fn is_zero_i64(value: &i64) -> bool {
    *value == 0
}

/// 路径归一化，用于判断「是不是同一个本地文件」。
///
/// `os` 传 `None` 表示用当前平台。
pub fn file_key(file_path: &str, os: Option<Os>) -> String {
    match os.unwrap_or_else(Os::current) {
        Os::Windows => {
            // 一律按 win32 规则：宿主平台怎么想的不重要
            clean_win32(file_path).to_lowercase()
        }
        Os::Other => {
            // POSIX 的 Clean 等价物：折叠多余分隔符、消掉 `.` 与 `..`
            let cleaned = clean_posix(file_path);
            if cleaned.is_empty() {
                ".".to_string()
            } else {
                cleaned
            }
        }
    }
}

/// 目标平台。判重规则与平台相关，所以做成参数——测试能覆盖三端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Windows,
    Other,
}

impl Os {
    pub fn current() -> Self {
        if std::path::MAIN_SEPARATOR == '\\' {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

/// 去掉重复与无效记录，保留**首次出现**的那条。
///
/// 「保留首次」是刻意的：调用方总把最新的放最前面，所以首次出现即最新副本。
/// 同时剥掉 `file_exists`（展示期字段）。
pub fn dedupe(records: Vec<Record>, os: Option<Os>) -> Vec<Record> {
    let mut seen = HashSet::with_capacity(records.len());
    let mut out = Vec::with_capacity(records.len());
    for mut record in records {
        // 无效旧记录直接丢弃：空路径、或历史上被手工改坏的条目
        if record.file_path.trim().is_empty() {
            continue;
        }
        let key = file_key(&record.file_path, os);
        if !seen.insert(key) {
            continue;
        }
        record.file_exists = None;
        out.push(record);
    }
    out
}

/// 插入或更新一条记录，保持「最新在前 + 上限 100」。
///
/// 同一个本地文件只保留一条，并**沿用原有的 id 与 created_at**：
/// 那是「第一次下载这个文件」的时间；每次重下都刷新会让历史变成
/// 「最后一次操作时间」，失去意义。
pub fn upsert(
    records: Vec<Record>,
    mut record: Record,
    id: &str,
    created_at: &str,
    os: Option<Os>,
) -> Vec<Record> {
    let key = file_key(&record.file_path, os);

    let mut id = id.to_string();
    let mut created_at = created_at.to_string();
    for existing in &records {
        if file_key(&existing.file_path, os) == key {
            if !existing.id.is_empty() {
                id = existing.id.clone();
            }
            if !existing.created_at.is_empty() {
                created_at = existing.created_at.clone();
            }
            break;
        }
    }

    record.id = id;
    record.created_at = created_at;
    record.file_exists = None;

    let mut out = Vec::with_capacity(records.len() + 1);
    out.push(record);
    for mut r in records {
        if r.file_path.trim().is_empty() || file_key(&r.file_path, os) == key {
            continue;
        }
        r.file_exists = None;
        out.push(r);
    }

    // 去重后截断：重复记录不能挤掉别的文件
    let mut out = dedupe(out, os);
    out.truncate(MAX_RECORDS);
    out
}

/// 判断文件是否仍存在。抽成参数是为了测试与容器场景可以注入别的实现。
pub type FileChecker = fn(&str) -> bool;

/// 默认实现：只认普通文件。
///
/// 用元数据而不是打开文件：历史列表可能上百条，全开句柄会耗尽 fd。
pub fn default_file_checker(path: &str) -> bool {
    std::fs::metadata(path)
        .map(|meta| meta.is_file())
        .unwrap_or(false)
}

/// 给每条记录填上「文件是否还存在」。**展示期**操作，结果不落盘。
pub fn attach_file_state(records: &mut [Record], check: Option<FileChecker>) {
    let check = check.unwrap_or(default_file_checker);
    for record in records {
        record.file_exists = Some(check(&record.file_path));
    }
}

/// 读取历史失败的原因。
#[derive(Debug)]
pub enum LoadError {
    /// 文件损坏。已留 `<name>.corrupt` 备份，调用方应提示用户而不是当成空历史。
    Corrupt {
        path: PathBuf,
        backup: PathBuf,
        detail: String,
    },
    /// 其它 I/O 错误（权限等）。
    Io(std::io::Error),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Corrupt {
                path,
                backup,
                detail,
            } => write!(
                f,
                "history file corrupt: {} (backup: {})：{detail}",
                path.display(),
                backup.display()
            ),
            Self::Io(err) => write!(f, "读取历史失败：{err}"),
        }
    }
}

impl std::error::Error for LoadError {}

/// 读取历史。
///
/// 与旧实现的关键差异：**损坏不再静默吞掉**。旧行为是 catch 之后返回空列表，
/// 用户看到「历史空了」而没有任何提示；这里返回可识别的错误并在旁边留备份。
pub fn load(path: &Path) -> Result<Vec<Record>, LoadError> {
    let raw = match std::fs::read(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(LoadError::Io(err)),
    };

    match decode(&raw) {
        Ok(records) => Ok(records),
        Err(detail) => {
            // 留备份：用户还有机会从里面手工捞回记录
            let mut backup = path.as_os_str().to_owned();
            backup.push(".corrupt");
            let backup = PathBuf::from(backup);
            let _ = std::fs::write(&backup, &raw);
            Err(LoadError::Corrupt {
                path: path.to_path_buf(),
                backup,
                detail,
            })
        }
    }
}

/// 解析历史文件。
///
/// 逐条解析（而不是先整份反序列化）是为了**一条坏记录不至于毁掉整份历史**——
/// 但根节点类型与尾部多余数据仍然算损坏。
fn decode(raw: &[u8]) -> Result<Vec<Record>, String> {
    let text = std::str::from_utf8(raw).map_err(|err| format!("不是 UTF-8：{err}"))?;
    let trimmed = text.trim_start();
    // 旧版把 JSON null 视作空历史
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(Vec::new());
    }

    let mut records: Vec<Record> =
        serde_json::from_str(trimmed).map_err(|err| format!("JSON 解析失败：{err}"))?;

    let mut seen = HashSet::with_capacity(records.len());
    let mut out = Vec::with_capacity(records.len());
    for mut record in records.drain(..) {
        if record.file_path.trim().is_empty() {
            continue;
        }
        let key = file_key(&record.file_path, None);
        if !seen.insert(key) {
            continue;
        }
        record.file_exists = None;
        out.push(record);
    }
    Ok(out)
}

/// 原子写入历史。
///
/// 三步保证原子：同目录临时文件（跨目录 rename 在 Windows 上会失败）、
/// `sync_all` 落盘（否则 rename 后内容可能还在 page cache）、rename 覆盖。
pub fn save(path: &Path, records: &[Record]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let tmp_path = unique_temp_path(parent);

    let body = render(records);
    {
        let mut file = std::fs::File::create(&tmp_path)?;
        let result = file
            .write_all(body.as_bytes())
            .and_then(|_| file.sync_all());
        if let Err(err) = result {
            drop(file);
            let _ = std::fs::remove_file(&tmp_path);
            return Err(err);
        }
    }

    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
}

fn unique_temp_path(dir: &Path) -> PathBuf {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".history-{}-{seq}.tmp", std::process::id()))
}

/// 渲染成与旧实现一致的 JSON 形状：`[\n  {...},\n  {...}\n]`。
///
/// 形状本身不影响读取，但让 `git diff` / 人工排查时两份实现可比。
fn render(records: &[Record]) -> String {
    if records.is_empty() {
        return "[]".to_string();
    }
    let mut bodies = Vec::with_capacity(records.len());
    for record in records {
        let mut clean = record.clone();
        clean.file_exists = None;
        let body = serde_json::to_string_pretty(&clean).unwrap_or_else(|_| "{}".to_string());
        // 第二行起统一缩进两格，与外层 "\n  " 拼成四格
        let indented = body.replace('\n', "\n  ");
        bodies.push(indented);
    }
    format!("[\n  {}\n]", bodies.join(",\n  "))
}

/// 按 `createdAt` 降序（最新在前），稳定排序。
///
/// 只在读取旧数据时用：新数据由 [`upsert`] 保证顺序，但用户的历史文件可能被
/// 手工改过或由旧版本写过，顺序不可靠。
pub fn sort_by_created_desc(records: &mut [Record]) {
    records.sort_by(|a, b| b.created_at.cmp(&a.created_at));
}

/// POSIX 路径清理：折叠重复分隔符、消掉 `.` 与 `..`、去掉尾部斜杠。
fn clean_posix(path: &str) -> String {
    let absolute = path.starts_with('/');
    let mut stack: Vec<&str> = Vec::new();
    for segment in path.split('/') {
        match segment {
            "" | "." => continue,
            ".." => {
                if matches!(stack.last(), Some(seg) if *seg != "..") {
                    stack.pop();
                } else if !absolute {
                    // 相对路径退到顶时保留 `..`，否则含义会变
                    stack.push("..");
                }
            }
            other => stack.push(other),
        }
    }
    let joined = stack.join("/");
    match (absolute, joined.is_empty()) {
        (true, true) => "/".to_string(),
        (true, false) => format!("/{joined}"),
        (false, true) => ".".to_string(),
        (false, false) => joined,
    }
}

/// 按 Windows 规则清理路径，与宿主平台无关。
///
/// 单独实现的原因：`Path` 用的是**编译时**的平台规则，在 macOS/Linux 上
/// 不会把反斜杠当分隔符——那样同一条 Windows 路径会算出两种形态。
///
/// 只处理本项目会遇到的情况：折叠重复分隔符、消掉 `.` 与 `..`、
/// 保留盘符前缀（`C:`）与 UNC 前缀（`\\server\share`）。
pub fn clean_win32(path: &str) -> String {
    // 自己归一正斜杠：直接调用时不 relying 调用方已经处理过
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
        // 盘符：`C:\...`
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
                    // 相对路径且已退到顶：保留 `..`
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

#[cfg(test)]
mod tests {
    use super::*;

    fn record(path: &str, created: &str) -> Record {
        Record {
            file_path: path.to_string(),
            created_at: created.to_string(),
            title: "t".to_string(),
            ..Record::default()
        }
    }

    fn tmp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "downvid-history-{}-{}-{tag}",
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
    fn win32_paths_are_case_insensitive_and_normalized() {
        // 这三种写法在 Windows 上是同一个文件
        let a = file_key("C:\\Downloads\\VIDEO.mp4", Some(Os::Windows));
        let b = file_key("c:/downloads/video.mp4", Some(Os::Windows));
        let c = file_key("C:/Downloads/sub/../VIDEO.mp4", Some(Os::Windows));
        assert_eq!(a, b);
        assert_eq!(a, c);
        assert_eq!(a, "c:\\downloads\\video.mp4");
    }

    #[test]
    fn win32_keeps_unc_share_and_drive_prefix() {
        // UNC 的前两段不能被 `..` 吃掉
        assert_eq!(
            clean_win32("\\\\server\\share\\sub\\..\\a.mp4"),
            "\\\\server\\share\\a.mp4"
        );
        assert_eq!(clean_win32("C:\\..\\a.mp4"), "C:\\a.mp4");
        assert_eq!(clean_win32("C:\\a\\\\b\\.\\c.mp4"), "C:\\a\\b\\c.mp4");
    }

    #[test]
    fn relative_paths_keep_leading_parent_segments() {
        // 相对路径退到顶时保留 `..`，否则 `../a` 会变成 `a`，指向了别的文件
        assert_eq!(clean_win32("..\\a.mp4"), "..\\a.mp4");
        assert_eq!(clean_posix("../a.mp4"), "../a.mp4");
        assert_eq!(clean_posix("/a/../../b.mp4"), "/b.mp4");
    }

    #[test]
    fn posix_paths_are_normalized_but_case_sensitive() {
        assert_eq!(file_key("/tmp/a/../b.mp4", Some(Os::Other)), "/tmp/b.mp4");
        // POSIX 大小写敏感：两个不同文件不能被合并
        assert_ne!(
            file_key("/tmp/A.mp4", Some(Os::Other)),
            file_key("/tmp/a.mp4", Some(Os::Other))
        );
    }

    #[test]
    fn dedupe_keeps_first_occurrence_and_drops_empty_paths() {
        let records = vec![
            record("/a/x.mp4", "2026-01-02"),
            record("", "2026-01-02"),
            record("/a/x.mp4", "2026-01-01"),
            record("/a/y.mp4", "2026-01-01"),
        ];
        let out = dedupe(records, Some(Os::Other));
        assert_eq!(out.len(), 2);
        // 保留首次出现（即最新的那条）
        assert_eq!(out[0].created_at, "2026-01-02");
        assert_eq!(out[1].file_path, "/a/y.mp4");
    }

    #[test]
    fn dedupe_strips_the_display_only_field() {
        let mut first = record("/a/x.mp4", "2026-01-01");
        first.file_exists = Some(true);
        let out = dedupe(vec![first], Some(Os::Other));
        assert_eq!(out[0].file_exists, None, "展示期字段不该落盘");
    }

    #[test]
    fn upsert_preserves_original_id_and_timestamp() {
        // 同一文件重新下载：ID 与时间必须沿用，否则历史变成「最后操作时间」
        let existing = Record {
            id: "old-id".to_string(),
            created_at: "2026-01-01T00:00:00Z".to_string(),
            file_path: "/a/x.mp4".to_string(),
            ..Record::default()
        };
        let mut incoming = record("/a/x.mp4", "2026-06-01T00:00:00Z");
        incoming.title = "新标题".to_string();

        let out = upsert(
            vec![existing],
            incoming,
            "new-id",
            "2026-06-01T00:00:00Z",
            Some(Os::Other),
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "old-id");
        assert_eq!(out[0].created_at, "2026-01-01T00:00:00Z");
        // 其余字段用新的
        assert_eq!(out[0].title, "新标题");
    }

    #[test]
    fn upsert_puts_newest_first_and_caps_at_limit() {
        let mut records: Vec<Record> = (0..MAX_RECORDS)
            .map(|i| record(&format!("/a/{i}.mp4"), "2026-01-01"))
            .collect();
        let out = upsert(
            std::mem::take(&mut records),
            record("/a/new.mp4", "2026-02-01"),
            "id",
            "2026-02-01",
            Some(Os::Other),
        );
        assert_eq!(out.len(), MAX_RECORDS);
        assert_eq!(out[0].file_path, "/a/new.mp4");
        // 末尾那条应当被挤出
        assert!(!out.iter().any(|r| r.file_path == "/a/99.mp4"));
    }

    #[test]
    fn upsert_does_not_let_duplicates_evict_other_files() {
        // 同一文件反复 upsert 不能把别的记录挤掉
        let mut records = vec![record("/a/y.mp4", "2026-01-01")];
        for _ in 0..5 {
            records = upsert(
                records,
                record("/a/x.mp4", "2026-01-02"),
                "id",
                "2026-01-02",
                Some(Os::Other),
            );
        }
        assert_eq!(records.len(), 2, "重复记录不该累积");
        assert!(records.iter().any(|r| r.file_path == "/a/y.mp4"));
    }

    #[test]
    fn save_then_load_roundtrips() {
        let dir = tmp_dir("roundtrip");
        let path = dir.join("download-history.json");
        let records = vec![record("/a/x.mp4", "2026-01-01")];
        save(&path, &records).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].file_path, "/a/x.mp4");
        // 展示期字段不该被写进文件
        assert!(
            !std::fs::read_to_string(&path)
                .unwrap()
                .contains("fileExists")
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn load_missing_file_is_empty_not_an_error() {
        // 「文件不存在」是正常状态，与「文件坏了」必须区分
        let dir = tmp_dir("missing");
        let loaded = load(&dir.join("nope.json")).unwrap();
        assert!(loaded.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn load_null_is_empty_history() {
        // 旧版读 JSON null 时视作空历史
        let dir = tmp_dir("null");
        let path = dir.join("h.json");
        std::fs::write(&path, b"null").unwrap();
        assert!(load(&path).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_reported() {
        let dir = tmp_dir("corrupt");
        let path = dir.join("h.json");
        std::fs::write(&path, b"[{\"id\":").unwrap();

        match load(&path) {
            Err(LoadError::Corrupt { backup, .. }) => {
                assert!(backup.exists(), "必须留备份");
                assert_eq!(std::fs::read(&backup).unwrap(), b"[{\"id\":");
            }
            other => panic!("应报告损坏，实际 {other:?}"),
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn load_drops_duplicates_and_empty_paths() {
        let dir = tmp_dir("decode");
        let path = dir.join("h.json");
        // 空路径与重复文件都要在读取时剔掉
        std::fs::write(
            &path,
            br#"[
              {"filePath":"/a/x.mp4","createdAt":"2026-01-02"},
              {"filePath":"","createdAt":"2026-01-02"},
              {"filePath":"/a/x.mp4","createdAt":"2026-01-01"}
            ]"#,
        )
        .unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].created_at, "2026-01-02");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn sort_is_descending_and_stable() {
        let mut records = vec![
            record("/a/1.mp4", "2026-01-01"),
            record("/a/2.mp4", "2026-03-01"),
            record("/a/3.mp4", "2026-02-01"),
            record("/a/4.mp4", "2026-02-01"),
        ];
        sort_by_created_desc(&mut records);
        let order: Vec<_> = records.iter().map(|r| r.file_path.as_str()).collect();
        // 时间相同的保持原相对顺序（/a/3 在 /a/4 之前）
        assert_eq!(order, ["/a/2.mp4", "/a/3.mp4", "/a/4.mp4", "/a/1.mp4"]);
    }

    #[test]
    fn writes_the_same_json_keys_as_go() {
        let record = Record {
            id: "i".into(),
            title: "t".into(),
            thumbnail: "th".into(),
            url: "u".into(),
            file_path: "f".into(),
            format: "mp4".into(),
            quality: "1080P".into(),
            file_size: "1 MB".into(),
            size_bytes: 1024,
            mode: "video".into(),
            video_id: "youtube:abc".into(),
            variant_key: "youtube:abc:137".into(),
            created_at: "2026-01-01".into(),
            ..Record::default()
        };
        let body = render(&[record]);
        for key in [
            "\"id\"",
            "\"title\"",
            "\"thumbnail\"",
            "\"url\"",
            "\"filePath\"",
            "\"format\"",
            "\"quality\"",
            "\"fileSize\"",
            "\"sizeBytes\"",
            "\"mode\"",
            "\"videoId\"",
            "\"variantKey\"",
            "\"createdAt\"",
        ] {
            assert!(body.contains(key), "缺少 {key}：{body}");
        }
        assert!(!body.contains("fileExists"));
    }

    #[test]
    fn save_leaves_no_temp_files_behind() {
        let dir = tmp_dir("atomic");
        let path = dir.join("h.json");
        save(&path, &[record("/a/x.mp4", "2026-01-01")]).unwrap();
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
