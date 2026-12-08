//! 对真实清单跑一次更新检查。
//!
//! 用法：cargo run -p downvid-core --example check [当前版本]
//!
//! 存在的意义：单元测试用的是本地假服务器，只能证明「逻辑对」；这个例子证明
//! **线上那三份地址真的能读、能解析、能选出当前平台的产物**。

use downvid_core::update::{self, CheckOptions};

fn main() {
    let current = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "1.14.1".to_string());
    let options = CheckOptions::new(current);

    match update::check(&options) {
        Ok(result) => {
            println!("当前版本：{}", result.current_version);
            println!("最新版本：{}", result.latest_version);
            println!("来源：{:?}", result.source);
            println!("有新版：{}", result.available);
            println!("不完整：{}", result.incomplete);
            if !result.failed_sources.is_empty() {
                println!("失败源：{:#?}", result.failed_sources);
            }
            match &result.asset {
                Some(asset) => println!(
                    "选中产物：{}（{} 字节，sha256 {}…）",
                    asset.name,
                    asset.size,
                    &asset.sha256[..8.min(asset.sha256.len())]
                ),
                None => println!("选中产物：无（当前平台只能手动下载）"),
            }
        }
        Err(err) => {
            eprintln!("检查失败：{err}");
            std::process::exit(1);
        }
    }
}
