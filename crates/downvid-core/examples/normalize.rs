//! 把归一化后的设置打到 stdout，供 `scripts/crosscheck-settings.mjs` 对拍。
//!
//! 输入从 stdin 读，输出是 `serde_json::to_string_pretty` 的结果——
//! 与 Go 的 `json.MarshalIndent(…, "", "  ")` 逐字节可比。

use std::io::Read;

use downvid_core::settings::Settings;

fn main() {
    let mut raw = String::new();
    std::io::stdin()
        .read_to_string(&mut raw)
        .expect("读取 stdin 失败");

    let parsed: Settings = serde_json::from_str(&raw).expect("输入不是合法设置 JSON");
    let normalized = parsed.normalize();
    println!("{}", serde_json::to_string_pretty(&normalized).unwrap());
}
