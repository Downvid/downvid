//! 把 fixture 里每个直链状态用例的结果打到 stdout，供
//! `scripts/crosscheck-direct-state.mjs` 与 Go 侧逐项比较。
//!
//! 输入是仓库里的 `tests/fixtures/direct-state.json`：两边读同一份，用例不会分叉。

use downvid_core::fetch::{
    Checkpoint, Resource, can_resume_direct, create_direct_segments, matches_direct_range,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    kind: String,
    #[serde(default)]
    total: i64,
    #[serde(default)]
    connections: i64,
    #[serde(default)]
    checkpoint: serde_json::Value,
    resource: Option<Resource>,
    #[serde(default, rename = "fileSize")]
    file_size: i64,
    header: Option<String>,
    #[serde(default)]
    start: i64,
    #[serde(default)]
    end: i64,
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tests/fixtures/direct-state.json".to_string());
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!("读取 fixture 失败（{path}）：{err}");
    });
    let fixture: Fixture = serde_json::from_str(&raw).expect("fixture 不是合法 JSON");

    let mut out = Vec::with_capacity(fixture.cases.len());
    for case in &fixture.cases {
        match case.kind.as_str() {
            "segments" => {
                let segments = create_direct_segments(case.total, case.connections);
                out.push(serde_json::json!({
                    "name": case.name,
                    "kind": case.kind,
                    "segments": segments,
                }));
            }
            "resume" => {
                let resumable = serde_json::from_value::<Checkpoint>(case.checkpoint.clone())
                    .ok()
                    .and_then(|saved| {
                        case.resource.as_ref().and_then(|resource| {
                            can_resume_direct(&saved, resource, case.file_size)
                        })
                    })
                    .is_some();
                out.push(serde_json::json!({
                    "name": case.name,
                    "kind": case.kind,
                    "resumable": resumable,
                }));
            }
            "range" => {
                let header = case.header.as_deref().unwrap_or("");
                out.push(serde_json::json!({
                    "name": case.name,
                    "kind": case.kind,
                    "matches": matches_direct_range(header, case.start, case.end, case.total),
                }));
            }
            other => panic!("未知 kind={other}"),
        }
    }
    println!("{}", serde_json::to_string_pretty(&out).unwrap());
}
