//! 更新清单（wmlUpdate 的 `source.type: static` 格式）。
//!
//! 格式的权威定义在 `scripts/lib/update-manifest.mjs`；这里只做读取与校验，
//! 保证两份实现拒绝同一批坏数据 —— 清单校验放过一个缺 SHA-256 的产物，
//! 用户端就会「检查到更新、下载校验失败」。

use serde::Deserialize;

use crate::asset::Asset;

/// 清单里的一个版本。
#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub schema_version: u32,
    pub app_id: String,
    pub channel: String,
    pub version: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub notes: String,
    pub assets: Vec<Asset>,
}

/// 读取清单失败的原因。区分它们是为了让诊断能指出「是数据坏了」还是「源不对」。
#[derive(Debug)]
pub enum ManifestError {
    /// 不是合法 JSON。
    Json(serde_json::Error),
    /// 版本号不是数字点分形式。
    Version(String),
    /// `app_id` 与本应用不一致（拿错清单，通常是镜像配错）。
    AppId(String),
    /// 没有任何产物。
    NoAssets,
    /// 产物字段不合法。
    Asset { name: String, reason: String },
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(err) => write!(f, "清单不是合法 JSON：{err}"),
            Self::Version(version) => write!(f, "版本号不合法：{version:?}"),
            Self::AppId(app) => write!(f, "清单属于 {app}，不是 DownVid"),
            Self::NoAssets => f.write_str("清单没有产物"),
            Self::Asset { name, reason } => write!(f, "产物 {name} 不合法：{reason}"),
        }
    }
}

impl std::error::Error for ManifestError {}

/// 本应用的 app_id。与 `update.WMLAppID`、清单生成脚本逐字一致。
pub const APP_ID: &str = "com.downvid.downvid";

/// SHA-256 的十六进制形式：64 位小写。
fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 版本号必须是数字点分（允许 `v` 前缀与 `-` 预发布段）。
fn is_version(value: &str) -> bool {
    let body = value.strip_prefix(['v', 'V']).unwrap_or(value);
    let mut parts = body.split(['.', '-']);
    let first = parts.next().unwrap_or_default();
    !first.is_empty() && first.chars().all(|c| c.is_ascii_digit())
}

impl Manifest {
    /// 解析并校验一份清单。
    pub fn parse(raw: &str) -> Result<Self, ManifestError> {
        let manifest: Self = serde_json::from_str(raw).map_err(ManifestError::Json)?;

        if manifest.schema_version != 1 {
            return Err(ManifestError::Json(serde_json::Error::io(
                std::io::Error::other(format!(
                    "不支持的 schema_version：{}",
                    manifest.schema_version
                )),
            )));
        }
        if manifest.app_id != APP_ID {
            return Err(ManifestError::AppId(manifest.app_id));
        }
        if !is_version(&manifest.version) {
            return Err(ManifestError::Version(manifest.version));
        }
        if manifest.assets.is_empty() {
            return Err(ManifestError::NoAssets);
        }
        for asset in &manifest.assets {
            if !is_sha256(&asset.sha256) {
                return Err(ManifestError::Asset {
                    name: asset.name.clone(),
                    reason: format!("SHA-256 不合法：{:?}", asset.sha256),
                });
            }
            if asset.url.is_empty() {
                return Err(ManifestError::Asset {
                    name: asset.name.clone(),
                    reason: "缺少下载地址".to_string(),
                });
            }
        }
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal(extra: &str) -> String {
        format!(
            r#"{{"schema_version":1,"app_id":"com.downvid.downvid","channel":"stable",
"version":"2.0.0","assets":[{extra}]}}"#
        )
    }

    fn asset_json(name: &str) -> String {
        format!(
            r#"{{"name":"{name}","os":"darwin","arch":"universal","url":"https://e.com/x","sha256":"{}","size":1}}"#,
            "a".repeat(64)
        )
    }

    #[test]
    fn parses_a_minimal_manifest() {
        let raw = minimal(&asset_json("DownVid-mac-universal-2.0.0.zip"));
        let manifest = Manifest::parse(&raw).unwrap();
        assert_eq!(manifest.version, "2.0.0");
        assert_eq!(manifest.assets.len(), 1);
    }

    #[test]
    fn rejects_wrong_app_id() {
        // 镜像配错时最常见：清单是别家的，解析成功但产物全不对
        let raw = minimal(&asset_json("DownVid-mac-universal-2.0.0.zip"))
            .replace("com.downvid.downvid", "com.example.other");
        assert!(matches!(
            Manifest::parse(&raw),
            Err(ManifestError::AppId(_))
        ));
    }

    #[test]
    fn rejects_bad_sha256() {
        // 缺哈希必须在本地就拦下：wmlUpdate 会拒绝下载，用户看到的是「下载失败」
        let raw = minimal(&asset_json("DownVid-mac-universal-2.0.0.zip"))
            .replace(&"a".repeat(64), "not-a-hash");
        assert!(matches!(
            Manifest::parse(&raw),
            Err(ManifestError::Asset { .. })
        ));
    }

    #[test]
    fn rejects_empty_assets() {
        let raw = minimal("").replace(",]", "]");
        assert!(matches!(
            Manifest::parse(&raw),
            Err(ManifestError::NoAssets)
        ));
    }

    #[test]
    fn rejects_bad_version() {
        let raw =
            minimal(&asset_json("DownVid-mac-universal-2.0.0.zip")).replace("2.0.0", "latest");
        assert!(matches!(
            Manifest::parse(&raw),
            Err(ManifestError::Version(_))
        ));
    }
}
