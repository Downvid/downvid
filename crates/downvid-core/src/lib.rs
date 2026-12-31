//! DownVid 的核心逻辑，Rust 迁移的第一批模块。
//!
//! # 当前状态
//!
//! **Go 仍是发布实现**。这里只放已经迁完、并且和 Go 侧行为对齐的纯逻辑：
//!
//! | 模块 | 对应 Go / JS |
//! | --- | --- |
//! | [`appdir`] | `app/internal/appdir`（路径规则，三平台可测） |
//! | [`settings`] | `app/internal/settings`（字段契约 + 原子落盘） |
//! | [`version`] | `app/internal/update/sources.go` 的 `CompareVersions` |
//! | [`asset`] | `selfupdate.go` 的 `ClassifyAsset` / `PickInstallAsset`、`wml.go` 的 `WMLInstallableKind`、`scripts/lib/update-manifest.mjs` |
//! | [`manifest`] | `scripts/lib/update-manifest.mjs` 的 `buildManifest` 的校验部分 |
//! | [`download_args`] | `app/internal/download/ytdlp_args.go`（参数逐字契约） |
//! | [`fetch`] | `app/internal/fetch`（直链分块下载与续传） |
//! | [`history`] | `app/internal/history`（判重、原子落盘、损坏备份） |
//! | [`jsruntime`] | `app/internal/jsruntime`（Node/Deno 候选表与探测） |
//! | [`parse_errors`] | `app/internal/parse/errors.go`（错误分类与脱敏诊断） |
//! | [`parse_formats`] | `app/internal/parse/formats.go`（格式列表与去重） |
//! | [`parse_info`] | `app/internal/parse/parse.go` 的 `buildInfo`（音轨/字幕/歌曲） |
//! | [`parse_run`] | `app/internal/parse/parse.go` 的进程执行与缓存 |
//! | [`progress`] | `app/internal/download/progress_line.go`（进度与换流） |
//! | [`runner`] | `app/internal/download/run.go`（并发上限、进程树、暂停） |
//! | [`update`] | `app/internal/update` 的发现 + 下载 + SHA-256 |
//!
//! # 迁移规则
//!
//! 1. **行为对齐优先于改进**。两边对同一输入必须给出同一答案，否则「哪边对」
//!    会成为每次发版都要吵一次的问题。改进留到切换完成之后。
//! 2. **每个模块都要有能失败的用例**。只测中心点的用例拦不住变异，
//!    项目约定见 `AGENTS.md`。
//! 3. 迁完一个模块之前不要动调用方。Go 侧删代码是最后一步，删早了就没有
//!    可以对照的实现。

pub mod appdir;
pub mod asset;
pub mod download_args;
pub mod envpath;
pub mod fetch;
pub mod history;
pub mod jsruntime;
pub mod manifest;
pub mod parse_errors;
pub mod parse_formats;
pub mod parse_info;
pub mod parse_run;
pub mod progress;
pub mod runner;
pub mod settings;
pub mod update;
pub mod version;
