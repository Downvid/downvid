//! 对真实链接跑一次解析，验证整条链路（起进程 → JSON → 格式列表）。
//!
//! 用法：cargo run -p downvid-core --example parse -- <url>
//!
//! 单元测试用的是手写 JSON 与假 yt-dlp，只能证明「逻辑对」；这个例子证明
//! **真的能解析线上链接**。

use std::time::Duration;

use downvid_core::parse_run::{ParseOptions, parse};

fn main() {
    let url = std::env::args().nth(1).unwrap_or_else(|| {
        eprintln!("用法：cargo run -p downvid-core --example parse -- <url>");
        std::process::exit(2);
    });
    let ytdlp = std::env::var("YTDLP").unwrap_or_else(|_| "yt-dlp".to_string());

    let cache_dir = std::env::temp_dir().join("downvid-parse-example");
    let mut options = ParseOptions::new(ytdlp, &url, &cache_dir);
    options.timeout = Duration::from_secs(90);

    // 与界面同一条路径：YouTube 才探测并带上 JS 运行时
    let runtime = downvid_core::jsruntime::check(&downvid_core::jsruntime::Env::from_process());
    if runtime.available {
        println!("JS 运行时：{} {}", runtime.name, runtime.version);
        options.js_runtime = Some(downvid_core::parse_run::JsRuntime {
            kind: runtime.kind.clone(),
            path: runtime.path.clone(),
        });
    } else {
        println!("JS 运行时：未找到");
    }

    match parse(&options) {
        Ok(outcome) => {
            let info = outcome.info;
            println!("标题：{}", info.title);
            println!("作者：{}", info.uploader);
            println!("时长：{:.0} 秒", info.duration);
            println!("视频格式：{} 个", info.formats.len());
            for format in info.formats.iter().take(5) {
                println!(
                    "  - {} / {} / {} 字节{}",
                    format.format_id,
                    format.quality,
                    format.filesize,
                    if format.has_audio {
                        "（含音轨）"
                    } else {
                        ""
                    }
                );
            }
            println!("音频格式：{} 个", info.audio_formats.len());
            println!("字幕：{} 条", info.subtitles.len());
            println!("自动字幕：{} 条", info.automatic_captions.len());
            if let Some(music) = &info.music {
                println!("歌曲：{} - {}", music.artist, music.track);
            }
            println!("缓存文件：{}", outcome.cache_file.display());
        }
        Err(err) => {
            eprintln!("解析失败：{}", err.message);
            eprintln!("类别：{}", err.kind.as_str());
            eprintln!("--- 诊断 ---\n{}", err.diagnostic);
            std::process::exit(1);
        }
    }
}
