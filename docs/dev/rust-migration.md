# 迁移到 Rust

> 这份文档记录 2.0 的迁移路线与验收。**迁移已完成**：Go + Wails 不再是发布实现
> （Wails 外壳与已迁完的 Go 包已在 2.0 删除），Rust 核心 + Tauri 外壳是唯一发布形态。
>
> **方向在 [ADR-006](../provenance/decisions.md) 定案**：后端以 Rust 核心为主，
> 保留三块 Go 实现（依赖边车、内建平台解析、插件宿主）作为子进程 / 边车，外壳换 Tauri，
> 前端沿用现有 Svelte（不重写）。

## 目标：Rust 核心 + 三块 Go 子进程，外壳 Tauri

终态是**一个 Tauri 应用**：`downvid-core` 承担解析管道、下载、历史、设置、更新检查；
`downvid-shell` 是外壳；前端仍是 `app/frontend` 的 Svelte 5。
Go 只保留三块（ADR-006）：`backend/` 依赖边车、`app/internal/parse` 的内建平台解析
（抖音 / 快手 + CDP 兜底）、`app/internal/pluginhost`（插件 JS 引擎）。它们由外壳作为子进程 /
边车调用，**不再用 Rust 重写**。2.0 已删除 Wails 外壳与已迁完的 `app/internal/*` 包
（`clipboard` / `image` / `shell` / `update`）。

**唯一必须保住的**是存量用户：设置、下载历史、依赖托管目录的路径一个字都不能变，
更新通道要能在跨架构时把他们安全带到新版本。这部分已经就绪（见下文「契约」）。

## 迁移顺序

先纯逻辑、后 I/O、最后换壳。每一步都能单独验证，且**不改变 Go 的发布行为**。

| 阶段 | 内容 | 验证方式 | 状态 |
| --- | --- | --- | --- |
| 0 | `version` / `asset` / `manifest` | `cargo test` + 与发布脚本对拍 | 完成 |
| 1 | `appdir` / `settings` | 与 Go 侧逐字段、逐路径对拍 | 完成 |
| 2 | 清单检查 + 下载 + SHA-256 校验 | 本地假服务器 7 个用例 + 线上真实清单 | 完成 |
| 3 | `history` / `download_args` / `progress` / `runner` / `fetch` | Go/Rust 对拍 + 真进程测试 + 本地 HTTP 假服务器 | 完成 |
| 4 | `parse` / `jsruntime` | 解析与 jsruntime 已迁并接入界面，对拍通过；插件宿主按 ADR-006 留在 Go，不再迁 | 完成 |
| 5 | 新界面：复用 Svelte 前端 + **Tauri 外壳**（`downvid-shell`） | 与现有界面逐屏对照 | 完成（`backend.ts` 全量切 Tauri 命令 / 事件；依赖边车、`downvid-parse` 内嵌解析 + Cookie、插件宿主、更新下载与安装均接上；2.0.0 发布） |
| 6 | 打包与自更新（代替 Wails 产物） | 三平台真机安装 + 一次自动更新 | 完成（`crates/downvid-shell/build.sh` + `release.yml` 的 `build-tauri`；2.0 按 manual-only 发布；三平台真机验收在发版后跑） |
| 7 | 删除 Wails 外壳与已迁完的 Go 包（三块 Go 实现保留） | 走完「仅手动下载」过渡（见 `release.md`） | 完成（2.0 已删除 `app/*.go`、`wails.json`、`app/build/darwin/Info.plist`、`app/scripts/build.sh` 与 `app/internal/{clipboard,image,shell,update}`；保留三条 Go 子进程 ↔ `backend/`、`app/cmd/downvid-parse`、`app/cmd/downvid-plugins`，以及 CLI / 无头服务共用的 14 个 `app/internal/*` 包） |

迁移期间（阶段 0–4）两套实现**同时存在**：Go 发布，Rust 只跑测试与对拍。任何一步出问题
都不会影响用户。

## 外壳调用的 Go 子进程

Tauri 外壳不把这三块 Go 实现链接进来，而是起子进程、读 JSON / NDJSON（ADR-006）：

