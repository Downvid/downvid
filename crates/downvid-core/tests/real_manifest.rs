//! 用**仓库里真实的清单**做一次端到端选择，而不是手写的小样例。
//!
//! 手写样例只能证明「我以为的格式能解析」；真实清单才能暴露「生成脚本改了字段、
//! 或者产物名换了写法」这类问题。fixture 是 `include_str!` 进来的：编译期就绑定，
//! 不会因为工作目录不同而在 CI 上静默跳过。

use downvid_core::asset::{InstallKind, Platform, installable_kind, select_installable};
use downvid_core::manifest::Manifest;

const GITHUB_MANIFEST: &str = include_str!("../../../website/updates/manifest.github.json");
const GITEE_MANIFEST: &str = include_str!("../../../website/updates/manifest.gitee.json");

#[test]
fn parses_the_manifests_we_actually_publish() {
    let github = Manifest::parse(GITHUB_MANIFEST).expect("GitHub 清单必须能被解析");
    let gitee = Manifest::parse(GITEE_MANIFEST).expect("Gitee 清单必须能被解析");

    // 三份清单覆盖同一批产物形态，名称必须是 DownVid 的两套命名之一
    for asset in github.assets.iter().chain(gitee.assets.iter()) {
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
    // 发布不完整（缺某平台的可安装形态）时，那个平台的用户只能手动下载。
    // 这条断言把现状钉住，而不是假装三个平台都能自动更新：
    //
    //   macOS   zip（整包替换）
    //   Windows NSIS 安装器
    //   Linux   **没有** —— 发布流程只出 tar.gz / deb，两者都不能静默替换。
    //
    // 所以 Linux 用户每次更新都要自己下载重装。补 AppImage 打包是已知待办，
    // 补上之后把这里第三个 case 的期望改成 Some 即可。
    let manifest = Manifest::parse(GITHUB_MANIFEST).unwrap();
    let cases = [
        (Platform::Darwin, "universal", true),
        (Platform::Windows, "amd64", true),
        (Platform::Linux, "amd64", false),
    ];
    for (platform, arch, expect_auto) in cases {
        let picked = select_installable(&manifest.assets, platform, arch);
        assert_eq!(
            picked.is_some(),
            expect_auto,
            "{platform}/{arch} 的可自动安装形态与现状不符"
        );
        if let Some(asset) = picked {
            assert!(installable_kind(&asset.name, platform).is_some());
        }
    }
}

#[test]
fn macos_picks_the_zip_not_the_dmg() {
    // dmg 是最容易误选的：它排在前面的可能性很高，装上去只会打开一个窗口。
    let manifest = Manifest::parse(GITHUB_MANIFEST).unwrap();
    let picked = select_installable(&manifest.assets, Platform::Darwin, "arm64").unwrap();
    assert_eq!(
        installable_kind(&picked.name, Platform::Darwin),
        Some(InstallKind::Zip),
        "选中的是 {}",
        picked.name
    );
}
