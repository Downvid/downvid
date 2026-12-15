use std::fs;
use std::path::Path;

fn main() {
    // 版本号以仓库根 package.json 为唯一来源：前端用它，Tauri 外壳的
    // get_version / 更新检查也必须用同一个值，否则本地预览会把当前版本
    // 当成旧版本而弹出「发现新版本」。
    let manifest_path = Path::new("../../package.json");
    println!("cargo:rerun-if-changed={}", manifest_path.display());
    if let Ok(raw) = fs::read_to_string(manifest_path) {
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(version) = value.get("version").and_then(|v| v.as_str()) {
                if !version.trim().is_empty() {
                    println!("cargo:rustc-env=DOWNVID_APP_VERSION={version}");
                }
            }
        }
    }
    tauri_build::build()
}
