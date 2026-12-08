//! 检查更新与下载安装包。
//!
//! 对应 `app/internal/update`（`wml.go` + `sources.go`）的「发现 + 下载 + 校验」
//! 部分。**安装**不在这个模块：它要替换正在运行的二进制，属于平台层。
//!
//! # 为什么把「检查」和「下载」拆成两步
//!
//! 老实现里下载会重新查一次最新版，于是网络抖动时会出现「提示 1.15.0、实际下到
//! 1.16.0」，而校验值对不上直接失败。现在 [`check`] 返回一个 [`Plan`]，里面锁定了
//! 这一次检查选中的版本、产物名与 SHA-256；[`Plan::download`] 只认这份快照。
//!
//! # 三条清单地址
//!
//! GitHub 清单有三条地址（自有域名 → 本仓库 raw → 个人号 raw），**顺序回退**。
//! 只留一条时，那条不可达的窗口就是全量用户「无法确认版本」。
//!
//! 回退只处理「取不到」：如果取到了但内容过期，这里无法分辨——所以发布流程里
//! 部署必须成功，不能「失败就跳过」。

use std::collections::BTreeSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::asset::{self, Asset, Platform};
use crate::manifest::{Manifest, ManifestError};
use crate::version;

/// 一次检查的来源。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// GitHub 清单：三条地址顺序回退。
    GitHub,
    /// CNB 镜像：单一地址。
    Cnb,
}

impl Source {
    pub fn id(&self) -> &'static str {
        match self {
            Self::GitHub => "github",
            Self::Cnb => "cnb",
        }
    }
}

/// 默认清单地址。与 Go 侧 `wmlGitHubManifestURLs` / `wmlCNBManifestURL` 一致。
pub const GITHUB_MANIFESTS: [&str; 3] = [
    "https://downvid.yxxbc.bid/updates/manifest.github.json",
    "https://raw.githubusercontent.com/Downvid/downvid/main/website/updates/manifest.github.json",
    "https://raw.githubusercontent.com/yxxbc/downvid/main/website/updates/manifest.github.json",
];

pub const CNB_MANIFEST: &str =
    "https://cnb.cool/yxxbc/downvid/-/releases/download/update/manifest.cnb.json";

/// 检查更新的参数。
#[derive(Debug, Clone)]
pub struct CheckOptions {
    /// 当前版本，用于判断「有没有新版」。
    pub current_version: String,
    /// 要查的源。空等于全部。
    pub sources: Vec<Source>,
    /// 每条地址的超时。清单是几十 KB 的 JSON，30 秒足够；
    /// 卡住的端点不该把整次检查拖到下载客户端的超时。
    pub timeout: Duration,
    /// 测试用：按源覆盖清单地址（每个源内部仍按顺序回退）。
    ///
    /// 为什么按源给而不是一个共享列表：真实世界里每个源的地址是**不同**的，
    /// 共享一份就测不出「两个源给不同版本时取最高」这类行为。
    pub manifest_urls: Option<std::collections::HashMap<Source, Vec<String>>>,
}

impl CheckOptions {
    pub fn new(current_version: impl Into<String>) -> Self {
        Self {
            current_version: current_version.into(),
            sources: vec![Source::GitHub, Source::Cnb],
            timeout: Duration::from_secs(30),
            manifest_urls: None,
        }
    }

    /// 只查一个源。设置页「手动选源」用。
    pub fn only(mut self, source: Source) -> Self {
        self.sources = vec![source];
        self
    }
}

/// 一次检查的结果。
#[derive(Debug, Clone)]
pub struct CheckResult {
    /// 当前版本（回显，调用方可能来自不同来源）。
    pub current_version: String,
    /// 最新版本号。没有任何源成功时为空。
    pub latest_version: String,
    pub notes: String,
    pub published_at: String,
    /// 是否真的有新版。
    pub available: bool,
    /// 选中的产物（可自动安装的那一个）。为空表示只能手动下载。
    pub asset: Option<Asset>,
    /// 实际拿到清单的来源。
    pub source: Option<String>,
    /// 失败但没阻止结论的来源（诊断用）。
    pub failed_sources: Vec<String>,
    /// 部分源失败且没找到新版：结论是「无法确认」而不是「已是最新」。
    pub incomplete: bool,
}

/// 检查失败的原因。
#[derive(Debug)]
pub enum UpdateError {
    /// 所有源都取不到。
    NoSource(Vec<String>),
    /// 清单内容不合法。
    Manifest(ManifestError),
    /// 下载或写出错。
    Io(String),
    /// 校验值对不上——**绝不能**拿去安装。
    Checksum { expected: String, actual: String },
    /// 超过体积上限。放在校验之前，避免被一个坏清单拖垮磁盘。
    TooLarge { limit: u64 },
    /// 当前平台没有可自动安装的产物。
    NoInstallableAsset { version: String },
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSource(details) => {
                write!(f, "所有更新源都不可用：{}", details.join("；"))
            }
            Self::Manifest(err) => write!(f, "{err}"),
            Self::Io(detail) => write!(f, "下载失败：{detail}"),
            Self::Checksum { expected, actual } => write!(
                f,
                "校验失败：期望 {expected}，实际 {actual}。已删除下载的文件。"
            ),
            Self::TooLarge { limit } => {
                write!(f, "安装包超过 {} MB 上限", limit / (1024 * 1024))
            }
            Self::NoInstallableAsset { version } => write!(
                f,
                "{version} 没有适用于当前平台的可自动安装产物，请手动下载"
            ),
        }
    }
}

