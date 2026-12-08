//! 对真实环境跑一次 JS 运行时探测，验证候选表能在本机找到东西。

use downvid_core::jsruntime::{Env, Kind, candidates, check, describe};

fn main() {
    let env = Env::from_process();
    let list = candidates(&env);
    let nodes = list.iter().filter(|c| c.kind == Kind::Node).count();
    let denos = list.len() - nodes;
    println!("候选：{} 条（node {} / deno {}）", list.len(), nodes, denos);

    let info = check(&env);
    println!("探测结果：{}", describe(&info));
    if !info.available {
        for candidate in list.iter().take(10) {
            println!("  · {} {}", candidate.kind.as_str(), candidate.path);
        }
    }
}
