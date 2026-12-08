# 迁移到 Rust

> 这份文档是**路线图**，不是承诺。Go + Wails 仍是当前发布实现；Rust 侧只放
> 已经迁完、并且能和现有实现逐项对照的模块。

## 为什么迁

维护成本集中在三处：Wails 绑定层（`backend.ts` 1161 行 + `app/app.go` 29 个方法）、
插件宿主的 JS 引擎依赖（`mygo-plugin` / `moejs`），以及跨平台进程管理
（进程树、隐藏控制台、路径候选表）。Rust 侧对应的是 Tauri + 显式进程管理，
依赖更少、发布物更小。

代价要说清楚：`app/internal/*` 约 2.9 万行（含测试）、`backend/` 4000 行要重写；
插件协议要换 JS 引擎，现有第三方插件需要重新适配。

## 迁移顺序

先纯逻辑、后 I/O、最后换壳。每一步都能单独验证，且**不改变 Go 的发布行为**。

| 阶段 | 内容 | 验证方式 |
| --- | --- | --- |
| 0（已完成） | `version` / `asset` / `manifest` | `cargo test` + 与发布脚本对拍 |
| 1 | `appdir`、`settings`（读写 `~/.downvid/settings.json`） | 用真实 settings 文件做 fixture |
| 2 | 清单检查 + 下载 + SHA-256 校验（`update` 的网络部分） | 对着 `website/updates/*.json` 跑真实链路 |
| 3 | `history`、`fetch`、`download`（进程管理与进度解析） | 与 Go 侧共用同一批进度样本 |
| 4 | `parse`、`jsruntime`、`pluginhost` | 插件协议重设计，单独出文档 |
| 5 | 换壳：Tauri 2 + 现有 Svelte 前端 | 三平台真机冒烟 |
| 6 | 删除 Go 实现 | 走完换框架的「仅手动下载」过渡（见 `release.md`） |

阶段 0–4 期间两套实现**同时存在**：Go 发布，Rust 只跑测试。这样任何一步出问题
都不会影响用户。

## 必须守住的契约

这些是跨版本兼容的底线，任何一个改了都会让存量用户静默收不到更新。

| 契约 | 位置 | 改了会怎样 |
| --- | --- | --- |
| 产物名 `DownVid-<platform>-<arch>-<version>.<ext>` | `asset.rs`、`update-manifest.mjs`、`wml.go` | 新客户端匹配不到产物 |
| macOS 只认 `.zip`、Windows 只认 `-installer.exe`、Linux 只认 `.AppImage` | `asset.rs::installable_kind` | 下到装不上的包 |
| 清单 schema（`schema_version: 1`、`app_id`、每产物 SHA-256） | `manifest.rs` | 下载校验失败 |
| 状态目录 `~/.downvid/`（settings / runtime / history） | 阶段 1 | 用户设置与下载历史清零 |
| 进度模板字段顺序（`|` 分隔 7 段） | `docs/dev/dependency-parameters.md` | 进度条乱跳 |
| 更新源三份 static 清单 | `wml.go`、`release.md` | 检查更新失败 |

## 已知的坑

### 1. 版本比较不是 SemVer

现有 `CompareVersions` 只按数字段比较：`1.16.0-beta.1` 会被判成**比 1.16.0 新**。
Rust 版目前**照抄**这个行为（`version.rs` 的测试钉住了它），因为迁移期间两边必须
一致。

做 beta 通道时要一起改三处：`version.rs`、`sources.go`、以及 `wmlUpdate` 自己的
比较器。改的顺序必须是「先双写、后切换」，否则 beta 用户会收到「降级」提示。

### 2. Linux 目前没有自动更新

发布流程只出 `tar.gz` / `deb`，两者都不能在运行时替换自己。所以 Linux 用户的
更新按钮永远是「打开下载页面」。补 AppImage 打包之后才能自动更新，
`crates/downvid-core/tests/real_manifest.rs` 里钉住了这个现状。

### 3. 产物名有两套

旧名 `DownVid-Wails-*` 会被已发布的 v1 客户端识别；新名不带框架名。过渡期两套
同时发布，见 `release.md` 的「换框架（兼容迁移）」。

## 对拍

改产物名规则或版本比较时，三份实现（JS / Go / Rust）必须一起改，并跑：

```bash
node scripts/crosscheck-update-rules.mjs
```

它把同一批产物名分别喂给发布脚本与 Rust，逐列比较 `os / arch / format / 可安装形态`。
只测自己那一份的单元测试发现不了这类分叉。

## 不做什么

- 不在迁完之前删 Go 代码：没有对照实现，对拍就失去意义。
- 不为「更纯粹的 Rust」重写已经稳定的算法（路径归一化、文件名清洗），
  照搬并用同一批 fixture 验证，比重新设计安全。
- 不在迁移期改用户可见行为。行为改动和语言迁移混在一起时，出问题无法归因。
