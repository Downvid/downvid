//! 产物名解析与平台选择。
//!
//! 对应 `app/internal/update/selfupdate.go`（`ClassifyAsset` /
//! `PickInstallAsset`）与 `app/internal/update/wml.go`（`WMLInstallableKind`），
//! 以及 `scripts/lib/update-manifest.mjs` 的 `classifyAsset`。
//!
//! 产物名是**跨版本契约**：存量客户端把规则编译在体内，改名会让它们收不到更新，
//! 而且是静默的。所以这里同时认两套名字：
//!
//! | 命名 | 例子 | 谁在用 |
//! | --- | --- | --- |
//! | 旧名（带框架） | `DownVid-Wails-mac-universal-1.14.1.zip` | v1 客户端 |
//! | 新名 | `DownVid-mac-universal-2.0.0.zip` | 换框架后 |
//!
//! 旧名在过渡期结束后可以删除，删除点是 [`classify`] 与 [`select_installable`]
//! 里的 `legacy` 分支，不是整个正则 —— 正则要一直认得 `DownVid-<platform>-…`。

use std::fmt;

/// 产物所属平台。字符串形式与清单里的 `os` 字段一致。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    Darwin,
    Windows,
    Linux,
}

impl Platform {
    /// 当前编译目标的平台。清单里 `os` 用的是 Go 的 `runtime.GOOS` 命名。
    pub fn current() -> Self {
        match std::env::consts::OS {
            "macos" => Self::Darwin,
            "windows" => Self::Windows,
            _ => Self::Linux,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Darwin => "darwin",
            Self::Windows => "windows",
            Self::Linux => "linux",
        }
    }

    fn from_token(token: &str) -> Option<Self> {
        match token {
            "mac" | "darwin" | "macos" => Some(Self::Darwin),
            "windows" | "win" => Some(Self::Windows),
            "linux" => Some(Self::Linux),
            _ => None,
        }
    }
}

impl fmt::Display for Platform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// 当前编译目标的架构，统一成清单里的写法（`x64` → `amd64`）。
pub fn current_arch() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => other,
    }
}

/// 从产物名解析出的元数据。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Classified {
    pub platform: Platform,
    /// `universal` 是 macOS 的「一份装两种 CPU」，不是具体架构。
    pub arch: String,
    /// 清单里的 `format`。`deb` 这类不参与自动安装的形态是 `None`。
    pub format: Option<String>,
    /// 是否带 `Wails-` 前缀（旧名）。新客户端的规则里没有它。
    pub legacy: bool,
    /// 是否是安装器后缀（`-installer.exe`）。
    is_installer: bool,
    /// 扩展名，小写，`tar.gz` 已是合并后的形式。
    extension: String,
}

/// 解析产物名。不认识的名字返回 `None`，调用方跳过而不是报错 ——
/// 发布目录里同时有 `checksums.txt` 这类非产物的文件。
pub fn classify(name: &str) -> Option<Classified> {
    // 与 scripts/lib/update-manifest.mjs 的 ASSET_RE 等价：
    // ^DownVid-(?:Wails-)?(mac|windows|linux)-([a-z0-9]+)-(.+?)(-installer)?\.(zip|dmg|exe|tar\.gz|deb|rpm|AppImage)$
    let rest = name.strip_prefix("DownVid-")?;
    let (legacy, rest) = match rest.strip_prefix("Wails-") {
        Some(tail) => (true, tail),
        None => (false, rest),
    };

    // 扩展名先切出来：`tar.gz` 要整体匹配，不能按最后一个点切。
    let lower = rest.to_ascii_lowercase();
    let (body, extension) = [
        ".tar.gz",
        ".appimage",
        ".zip",
        ".dmg",
        ".deb",
        ".rpm",
        ".exe",
    ]
    .iter()
    .find_map(|ext| lower.strip_suffix(ext).map(|body| (body, &ext[1..])))?;

    let mut parts = body.splitn(3, '-');
    let platform = Platform::from_token(parts.next()?)?;
    let arch_raw = parts.next()?;
    if arch_raw.is_empty() || !arch_raw.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    let remainder = parts.next()?;
    // 版本号至少有一位数字，`-installer` 要在切版本之前摘掉。
    let (version, is_installer) = match remainder.strip_suffix("-installer") {
        Some(v) => (v, true),
        None => (remainder, false),
    };
    if version.is_empty() || !version.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }

    let arch = if arch_raw.eq_ignore_ascii_case("x64") {
        "amd64".to_string()
    } else {
        arch_raw.to_ascii_lowercase()
    };

    let format = match extension {
        // wmlUpdate 的 format 枚举里没有 deb / rpm；AppImage 按 raw 处理。
        "deb" | "rpm" => None,
        "appimage" => Some("raw".to_string()),
        other => Some(other.to_string()),
    };

    Some(Classified {
        platform,
        arch,
        format,
        legacy,
        is_installer,
        extension: extension.to_string(),
    })
}

