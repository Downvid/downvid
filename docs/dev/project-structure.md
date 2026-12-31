# 项目结构

> 从 `AGENTS.md` 拆出，已随 2.0 清理（删除 Wails 外壳与已迁完的 Go 包）同步。

| 路径 | 内容 | 输出 |
|------|------|------|
| `crates/downvid-core/` | Rust 核心：解析管道、下载、直链、历史、设置、更新检查、应用目录 | 链接进 Tauri 外壳 |
| `crates/downvid-shell/` | Tauri 外壳（Rust）：命令层、三条 Go 子进程接线、Tauri 打包（`build.sh` + `tauri.conf.json`） | 2.0 起桌面产物 |
| `app/internal/*` | **Go 核心，14 个包，互相零依赖**（CLI / 无头服务 / 三条子进程共用） | — |
| `app/frontend/` | Svelte 5 + Vite 渲染进程 | Tauri `frontendDist`（打进应用包） |
| `app/cmd/downvid-server` | 无头模式入口（HTTP + WebSocket RPC，`app/internal/server`） | 独立二进制（尚未接前端） |
| `app/cmd/downvid-plugins` | Tauri 外壳的插件宿主子进程（list / install / update / uninstall / resolve） | 由外壳按需起的子进程 |
| `app/cmd/downvid-parse` | Tauri 外壳的内嵌解析 + Cookie 子进程（parse / cookie-status） | 由外壳按需起的子进程 |
| `app/cmd/downvid` | 命令行下载器（复用设置、历史与 `~/.downvid` 运行依赖） | `bash app/scripts/build-cli.sh` |
| `app/scripts/build-cli.sh` | CLI 构建入口：把依赖边车编进 `app/internal/sidecar/bin/` 再带 `-tags withsidecar` 构建 | `app/build/cli/<goos>-<arch>/downvid` |
| `app/scripts/prepare-embed-dir.sh` | 为 Tauri `frontendDist` 准备占位目录（`frontend/dist` 存在时编译期检查才能通过） | `app/frontend/dist/.gitkeep` |
| `backend/` | Go 依赖边车（探测 + 下载 yt-dlp/ffmpeg/aria2） | Tauri sidecar `downvid-deps` / CLI 内嵌 |
| `shared/` | 前端与脚本共用的契约：仓库坐标、更新源、加速配置、解析错误分类 | — |
| `scripts/` | 校验 / 生成 / 发布脚本（零依赖，只用 Node 标准库） | — |
| `tests/` | 根目录纯逻辑单测（shared/ 与脚本） | — |
| `website/` | 产品落地页（无构建，Cloudflare Pages 发布） | — |
| `docs/` | 安装、构建、发布、维护文档 | — |

桌面端只有一条构建入口：`bash crates/downvid-shell/build.sh`（Tauri）。`app/scripts/build.sh` 与 Wails 壳已删除。

`app/internal/*` 的 14 个包：

| 包 | 职责 |
|---|---|
| `appdir` | 路径规则：`~/.downvid`、userData、历史与托管依赖目录（与 Rust 侧对拍） |
| `changelog` | Go 侧解析 `CHANGELOG.md` 副本；前端自解析 `zh-CN.md` / `en-US.md` 双语副本（靠 `pnpm sync:changelog` 同步） |
| `cookie` | Cookie 策略、浏览器 Cookie 提取与快照（`downvid-parse` 子进程用） |
| `deps` | 依赖探测与下载：起边车、把 NDJSON 流转成事件，不重复实现候选表 |
| `download` | yt-dlp 参数、进度行、进程树终止、aria2 进度 |
| `fetch` | 直链分块下载与续传检查点 |
| `history` | 下载历史（原子写 + 损坏恢复 + win32 路径归一） |
| `jsruntime` | Node / Deno 探测（YouTube 需要真实 JS 运行时；优先用托管的 Deno） |
| `netx` | 带代理的 HTTP 客户端与代理探活 |
| `parse` | 站点解析、格式去重、错误分类、YouTube 有限回退（`downvid-parse` 子进程调用） |
| `pluginhost` | 插件宿主库：加载、校验、调用、错误脱敏（唯一 import 第三方插件运行时的包，`downvid-plugins` 子进程调用） |
| `server` | 无头模式的 HTTP + WebSocket RPC |
| `settings` | 用户设置（14 个字段，落盘到数据目录的 settings.json） |
| `sidecar` | 把依赖边车嵌进 CLI 主二进制并在运行时落盘（桌面端由 Tauri sidecar 分发，不走这里） |

`app/internal/*` 之间**不得互相 import**（`pnpm lint:boundaries` 规则 G1 校验），
也不得依赖 `cmd`（G2）。这是架构上最值得守住的性质：每个包都能独立测试、独立替换。

---

