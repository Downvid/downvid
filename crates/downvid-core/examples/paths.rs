//! 把路径规则的结果打到 stdout，供 `scripts/crosscheck-settings.mjs` 对拍。
//!
//! 读的是**当前进程环境**（HOME / APPDATA / XDG_CONFIG_HOME / DOWNVID_HOME），
//! 与 Go 侧 `appdir` 同一套输入。只对当前平台有意义——跨平台的规则由单元测试
//! 用注入的 `Env` 覆盖。

use std::path::Path;

use downvid_core::appdir::Env;

fn main() {
    let env = Env::from_process();
    let user_data = env.user_data();
    let as_str = |p: &Path| p.to_string_lossy().to_string();

    // 顺序固定：脚本按键名比较，不依赖 JSON 顺序
    println!("home\t{}", as_str(&env.home()));
    println!("userData\t{}", as_str(&user_data));
    println!("downloads\t{}", as_str(&env.downloads_dir()));
    println!("settings\t{}", as_str(&env.settings_path(&user_data)));
    println!("parseCache\t{}", as_str(&env.parse_cache_dir(&user_data)));
    println!("history\t{}", as_str(&env.history_path(Some(&user_data))));
    println!(
        "managedBin\t{}",
        as_str(&env.managed_bin_dir(Some(&user_data)))
    );
}
