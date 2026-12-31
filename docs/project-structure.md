# 项目结构

```
downvid/
├── crates/
│   ├── downvid-core/        # Rust 核心：解析管道、下载、直链、历史、设置、更新检查
│   └── downvid-shell/       # Tauri 桌面外壳：命令层、三条 Go 子进程接线、打包
├── app/                     # Go 侧（CLI / 无头服务 / 三条 sidecar）+ Svelte 5 前端
│   ├── internal/            # 14 个零耦合 Go 业务包（各自独立可测）
│   ├── frontend/            # Svelte 5 + Vite 渲染进程（独立包，单独装依赖）
│   ├── scripts/build-cli.sh # CLI 构建入口（把依赖边车编进 CLI）
│   ├── scripts/prepare-embed-dir.sh # 为 Tauri frontendDist 准备占位目录
│   ├── cmd/downvid-server/  # 无头模式入口（HTTP + WebSocket RPC）
│   ├── cmd/downvid/         # 命令行下载器（复用设置与 ~/.downvid 依赖）
│   ├── cmd/downvid-plugins/ # Tauri 外壳的插件宿主子进程
│   └── cmd/downvid-parse/   # Tauri 外壳的内嵌解析 + Cookie 子进程
├── backend/                 # Go 依赖边车（探测 + 下载 yt-dlp / ffmpeg / aria2c）
│   ├── cmd/downvid-deps/    # 入口：detect / fetch 两个子命令
│   └── internal/
│       ├── probe/           # 执行二进制并解析版本号（含本地化输出的 aria2）
│       ├── runtime/         # 依赖探测（只认手动路径 + ~/.downvid 托管目录）
│       ├── fetch/           # 下载、SHA-256 校验、镜像回退、原子安装
│       ├── manifest/        # 版本与哈希清单（由脚本生成，勿手改）
│       └── cli/             # NDJSON 输出（stdout 只放 JSON，日志走 stderr）
├── shared/                  # 前端与脚本共用的纯数据 / 纯函数契约
│   ├── app.ts               # 仓库坐标与外部链接的唯一来源
│   ├── update-sources.ts    # 更新源 ID / 标签（实际链路见 crates/downvid-core/src/update.rs）
│   ├── acceleration.ts      # 并发档位、依赖种类、下载源 ID
│   └── parse-error.ts       # 解析错误分类与 Issue 草稿
├── website/                 # 产品落地页（无构建，由 Cloudflare Pages 发布）
├── tests/                   # 根目录纯逻辑单测（shared/ 与发布脚本）
├── scripts/                 # 校验 / 生成 / 发布脚本（零依赖）
├── docs/                    # 文档
└── .github/workflows/       # CI / CodeQL / 依赖审查 / 发布 / 依赖清单更新
```

桌面端构建入口只有 `bash crates/downvid-shell/build.sh`（Tauri）。Wails 外壳与
`app/scripts/build.sh` 已删除；`app/*.go` 不再存在。

构建产物（`crates/downvid-shell/binaries/`、`app/build/cli/`、`app/frontend/dist/`、
`backend/build/`、`artifacts/`）不入库。

> 想看**代码怎么串起来**（模块地图、一次下载的生命周期、绑定契约、调试手段）请读
> [开发者指南](./development.md)；本文只回答「东西放在哪」。

## app/internal 的 14 个包

| 包 | 职责 |
|---|---|
| `appdir` | 路径规则：`~/.downvid`、userData、历史与托管依赖目录 |
| `changelog` | Go 侧更新日志解析；前端自解析中英双语副本 |
| `cookie` | Cookie 策略、浏览器 Cookie 提取与快照 |
| `deps` | 起边车、把 NDJSON 流转成事件并缓存 |
| `download` | yt-dlp 参数、进度行、进程树终止、aria2 进度 |
| `fetch` | 直链分块下载与续传检查点 |
| `history` | 下载历史（原子写 + 损坏恢复 + win32 路径归一） |
| `jsruntime` | Node / Deno 探测（YouTube 需要真实 JS 运行时；优先用托管的 Deno） |
| `netx` | 带代理的 HTTP 客户端与代理探活 |
| `parse` | 站点解析、格式去重、错误分类、YouTube 有限回退 |
| `pluginhost` | 插件宿主库（加载、校验、调用、错误脱敏） |
| `server` | 无头模式的 HTTP + WebSocket RPC |
| `settings` | 用户设置（落盘 `settings.json`） |
| `sidecar` | 把依赖边车嵌进 CLI 主二进制并在运行时落盘 |