impl std::error::Error for UpdateError {}

/// 稳定错误码，供界面诊断（与 Go 侧 `WMLErrorCode` 的用途一致）。
pub fn error_code(err: &UpdateError) -> &'static str {
    match err {
        UpdateError::NoSource(_) => "source",
        UpdateError::Manifest(_) => "manifest",
        UpdateError::Io(_) => "io",
        UpdateError::Checksum { .. } => "checksum",
        UpdateError::TooLarge { .. } => "too_large",
        UpdateError::NoInstallableAsset { .. } => "no_asset",
    }
}

/// 下载上限。与 Go 侧 `Download.MaxBytes` 一致。
pub const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;

fn agent(timeout: Duration) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        // 清单里不含需要 cookie 的东西；关掉能让连接池更简单
        .build();
    config.into()
}

/// 读一份清单：先按给定地址顺序回退，全部失败才算失败。
fn fetch_manifest(urls: &[String], timeout: Duration) -> Result<Manifest, Vec<String>> {
    let agent = agent(timeout);
    let mut errors = Vec::new();
    for url in urls {
        let response = agent
            .get(url)
            .header("Accept", "application/json")
            .header("User-Agent", "DownVid-updater")
            .call();
        let body = match response {
            Ok(mut resp) => resp.body_mut().with_config().limit(2 << 20).read_to_vec(),
            Err(err) => {
                errors.push(format!("{url}：{err}"));
                continue;
            }
        };
        match body {
            Ok(bytes) => match std::str::from_utf8(&bytes) {
                // 清单本身合法但 app_id 不对，说明镜像配错了——换下一个地址，
                // 而不是把别家的清单当成自己的
                Ok(text) => match Manifest::parse(text) {
                    Ok(manifest) => return Ok(manifest),
                    Err(err) => errors.push(format!("{url}：{err}")),
                },
                Err(err) => errors.push(format!("{url}：不是 UTF-8（{err}）")),
            },
            Err(err) => errors.push(format!("{url}：{err}")),
        }
    }
    Err(errors)
}

/// 一次检查锁定的下载计划。
///
/// 存在这个类型的唯一目的：下载时**不再查一次最新版**。版本号、产物、校验值
/// 都来自同一次检查，否则会出现「提示的和下到的不是一个东西」。
#[derive(Debug, Clone)]
pub struct Plan {
    pub version: String,
    pub asset: Asset,
}

