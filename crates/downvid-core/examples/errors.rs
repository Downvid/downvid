//! 把 fixture 里每段输出的分类打到 stdout，供 `crosscheck-parse-errors.mjs` 与 Go 比较。

use downvid_core::parse_errors::{classify, classify_for_url};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "Raw")]
    raw: String,
    #[serde(default, rename = "URL")]
    url: String,
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tests/fixtures/parse-errors.json".to_string());
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!("读取 fixture 失败（{path}）：{err}");
    });
    let fixture: Fixture = serde_json::from_str(&raw).expect("fixture 不是合法 JSON");

    let rows: Vec<serde_json::Value> = fixture
        .cases
        .iter()
        .map(|case| {
            let kind = if case.url.is_empty() {
                classify(&case.raw)
            } else {
                classify_for_url(&case.raw, &case.url)
            };
            serde_json::json!({ "name": case.name, "kind": kind.as_str() })
        })
        .collect();

    println!("{}", serde_json::to_string_pretty(&rows).unwrap());
}