/// 能在本平台**自动安装**的形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallKind {
    /// macOS：解压出 `.app` 后整包替换。
    Zip,
    /// Windows：NSIS `/S` 静默安装。
    Nsis,
    /// Linux：原子 rename 覆盖。
    AppImage,
}

/// 判断某个产物能否被 `platform` 自动安装。
///
/// 规则与 `WMLInstallableKind` 一致：macOS 只认 zip，Windows 只认安装器 exe，
/// Linux 只认 AppImage。其他形态只能用来「发现版本」，下载阶段要拒绝 ——
/// 否则用户会下到一个装不上的包，然后在安装步骤失败。
pub fn installable_kind(name: &str, platform: Platform) -> Option<InstallKind> {
    let info = classify(name)?;
    match platform {
        Platform::Darwin if info.extension == "zip" => Some(InstallKind::Zip),
        Platform::Windows if info.extension == "exe" && info.is_installer => {
            Some(InstallKind::Nsis)
        }
        Platform::Linux if info.extension == "appimage" => Some(InstallKind::AppImage),
        _ => None,
    }
}

/// 清单里的一个产物。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Asset {
    pub name: String,
    pub os: String,
    pub arch: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    #[serde(default)]
    pub format: Option<String>,
}

/// 从清单里挑一个能自动安装的产物。
///
/// 优先级（与 Go 的规则表同序）：
/// 1. 新名优先于旧名 —— 换框架后两套名字会同时存在，先用自己的那套；
/// 2. 精确架构优先于 `universal`；
/// 3. 平台与架构都必须匹配，`universal` 只对同平台生效。
pub fn select_installable<'a>(
    assets: &'a [Asset],
    platform: Platform,
    arch: &str,
) -> Option<&'a Asset> {
    let mut best: Option<(&Asset, u8)> = None;
    for asset in assets {
        if installable_kind(&asset.name, platform).is_none() {
            continue;
        }
        // 清单里的 os 字段是权威值；和文件名解析结果不一致说明生成脚本有 bug，
        // 这里跳过而不是猜。
        if asset.os != platform.as_str() {
            continue;
        }
        let arch_matches = asset.arch == arch;
        let is_universal = asset.arch == "universal";
        if !arch_matches && !is_universal {
            continue;
        }
        let legacy = classify(&asset.name).is_some_and(|info| info.legacy);
        // 分数越大越优先：新名 +2，精确架构 +1
        let score = u8::from(!legacy) * 2 + u8::from(arch_matches);
        match best {
            Some((_, current)) if current >= score => {}
            _ => best = Some((asset, score)),
        }
    }
    best.map(|(asset, _)| asset)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asset(name: &str, os: &str, arch: &str) -> Asset {
        Asset {
            name: name.to_string(),
            os: os.to_string(),
            arch: arch.to_string(),
            url: format!("https://example.com/{name}"),
            sha256: "a".repeat(64),
            size: 1,
            format: None,
        }
    }

    #[test]
    fn classifies_current_names() {
        let zip = classify("DownVid-Wails-mac-universal-1.14.1.zip").unwrap();
        assert_eq!(zip.platform, Platform::Darwin);
        assert_eq!(zip.arch, "universal");
        assert_eq!(zip.format.as_deref(), Some("zip"));
        assert!(zip.legacy);

        let exe = classify("DownVid-Wails-windows-x64-1.14.1-installer.exe").unwrap();
        assert_eq!(exe.platform, Platform::Windows);
        assert_eq!(exe.arch, "amd64");
        assert!(exe.is_installer);
        assert_eq!(exe.format.as_deref(), Some("exe"));

        let tar = classify("DownVid-linux-x64-2.0.0.tar.gz").unwrap();
        assert!(!tar.legacy);
        assert_eq!(tar.extension, "tar.gz");
        assert_eq!(tar.format.as_deref(), Some("tar.gz"));

        let deb = classify("DownVid-linux-x64-2.0.0.deb").unwrap();
        assert_eq!(deb.format, None);

        let rpm = classify("DownVid-Wails-linux-x64-1.14.1.rpm").unwrap();
        assert_eq!(rpm.platform, Platform::Linux);
        assert_eq!(rpm.arch, "amd64");
        assert!(rpm.legacy);
        assert_eq!(rpm.format, None);

        let arm = classify("DownVid-Wails-linux-arm64-1.14.1.AppImage").unwrap();
        assert_eq!(arm.platform, Platform::Linux);
        assert_eq!(arm.arch, "arm64");
        assert_eq!(arm.format.as_deref(), Some("raw"));
    }

    #[test]
    fn rejects_non_products() {
        for name in [
            "checksums.txt",
            "DownVid-Setup-1.7.3.exe",
            "DownVid-Portable-1.7.3.exe",
            "DownVid-mac-universal-1.0.0.txt",
            "DownVid-mac-universal.zip",
            "DownVid-mac-universal-x.zip",
            "DownVid-mac-universal-1.0.0",
        ] {
            assert!(classify(name).is_none(), "{name} 不该被当成产物");
        }
    }

    #[test]
    fn installable_forms_match_go() {
        assert_eq!(
            installable_kind("DownVid-mac-universal-2.0.0.zip", Platform::Darwin),
            Some(InstallKind::Zip)
        );
        // macOS 的 dmg 只用于发现版本
        assert_eq!(
            installable_kind("DownVid-mac-universal-2.0.0.dmg", Platform::Darwin),
            None
        );
        assert_eq!(
            installable_kind("DownVid-windows-x64-2.0.0-installer.exe", Platform::Windows),
            Some(InstallKind::Nsis)
        );
        // 裸 exe（没有 -installer）不是安装器
        assert_eq!(
            installable_kind("DownVid-windows-x64-2.0.0.exe", Platform::Windows),
            None
        );
        assert_eq!(
            installable_kind("DownVid-linux-x64-2.0.0.AppImage", Platform::Linux),
            Some(InstallKind::AppImage)
        );
        assert_eq!(
            installable_kind("DownVid-linux-x64-2.0.0.deb", Platform::Linux),
            None
        );
    }

    #[test]
    fn prefers_new_naming_over_legacy() {
        let assets = [
            asset(
                "DownVid-Wails-mac-universal-2.0.0.zip",
                "darwin",
                "universal",
            ),
            asset("DownVid-mac-universal-2.0.0.zip", "darwin", "universal"),
        ];
        let picked = select_installable(&assets, Platform::Darwin, "arm64").unwrap();
        assert_eq!(picked.name, "DownVid-mac-universal-2.0.0.zip");
    }

    #[test]
    fn prefers_exact_arch_over_universal() {
        let assets = [
            asset("DownVid-mac-universal-2.0.0.zip", "darwin", "universal"),
            asset("DownVid-mac-arm64-2.0.0.zip", "darwin", "arm64"),
        ];
        let picked = select_installable(&assets, Platform::Darwin, "arm64").unwrap();
        assert_eq!(picked.name, "DownVid-mac-arm64-2.0.0.zip");
    }

    #[test]
    fn falls_back_to_universal_for_other_arch() {
        let assets = [
            asset("DownVid-mac-x64-2.0.0.zip", "darwin", "x64"),
            asset("DownVid-mac-universal-2.0.0.zip", "darwin", "universal"),
        ];
        // x64 产物在 arm64 机器上不该被选中（Rosetta 是用户的选择，不是我们的）
        let picked = select_installable(&assets, Platform::Darwin, "arm64").unwrap();
        assert_eq!(picked.name, "DownVid-mac-universal-2.0.0.zip");
    }

    #[test]
    fn ignores_other_platforms_and_discovery_only_forms() {
        let assets = [
            asset(
                "DownVid-windows-x64-2.0.0-installer.exe",
                "windows",
                "amd64",
            ),
            asset("DownVid-linux-x64-2.0.0.tar.gz", "linux", "amd64"),
            asset("DownVid-mac-universal-2.0.0.dmg", "darwin", "universal"),
        ];
        assert!(select_installable(&assets, Platform::Darwin, "arm64").is_none());
    }

    #[test]
    fn ignores_manifest_os_mismatch() {
        // 文件名说是 mac，清单 os 字段说是 linux：生成脚本有问题，宁可不下
        let assets = [asset(
            "DownVid-mac-universal-2.0.0.zip",
            "linux",
            "universal",
        )];
        assert!(select_installable(&assets, Platform::Darwin, "arm64").is_none());
    }
}
