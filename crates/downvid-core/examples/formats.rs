//! 把 fixture 的每个用例转成格式列表，供 `crosscheck-parse-formats.mjs` 与 Go 比较。

use downvid_core::parse_formats::{FmtInfo, build_video_formats_with_manifests};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    #[serde(rename = "Name")]
    name: String,
    #[serde(default, rename = "IsYouTube")]
    is_youtube: bool,
    #[serde(default, rename = "AllowYoutubeManifests")]
    allow_youtube_manifests: bool,
    #[serde(rename = "Info")]
    info: FmtInfo,
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tests/fixtures/parse-formats.json".to_string());
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!("读取 fixture 失败（{path}）：{err}");
    });
    let fixture: Fixture = serde_json::from_str(&raw).expect("fixture 不是合法 JSON");

    let rows: Vec<serde_json::Value> = fixture
        .cases
        .iter()
        .map(|case| {
            let formats = build_video_formats_with_manifests(
                &case.info,
                case.is_youtube,
                case.allow_youtube_manifests,
            );
            serde_json::json!({ "name": case.name, "formats": formats })
        })
        .collect();

    println!("{}", serde_json::to_string_pretty(&rows).unwrap());
}
