//! 把产物名分类结果打到 stdout，供 `scripts/crosscheck-update-rules.mjs` 对拍。
//!
//! 输出是制表符分隔的固定字段，**不要改格式**：脚本按列比较，
//! 改列数会让对拍静默通过（字段全空）。
//!
//! 用法：产物名从 stdin 逐行读入。
//!
//! ```text
//! echo "DownVid-mac-universal-2.0.0.zip" | cargo run -q -p downvid-core --example classify
//! ```

use std::io::{self, BufRead};

use downvid_core::asset::{Platform, classify, installable_kind};

fn main() {
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let name = line.expect("读取 stdin 失败");
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        match classify(name) {
            None => println!("{name}\t-\t-\t-\t-"),
            Some(info) => {
                let kind = |platform| match installable_kind(name, platform) {
                    Some(kind) => format!("{kind:?}"),
                    None => "-".to_string(),
                };
                println!(
                    "{name}\t{}\t{}\t{}\t{}/{}/{}",
                    info.platform.as_str(),
                    info.arch,
                    info.format.as_deref().unwrap_or("-"),
                    kind(Platform::Darwin),
                    kind(Platform::Windows),
                    kind(Platform::Linux),
                );
            }
        }
    }
}
