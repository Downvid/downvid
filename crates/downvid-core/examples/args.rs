//! 把 fixture 里每个用例的 argv 打到 stdout，供 `scripts/crosscheck-download-args.mjs`
//! 与 Go 侧逐元素比较。
//!
//! 输入与 Go 侧是**同一份** `tests/fixtures/download-args.json`：两边读一处，
//! 用例不会悄悄分叉。

use std::path::PathBuf;

use downvid_core::download_args::{Acceleration, AudioTrack, BuildContext, Options, build_args};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "OutputDir")]
    output_dir: String,
    #[serde(rename = "Options")]
    options: CaseOptions,
    #[serde(default, rename = "Context")]
    context: CaseContext,
}

/// 与 Go 的 `Options` 一一对应（键名用 Go 的 JSON 名）。
#[derive(Deserialize, Default)]
struct CaseOptions {
    #[serde(default, rename = "TaskID")]
    task_id: String,
    #[serde(default, rename = "URL")]
    url: String,
    #[serde(default, rename = "FormatID")]
    format_id: String,
    #[serde(default, rename = "DownloadMode")]
    download_mode: String,
    #[serde(default, rename = "HasAudio")]
    has_audio: bool,
    #[serde(default, rename = "AudioTrack")]
    audio_track: Option<CaseTrack>,
    #[serde(default, rename = "Subtitles")]
    subtitles: Vec<String>,
    #[serde(default, rename = "AutoSubtitles")]
    auto_subtitles: Vec<String>,
    #[serde(default, rename = "Proxy")]
    proxy: String,
    #[serde(default, rename = "FilenameTmpl")]
    filename_template: String,
    #[serde(default, rename = "Acceleration")]
    acceleration: Option<CaseAcceleration>,
}

#[derive(Deserialize)]
struct CaseTrack {
    #[serde(rename = "FormatID")]
    format_id: String,
    #[serde(default, rename = "Language")]
    language: String,
    #[serde(default, rename = "IsM3u8")]
    is_m3u8: bool,
}

#[derive(Deserialize)]
struct CaseAcceleration {
    #[serde(default, rename = "Enabled")]
    enabled: Option<bool>,
    #[serde(default, rename = "MaxConnections")]
    max_connections: i64,
}

#[derive(Deserialize, Default)]
struct CaseContext {
    #[serde(default, rename = "Aria2Path")]
    aria2_path: String,
    #[serde(default, rename = "FfmpegLocation")]
    ffmpeg_location: String,
    #[serde(default, rename = "JSRuntime")]
    js_runtime: Option<CaseRuntime>,
    #[serde(default, rename = "ExtractorArgs")]
    extractor_args: Vec<String>,
}

#[derive(Deserialize)]
struct CaseRuntime {
    #[serde(rename = "Kind")]
    kind: String,
    #[serde(rename = "Path")]
    path: String,
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tests/fixtures/download-args.json".to_string());
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!("读取 fixture 失败（{path}）：{err}");
    });
    let fixture: Fixture = serde_json::from_str(&raw).expect("fixture 不是合法 JSON");

    let mut out = Vec::with_capacity(fixture.cases.len());
    for case in &fixture.cases {
        let options = Options {
            task_id: case.options.task_id.clone(),
            url: case.options.url.clone(),
            format_id: case.options.format_id.clone(),
            // Go 的零值是 ""，而 Go 侧把 "" 当 video 处理（DownloadMode != "audio"/"subtitle"）
            download_mode: if case.options.download_mode.is_empty() {
                "video".to_string()
            } else {
                case.options.download_mode.clone()
            },
            has_audio: case.options.has_audio,
            audio_track: case.options.audio_track.as_ref().map(|track| AudioTrack {
                format_id: track.format_id.clone(),
                language: track.language.clone(),
                is_m3u8: track.is_m3u8,
            }),
            subtitles: case.options.subtitles.clone(),
            auto_subtitles: case.options.auto_subtitles.clone(),
            proxy: case.options.proxy.clone(),
            filename_template: case.options.filename_template.clone(),
            acceleration: case.options.acceleration.as_ref().map(|acc| Acceleration {
                enabled: acc.enabled,
                max_connections: acc.max_connections,
            }),
        };

        let ctx = BuildContext {
            aria2_path: case.context.aria2_path.clone(),
            ffmpeg_location: case.context.ffmpeg_location.clone(),
            js_runtime: case
                .context
                .js_runtime
                .as_ref()
                .map(|rt| (rt.kind.clone(), rt.path.clone())),
            extractor_args: case.context.extractor_args.clone(),
        };

        let args = build_args(&options, &PathBuf::from(&case.output_dir), &ctx);
        out.push(serde_json::json!({ "name": case.name, "args": args }));
    }

    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}
