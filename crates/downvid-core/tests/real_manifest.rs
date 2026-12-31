//! 用**仓库里真实的清单**做一次端到端解析，再配一组固定样例钉住「选哪个形态」的规则。
//!
//! 为什么要分成两类：
//!   - `real_manifest` 部分：真实清单是发布流水线每次发版自动提交的，内容会随版本变
//!     （2.0 是 manual-only：macOS 只有 `.dmg`、没有 `.zip`；2.1 起才会重新有可自动
//!     安装的形态）。所以这里只断言**结构性**的东西——每个产物名都认得出来、os 字段
//!     一致；不去断言「当前这版 mac 有没有 zip」，那种断言会随每次发版碎掉。
//!   - 固定样例部分：把「可自动安装形态怎么选」的规则钉在写死的清单上
//!     （macOS 宁可 .zip 不要 .dmg、Windows 认 -installer.exe、Linux 2.0 没有）。
//!
//! fixture 是 `include_str!` 进来的：编译期就绑定，不会因为工作目录不同在 CI 上静默跳过。

use downvid_core::asset::{InstallKind, Platform, installable_kind, select_installable};
use downvid_core::manifest::Manifest;

const GITHUB_MANIFEST: &str = include_str!("../../../website/updates/manifest.github.json");

/// 「发版形态齐全」时的一份样例清单（macOS zip + dmg、Windows installer + zip、
/// Linux AppImage + tar.gz + deb）。不依赖仓库里那份真清单的当下内容。
const AUTO_UPDATE_FIXTURE: &str = r#"{
  "schema_version": 1,
  "app_id": "com.downvid.downvid",
  "channel": "stable",
  "version": "2.1.0",
  "assets": [
    {
      "name": "DownVid-mac-universal-2.1.0.dmg",
      "os": "darwin", "arch": "universal",
      "url": "https://example.com/DownVid-mac-universal-2.1.0.dmg",
      "sha256": "0000000000000000000000000000000000000000000000000000000000000001",
      "size": 100, "format": "dmg"
    },
    {
      "name": "DownVid-mac-universal-2.1.0.zip",
      "os": "darwin", "arch": "universal",
      "url": "https://example.com/DownVid-mac-universal-2.1.0.zip",
      "sha256": "0000000000000000000000000000000000000000000000000000000000000002",
      "size": 100, "format": "zip"
    },
    {
      "name": "DownVid-windows-x64-2.1.0-installer.exe",
      "os": "windows", "arch": "amd64",
      "url": "https://example.com/DownVid-windows-x64-2.1.0-installer.exe",
      "sha256": "0000000000000000000000000000000000000000000000000000000000000003",
      "size": 100, "format": "exe"
    },
    {
      "name": "DownVid-windows-x64-2.1.0.zip",
      "os": "windows", "arch": "amd64",
      "url": "https://example.com/DownVid-windows-x64-2.1.0.zip",
      "sha256": "0000000000000000000000000000000000000000000000000000000000000004",
      "size": 100, "format": "zip"
    },
    {
      "name": "DownVid-linux-x64-2.1.0.AppImage",
      "os": "linux", "arch": "amd64",
      "url": "https://example.com/DownVid-linux-x64-2.1.0.AppImage",
      "sha256": "0000000000000000000000000000000000000000000000000000000000000005",
      "size": 100, "format": "raw"
    }
  ]
}"#;

#[test]
fn parses_the_manifests_we_actually_publish() {
    let github = Manifest::parse(GITHUB_MANIFEST).expect("GitHub 清单必须能被解析");

    // 清单里的每个名字都必须是 DownVid 的两套命名之一
    for asset in github.assets.iter() {
        let info = downvid_core::asset::classify(&asset.name)
            .unwrap_or_else(|| panic!("产物名认不出来：{}", asset.name));
        assert_eq!(
            info.platform.as_str(),
            asset.os,
            "{} 的平台字段不一致",
            asset.name
        );
    }
}

#[test]
fn records_which_platforms_can_auto_update() {
    // 用「形态齐全」的样例钉住选择规则：
    //   macOS   zip（整包替换）
    //   Windows NSIS 安装器
    //   Linux   AppImage（2.0 的 manual-only 清单里没有它，那时只能手动下载）
    let manifest = Manifest::parse(AUTO_UPDATE_FIXTURE).expect("样例清单必须能被解析");
    let cases = [
        (Platform::Darwin, "universal", true),
        (Platform::Windows, "amd64", true),
        (Platform::Linux, "amd64", true),
    ];
    for (platform, arch, expect_auto) in cases {
        let picked = select_installable(&manifest.assets, platform, arch);
        assert_eq!(
            picked.is_some(),
            expect_auto,
            "{platform}/{arch} 的可自动安装形态与期望不符"
        );
        if let Some(asset) = picked {
            assert!(installable_kind(&asset.name, platform).is_some());
        }
    }
}

#[test]
fn macos_picks_the_zip_not_the_dmg() {
    // dmg 是最容易误选的：它排在前面的可能性很高，装上去只会打开一个窗口。
    let manifest = Manifest::parse(AUTO_UPDATE_FIXTURE).unwrap();
    let picked = select_installable(&manifest.assets, Platform::Darwin, "arm64").unwrap();
    assert_eq!(
        installable_kind(&picked.name, Platform::Darwin),
        Some(InstallKind::Zip),
        "选中的是 {}",
        picked.name
    );
}

#[test]
fn manual_only_manifest_has_nothing_to_auto_install() {
    // 2.0 这类 manual-only 清单（没有 zip / installer.exe / AppImage）：
    // 任何平台都选不出可自动安装的产物，界面应退回「打开下载页」。
    let manual_only = r#"{
      "schema_version": 1,
      "app_id": "com.downvid.downvid",
      "channel": "stable",
      "version": "2.0.0",
      "assets": [
        {"name": "DownVid-mac-universal-2.0.0.dmg", "os": "darwin", "arch": "universal",
         "url": "https://example.com/a.dmg",
         "sha256": "0000000000000000000000000000000000000000000000000000000000000001",
         "size": 100, "format": "dmg"},
        {"name": "DownVid-windows-x64-2.0.0.zip", "os": "windows", "arch": "amd64",
         "url": "https://example.com/b.zip",
         "sha256": "0000000000000000000000000000000000000000000000000000000000000002",
         "size": 100, "format": "zip"},
        {"name": "DownVid-linux-x64-2.0.0.tar.gz", "os": "linux", "arch": "amd64",
         "url": "https://example.com/c.tar.gz",
         "sha256": "0000000000000000000000000000000000000000000000000000000000000003",
         "size": 100, "format": "tar.gz"}
      ]
    }"#;
    let manifest = Manifest::parse(manual_only).expect("样例清单必须能被解析");
    for (platform, arch) in [
        (Platform::Darwin, "universal"),
        (Platform::Windows, "amd64"),
        (Platform::Linux, "amd64"),
    ] {
        assert!(
            select_installable(&manifest.assets, platform, arch).is_none(),
            "{platform}/{arch} 不该从 manual-only 清单里选出自安装产物"
        );
    }
}