包之间**不得互相 import**，也不得依赖 `cmd`（`pnpm lint:boundaries` 校验）。

## scripts/ 说明

| 脚本 | 用途 | 何时运行 |
|------|------|----------|
| `gen-deps-manifest.mjs` | 抓取上游 tag 与 SHA-256 生成 `assets.gen.go` | `pnpm deps:manifest` / `deps:manifest:check` |
| `gen-release-notes.mjs` | 生成 Release 正文（镜像 / 平台下载徽章） | 发布流程内自动 |
| `gen-update-manifest.mjs` | 生成更新清单（GitHub 静态清单） | 发布流程内自动 |
| `gen-contributors.mjs` | 从 git 历史核对关于页贡献者名单 | `pnpm gen:contributors` |
| `gen-icon-names.mjs` | 生成图标名清单供 `lint-icons.mjs` 比对 | `pnpm icons:update` |
| `lint-icons.mjs` | 校验图标名有效（写错会静默渲染成文字） | `pnpm lint:icons`，CI 必跑 |
| `lint-i18n` 对应 `lint-frontend-i18n.mjs` | 校验中英词条双向一致、`t()` key 存在 | `pnpm lint:i18n:app`，CI 必跑 |
| `lint-website.mjs` | 校验官网多文件、引用资源、词条成对、配色、产物名模板 | `pnpm lint:website`，CI 必跑 |
| `lint-docs.mjs` | 校验 `AGENTS.md` ↔ `CLAUDE.md` 一致、引用路径与关键数字真实存在 | `pnpm lint:docs`，CI 必跑 |
| `lint-workflows.mjs` | 校验工作流里「用了某工具」与「装了该工具」成对 | `pnpm lint:workflows`，CI 必跑 |
| `lint-boundaries.mjs` | 校验 `app/internal` 包之间零依赖 | `pnpm lint:boundaries`，CI 必跑 |
| `lint-attribution.mjs` | 上游版权声明与剩余上游代码匹配 | `pnpm lint:attribution`，CI 必跑 |
| `audit-provenance.mjs` | 代码来源审计（逐字存活率 + 登记表） | `pnpm audit:provenance`，CI 必跑 |
| `verify-release.mjs` | 核对 tag 是否真有 Release 且全部平台与格式包齐全 | `pnpm verify:release` / `release-audit.yml` |
| `sync-*.mjs` | 仓库坐标 / 工具链版本 / CHANGELOG 副本 / 官网版本号 | 见 [仓库规范](./standards.md) |
| `test-e2e-real.mjs` | 真实 yt-dlp / ffmpeg 端到端 | `pnpm test:e2e:real` |
| `triage-*.mjs` | Issue 自动分类与巡检 | `triage.yml` 工作流内 |
| `lib/` | 脚本公共骨架（`harness.mjs`、`load-source.mjs`） | 被 `triage-*.mjs` 引用 |
| `data/` | 图标名清单、来源审计的上游快照与登记表 | 被校验脚本引用 |

## 手动维护点（改代码前请先看）

以下几处是**手工同步**的，漏改会静默失败。完整清单见 [仓库规范](./standards.md)：

1. **新增后端能力**：Tauri 命令（`crates/downvid-shell/src` 的命令层）+ `app/frontend/src/lib/backend.ts`
   + `types.ts` 字段名逐字一致（Rust 侧 serde 字段）
2. **新增广播事件**：Rust emit 点、`backend.ts` 的订阅、订阅方的 unsubscribe
3. **改设置形状**：桌面端入口 `crates/downvid-core/src/settings.rs`，Go 侧入口
   `app/internal/settings/settings.go`，删改字段属于 MAJOR
4. **改产物名**：四处同步（`release.yml` 调用的 `crates/downvid-shell/build.sh`、
   `scripts/verify-release.mjs`、`website/app.js`、`scripts/gen-release-notes.mjs`）
5. **改官网**：`website/index.html` + `styles.css` + `app.js`，由 Cloudflare Pages 直接发布，
   改完跑 `pnpm lint:website`