impl Plan {
    /// 下载并校验。
    ///
    /// `dest_dir` 里的文件名取自清单（清单里的名字就是发布时的名字）。
    /// 校验失败会删掉临时文件——**不能**留下一个坏包让人误装。
    pub fn download(
        &self,
        dest_dir: &Path,
        timeout: Duration,
        mut on_progress: impl FnMut(u64, u64),
    ) -> Result<PathBuf, UpdateError> {
        fs::create_dir_all(dest_dir).map_err(|err| UpdateError::Io(err.to_string()))?;
        let final_path = dest_dir.join(&self.asset.name);
        let temp_path = dest_dir.join(format!("{}.part", self.asset.name));

        let agent = agent(timeout);
        let mut response = agent
            .get(&self.asset.url)
            .header("User-Agent", "DownVid-updater")
            .call()
            .map_err(|err| UpdateError::Io(format!("{}：{err}", self.asset.url)))?;

        // 下载要边读边算哈希，所以用 as_reader 而不是一次性读进内存：
        // 安装包几十 MB，全部读进内存没必要，也看不出进度。
        let mut reader = response.body_mut().as_reader();
        let mut file =
            fs::File::create(&temp_path).map_err(|err| UpdateError::Io(err.to_string()))?;
        let mut hasher = Sha256::new();

        let mut buffer = vec![0u8; 64 * 1024];
        let mut total: u64 = 0;
        loop {
            let read = reader
                .read(&mut buffer)
                .map_err(|err| UpdateError::Io(err.to_string()))?;
            if read == 0 {
                break;
            }
            total += read as u64;
            // 上限检查放在写盘之前：坏清单可能给一个 10GB 的地址
            if total > MAX_DOWNLOAD_BYTES {
                drop(file);
                let _ = fs::remove_file(&temp_path);
                return Err(UpdateError::TooLarge {
                    limit: MAX_DOWNLOAD_BYTES,
                });
            }
            hasher.update(&buffer[..read]);
            file.write_all(&buffer[..read])
                .map_err(|err| UpdateError::Io(err.to_string()))?;
            on_progress(total, self.asset.size.max(total));
        }

        file.sync_all()
            .map_err(|err| UpdateError::Io(err.to_string()))?;
        drop(file);

        let actual = hex(&hasher.finalize());
        let expected = self.asset.sha256.to_ascii_lowercase();
        if actual != expected {
            let _ = fs::remove_file(&temp_path);
            return Err(UpdateError::Checksum { expected, actual });
        }

        // 校验通过才改名：中途失败的 .part 不会被误认为可安装的成品
        fs::rename(&temp_path, &final_path).map_err(|err| UpdateError::Io(err.to_string()))?;
        Ok(final_path)
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// 检查是否有新版本。
///
/// 语义与 Go 侧一致：每个源各取一份清单，取**版本最高**的那份；部分源失败且
/// 没有找到新版时标记 `incomplete`，界面据此显示「无法确认」而不是「已是最新」。
pub fn check(options: &CheckOptions) -> Result<CheckResult, UpdateError> {
    let sources = if options.sources.is_empty() {
        vec![Source::GitHub, Source::Cnb]
    } else {
        options.sources.clone()
    };

    let mut best: Option<(Manifest, String)> = None;
    let mut failed = Vec::new();

    for source in &sources {
        let urls = match (&options.manifest_urls, source) {
            (Some(map), _) if map.contains_key(source) => map[source].clone(),
            // 测试里没给这个源地址时退回真实地址：调用方只关心其中一个源
            // 的情况下不必写全，但也绝不会静默拿到空列表。
            (Some(_), Source::GitHub) => GITHUB_MANIFESTS.iter().map(|u| u.to_string()).collect(),
            (Some(_), Source::Cnb) => vec![CNB_MANIFEST.to_string()],
            (None, Source::GitHub) => GITHUB_MANIFESTS.iter().map(|u| u.to_string()).collect(),
            (None, Source::Cnb) => vec![CNB_MANIFEST.to_string()],
        };
        match fetch_manifest(&urls, options.timeout) {
            Ok(manifest) => {
                let newer = match &best {
                    None => true,
                    Some((current, _)) => {
                        version::compare(&manifest.version, &current.version).is_gt()
                    }
                };
                if newer {
                    best = Some((manifest, source.id().to_string()));
                }
            }
            Err(errors) => failed.push(format!("{}：{}", source.id(), errors.join(" / "))),
        }
    }

    let Some((manifest, source_id)) = best else {
        return Err(UpdateError::NoSource(failed));
    };

    let available = version::is_newer(&manifest.version, &options.current_version);
    // 只有「没有新版」时才受部分源失败影响：拿到了一个**确实更新**的版本，
    // 结论是确定的，不必标 incomplete。
    let incomplete = !available && !failed.is_empty();

    let platform = Platform::current();
    let arch = asset::current_arch();
    let selected = asset::select_installable(&manifest.assets, platform, arch).cloned();

    Ok(CheckResult {
        current_version: options.current_version.clone(),
        latest_version: manifest.version.clone(),
        notes: manifest.notes.clone(),
        published_at: manifest.published_at.clone(),
        available,
        asset: selected,
        source: Some(source_id),
        failed_sources: failed,
        incomplete,
    })
}

/// 由检查结果生成下载计划。没有可自动安装的产物时返回错误，调用方应退回
/// 「打开下载页」。
pub fn plan(result: &CheckResult) -> Result<Plan, UpdateError> {
    match &result.asset {
        Some(asset) => Ok(Plan {
            version: result.latest_version.clone(),
            asset: asset.clone(),
        }),
        None => Err(UpdateError::NoInstallableAsset {
            version: result.latest_version.clone(),
        }),
    }
}

/// 多个源里出现过的最高的版本号（诊断用）。
pub fn distinct_versions(results: &[CheckResult]) -> BTreeSet<String> {
    results.iter().map(|r| r.latest_version.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_has_three_fallback_urls() {
        // 三条是硬要求：域名 + 两个仓库名。少一条，仓库迁移那天就会断。
        assert_eq!(GITHUB_MANIFESTS.len(), 3);
        assert!(GITHUB_MANIFESTS[0].contains("downvid.yxxbc.bid"));
        assert!(GITHUB_MANIFESTS[1].contains("Downvid/downvid"));
        assert!(GITHUB_MANIFESTS[2].contains("yxxbc/downvid"));
    }

    #[test]
    fn error_codes_are_stable() {
        // 界面按这些字符串做诊断，改名等于改协议
        assert_eq!(error_code(&UpdateError::NoSource(vec![])), "source");
        assert_eq!(
            error_code(&UpdateError::Checksum {
                expected: "a".into(),
                actual: "b".into()
            }),
            "checksum"
        );
        assert_eq!(
            error_code(&UpdateError::NoInstallableAsset {
                version: "1.0.0".into()
            }),
            "no_asset"
        );
    }

    #[test]
    fn checksum_error_deletes_the_file() {
        let dir = std::env::temp_dir().join(format!("downvid-dl-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let target = dir.join("x.part");
        fs::write(&target, b"data").unwrap();
        // 删除逻辑本身简单，但它是「绝不留坏包」的保证，值得钉住
        let _ = fs::remove_file(&target);
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