| 子进程 | 源码 | 开发构建产物 |
| --- | --- | --- |
| `downvid-deps` | `backend/cmd/downvid-deps` | `backend/build/<os>-<arch>/downvid-deps`（`crates/downvid-shell/build.sh` 编到 `crates/downvid-shell/binaries/`；`app/scripts/build-cli.sh` 编到 `app/internal/sidecar/bin/` 供 CLI 内嵌） |
| `downvid-plugins` | `app/cmd/downvid-plugins` | `backend/build/<os>-<arch>/downvid-plugins`：`cd app && go build -o ../backend/build/<os>-<arch>/downvid-plugins ./cmd/downvid-plugins` |
| `downvid-parse` | `app/cmd/downvid-parse` | `backend/build/<os>-<arch>/downvid-parse`：`cd app && go build -o ../backend/build/<os>-<arch>/downvid-parse ./cmd/downvid-parse` |

`<os>` 用 Go 命名（`darwin` / `linux` / `windows`），`<arch>` 是 `arm64` / `amd64`。
定位顺序：环境变量 `DOWNVID_DEPS_BIN` / `DOWNVID_PLUGINS_BIN` / `DOWNVID_PARSE_BIN` → 可执行文件同目录 → 上面的开发路径。
发布时 `crates/downvid-shell/build.sh` 把它们编成 `crates/downvid-shell/binaries/<name>-<target-triple>`，
由 Tauri 的 `externalBin` 打进包里。

## 必须守住的契约

这些是跨版本兼容的底线，任何一个改了都会让存量用户静默收不到更新。

| 契约 | 位置 | 改了会怎样 |
| --- | --- | --- |
| 产物名 `DownVid-<platform>-<arch>-<version>.<ext>` | `crates/downvid-core/src/asset.rs`、`scripts/lib/update-manifest.mjs`（1.x 的 `wml.go` 已删除，仅作历史参考） | 新客户端匹配不到产物 |
| macOS 只认 `.zip`、Windows 只认 `-installer.exe`、Linux 只认 `.AppImage` | `crates/downvid-core/src/asset.rs::installable_kind` | 下到装不上的包 |
| 清单 schema（`schema_version: 1`、`app_id`、每产物 SHA-256） | `crates/downvid-core/src/manifest.rs` | 下载校验失败 |
| 状态目录 `~/.downvid/`（settings / runtime / history） | 阶段 1 | 用户设置与下载历史清零 |
| 进度模板字段顺序（`|` 分隔 7 段） | `docs/dev/dependency-parameters.md` | 进度条乱跳 |
| 更新源三份 static 清单 | `crates/downvid-core/src/update.rs`（`GITHUB_MANIFESTS`）、`docs/release.md`（1.x 的 `wml.go` 已删除） | 检查更新失败 |

## 已知的坑

### 1. 版本比较不是 SemVer

现有 `CompareVersions` 只按数字段比较：`1.16.0-beta.1` 会被判成**比 1.16.0 新**。
Rust 版迁移时**照抄**了这个行为（`crates/downvid-core/src/version.rs` 的测试钉住了它）。
1.x 的 Go 更新源实现（`sources.go` / `wmlUpdate` 比较器）已随 2.0 清理删除。

做 beta 通道时改 Rust 侧比较器与清单生成脚本（`scripts/lib/update-manifest.mjs`），
并保证两边对预发布版本的处理一致，否则 beta 用户会收到「降级」提示。

### 2. Linux 自动更新依赖 AppImage

2.0 按 manual-only 只出 dmg / zip / tar.gz / deb（不出 AppImage）；2.1 起恢复自动安装形态后，
只有 AppImage 能在运行时替换自己（通过 `APPIMAGE` 环境变量定位原文件）。deb / rpm 走包管理器升级，
tar.gz 需手动替换。旧版本只出 tar.gz/deb 时的「只能打开下载页」行为已按发布形态更新。

### 3. 产物名有两套

旧名 `DownVid-Wails-*` 会被已发布的 v1 客户端识别；新名不带框架名。2.0 起只出带新名的一套，
且是 manual-only 形态（见 `release.md` 的「换框架（兼容迁移）」）；旧名规则只留在清单生成脚本里，
供存量 v1 客户端识别。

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

## 不做什么（迁移期约束，已完成）

- 不在迁完之前删 Go 代码：没有对照实现，对拍就失去意义。
- 不重写 Go 有优势的三块（ADR-006）：依赖边车、内建平台解析、插件宿主。
- 不在同一个提交里同时改「语言」和「行为」。行为改动单独发版，否则出问题无法归因。
- 不为「更纯粹的 Rust」重写已经稳定的算法（路径归一化、文件名清洗），
  照搬并用同一批 fixture 验证，比重新设计安全。
- 不在迁移期改用户可见行为。行为改动和语言迁移混在一起时，出问题无法归因。
