# 迁移到 Rust

> 这份文档是**路线图**，不是承诺。Go + Wails 仍是当前发布实现；Rust 侧只放
> 已经迁完、并且能和现有实现逐项对照的模块。

## 目标：全 Rust，前端也重写

不是「Go 换壳」。终态是**一个 Rust 应用**：后端、进程管理、更新、插件宿主全部
Rust，界面也不再是 Svelte 运行时。Go 与 Wails 在 2.x 期间逐步退场。

代价要说清楚：`app/internal/*` 约 1.5 万行代码（另 1.4 万行测试）加上 `backend/`
4000 行要重写；`app/frontend` 约 1.76 万行要重建；插件协议要换 JS 引擎
（`mygo-plugin` / `moejs` → `rquickjs` / `boa`），现有第三方插件需要重新适配。

**唯一必须保住的**是存量用户：设置、下载历史、依赖托管目录的路径一个字都不能变，
更新通道要能在跨架构时把他们安全带到新版本。这部分已经就绪（见下文「契约」）。

代价要说清楚：`app/internal/*` 约 2.9 万行（含测试）、`backend/` 4000 行要重写；
插件协议要换 JS 引擎，现有第三方插件需要重新适配。

## 迁移顺序

先纯逻辑、后 I/O、最后换壳。每一步都能单独验证，且**不改变 Go 的发布行为**。

| 阶段 | 内容 | 验证方式 | 状态 |
| --- | --- | --- | --- |
| 0 | `version` / `asset` / `manifest` | `cargo test` + 与发布脚本对拍 | 完成 |
| 1 | `appdir` / `settings` | 与 Go 侧逐字段、逐路径对拍 | 完成 |
| 2 | 清单检查 + 下载 + SHA-256 校验 | 本地假服务器 7 个用例 + 线上真实清单 | 完成 |
| 3 | `history` / `download_args` / `progress` / `runner` / `fetch` | Go/Rust 对拍 + 真进程测试 + 本地 HTTP 假服务器 | 完成 |
| 4 | `parse` / `jsruntime` / `pluginhost` | 解析与 jsruntime 已迁并接入界面；插件宿主待做 | 进行中 |
| 5 | 新界面：复用 Svelte 前端 + **Tauri 外壳**（`downvid-shell`） | 与现有界面逐屏对照 | 进行中（`backend.ts` 已切 Tauri 命令/事件适配；插件宿主、依赖下载、更新安装尚未迁移） |
| 6 | 打包与自更新（代替 Wails 产物） | 三平台真机安装 + 一次自动更新 | 待做 |
| 7 | 删除 Go 与 Svelte | 走完「仅手动下载」过渡（见 `release.md`） | 待做 |

阶段 2–4 期间两套实现**同时存在**：Go 发布，Rust 只跑测试与对拍。任何一步出问题
都不会影响用户。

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

### 2. Linux 自动更新依赖 AppImage

发布流程现在同时产出 AppImage / tar.gz / deb / rpm；只有 AppImage 能在运行时
替换自己（通过 `APPIMAGE` 环境变量定位原文件）。deb / rpm 走包管理器升级，
tar.gz 需手动替换。旧版本只出 tar.gz/deb 时的「只能打开下载页」行为已过时，
相关测试断言需要随发布形态更新。

### 3. 产物名有两套

旧名 `DownVid-Wails-*` 会被已发布的 v1 客户端识别；新名不带框架名。过渡期两套
同时发布，见 `release.md` 的「换框架（兼容迁移）」。

## 对拍

同一条规则在迁移期有两三份实现，**必须**一起改并跑对拍。只测自己那一份的单元测试
发现不了这类分叉——它们不报错，只让用户的历史/设置/更新悄悄失效。

```bash
node scripts/crosscheck-update-rules.mjs   # 产物名规则：JS / Rust
node scripts/crosscheck-settings.mjs       # 设置归一化 + 路径规则：Go / Rust
node scripts/crosscheck-direct-state.mjs   # 直链分段 + 续传判定：Go / Rust
```

后者有两次变异验证：把 Rust 的 `maxConnections` 上限从 16 改成 15、把 `.downvid`
改成 `.downvid2`，对拍都会红——说明它真的在比较而不是恒过。

## 不做什么

- 不在迁完之前删 Go 代码：没有对照实现，对拍就失去意义。
- 不在同一个提交里同时改「语言」和「行为」。行为改动单独发版，否则出问题无法归因。
- 不为「更纯粹的 Rust」重写已经稳定的算法（路径归一化、文件名清洗），
  照搬并用同一批 fixture 验证，比重新设计安全。
- 不在迁移期改用户可见行为。行为改动和语言迁移混在一起时，出问题无法归因。
