//! 输出 fixture 每个用例的结果，供 `crosscheck-jsruntime.mjs` 与 Go 比较。

use std::collections::BTreeMap;

use downvid_core::jsruntime::{
    Entry, Env, Goos, Kind, candidates, looks_like_node, supported_version,
};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    kind: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    goos: Option<String>,
    #[serde(default)]
    vars: BTreeMap<String, String>,
    #[serde(default)]
    home: String,
    #[serde(default)]
    dirs: BTreeMap<String, Vec<DirEntry>>,
    #[serde(default)]
    runtime: String,
    #[serde(default)]
    output: String,
    #[serde(default)]
    path: String,
}

#[derive(Deserialize)]
struct DirEntry {
    #[serde(rename = "Name")]
    name: String,
    #[serde(rename = "IsDir")]
    is_dir: bool,
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "tests/fixtures/jsruntime.json".to_string());
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!("读取 fixture 失败（{path}）：{err}");
    });
    let fixture: Fixture = serde_json::from_str(&raw).expect("fixture 不是合法 JSON");

    let rows: Vec<serde_json::Value> = fixture
        .cases
        .iter()
        .map(|case| {
            let mut row = serde_json::json!({ "name": case.name, "kind": case.kind });
            match case.kind.as_str() {
                "candidates" => {
                    let goos = match case.goos.as_deref() {
                        Some("windows") => Goos::Windows,
                        Some("darwin") => Goos::Darwin,
                        _ => Goos::Linux,
                    };
                    let env = Env {
                        goos,
                        vars: Some(case.vars.clone()),
                        home: Some(case.home.clone()),
                        dirs: Some(
                            case.dirs
                                .iter()
                                .map(|(dir, entries)| {
                                    (
                                        dir.clone(),
                                        entries
                                            .iter()
                                            .map(|e| Entry {
                                                name: e.name.clone(),
                                                is_dir: e.is_dir,
                                            })
                                            .collect(),
                                    )
                                })
                                .collect(),
                        ),
                    };
                    row["candidates"] =
                        serde_json::to_value(candidates(&env)).expect("候选表可序列化");
                }
                "version" => {
                    let kind = if case.runtime == "deno" {
                        Kind::Deno
                    } else {
                        Kind::Node
                    };
                    row["version"] =
                        serde_json::Value::String(supported_version(kind, &case.output));
                }
                "looks-like-node" => {
                    row["looksLikeNode"] = serde_json::Value::Bool(looks_like_node(&case.path));
                }
                other => panic!("未知 kind={other}"),
            }
            row
        })
        .collect();

    println!("{}", serde_json::to_string_pretty(&rows).unwrap());
}
