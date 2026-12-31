# 从源码构建

本文档说明如何从源码构建 DownVid（Rust 核心 + Tauri 外壳 + Svelte 5 前端，三条 Go 子进程作 sidecar）。

---

## 目录

- [环境要求](#环境要求)
- [安装步骤](#安装步骤)
- [运行开发模式](#运行开发模式)
- [构建生产版本](#构建生产版本)
- [常见构建问题](#常见构建问题)

---

## 环境要求

| 工具 | 最低版本 | 说明 |
|------|---------|------|
| [Node.js](https://nodejs.org/) | ≥ 22 | 构建前端与运行校验脚本 |
| [pnpm](https://pnpm.io/) | ≥ 8 | 包管理器（不要用 npm 或 yarn） |
| [Go](https://go.dev/) | ≥ 1.27 | 三条 Go 子进程（依赖边车、内嵌解析、插件宿主）与 CLI |
| [Rust](https://rustup.rs/) | ≥ 1.85 | 核心（`crates/downvid-core`）与 Tauri 外壳（`crates/downvid-shell`） |
| Tauri CLI | — | 由根 devDependency `@tauri-apps/cli` 提供，`pnpm install` 即装好 |
| [Git](https://git-scm.com/) | 任意 | 版本控制 |

```bash
node --version    # v22+
pnpm --version    # 8+
go version        # go1.27+
rustc --version   # 1.85+
```

Tauri 的系统依赖（Linux 需要 GTK / WebKitGTK 开发包）：

```bash
# Ubuntu / Debian
sudo apt install build-essential pkg-config libgtk-3-dev \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev
```

> `release.yml` 的 Linux 构建安装同一套依赖（Tauri 链接 GTK3 / WebKitGTK 4.1 并打 deb）。
> 只装旧版 `webkit2gtk-4.0` 会编译失败。

---

## 安装步骤

```bash
git clone https://github.com/Downvid/downvid.git
cd downvid
pnpm install
pnpm --dir app/frontend install   # app/frontend 是独立包，不在根 workspace
```

### 运行依赖（yt-dlp / ffmpeg / aria2c）

**安装包不携带这些工具**，构建前无需下载任何二进制。探测只认两个位置（三端一致）：

1. 设置里手动指定的路径（只对探测生效）
2. `~/.downvid/runtime/bin/`（由界面上的下载按钮安装；历史文件 `download-history.json` 也在这个目录下）

系统里已装的 Homebrew / winget / apt 版本**不再被自动复用**——想要「用自己的 ffmpeg」，
在「设置 → 运行依赖」里手动指定路径即可。

macOS / Linux 上从 Finder 或桌面启动的应用只能拿到很精简的 `PATH`，
因此边车会额外执行一次登录 shell 来补全 `~/.local/bin`、`/opt/homebrew/bin` 这类目录。

自己装一份也行（装了就会被自动识别）：

```bash
brew install yt-dlp ffmpeg                    # macOS
sudo apt install yt-dlp ffmpeg                # Ubuntu / Debian
winget install yt-dlp.yt-dlp Gyan.FFmpeg      # Windows
```

验证边车能识别到：

```bash
cd backend && go build -o /tmp/downvid-deps ./cmd/downvid-deps
/tmp/downvid-deps detect --managed-dir /tmp/downvid-runtime --json
```

### 关于仓库里的清单文件

`backend/internal/manifest/assets.gen.go` 记录应用内下载时使用的版本与 SHA-256，
由 `pnpm deps:manifest` 生成（或手动运行 `Update dependencies manifest` 工作流）。
不需要把二进制提交进仓库。

---

## 运行开发模式

先准备 Tauri 编译期需要的 `frontendDist` 占位目录与三条 Go 子进程，再起 Tauri：

```bash
bash app/scripts/prepare-embed-dir.sh               # Tauri 编译期要求 app/frontend/dist 存在
bash crates/downvid-shell/build.sh --sidecars-only  # 把三条 Go 子进程编到 crates/downvid-shell/binaries/
cd crates/downvid-shell && ../../node_modules/.bin/tauri dev
```

前端热重载由 Tauri 的 `beforeDevCommand` 启动 Vite dev server（`pnpm --dir app/frontend dev`）。
只调界面时也可以直接在浏览器里跑：

```bash
pnpm --dir app/frontend dev      # 浏览器里跑前端（后端不可用，界面走空状态）
```

### 开发模式注意事项

- 开发构建需要三条 Go 子进程：没跑 `--sidecars-only` 时依赖页只会显示「探测程序缺失」。
  要验证依赖探测 / 下载 / 自更新，必须用 `crates/downvid-shell/build.sh` 的产物。
- Tauri 在编译期（`tauri::generate_context!`）会检查 `tauri.conf.json` 的 `frontendDist`
  （`app/frontend/dist`）目录存在；不存在时先跑 `bash app/scripts/prepare-embed-dir.sh`。
- 版本号与构建日期由 `crates/downvid-shell/build.sh` 注入（`DOWNVID_APP_VERSION` / `DOWNVID_BUILD_DATE`），
  前端不手写。

---

## 构建生产版本

```bash
bash crates/downvid-shell/build.sh                         # 当前平台（Tauri）
bash crates/downvid-shell/build.sh --platform mac          # macOS universal（arm64 + amd64 各编一份边车）
bash crates/downvid-shell/build.sh --platform windows
bash crates/downvid-shell/build.sh --platform linux
```

`build.sh` 做三件事：

1. 按 target triple 把三条 Go 子进程（`downvid-deps` / `downvid-plugins` / `downvid-parse`）编译到
   `crates/downvid-shell/binaries/`（macOS 还会生成 lipo 合并的 universal 副本）
2. 调 Tauri CLI 打包（前端由 `beforeBuildCommand` 构建到 `app/frontend/dist`）
3. 把产物改名成约定名放进 `artifacts/`

> **不要跳过 `build.sh` 直接跑 Tauri**：那样 `externalBin` 找不到三条 Go 子进程，
> 用户看到的是「依赖页只剩一条 / 探测程序缺失」。这个故障真实发生过。

---

## 常见构建问题

### 问题：Tauri 编译期报 `frontendDist` 不存在

`tauri::generate_context!` 编译时会检查 `app/frontend/dist` 目录存在。
先跑 `bash app/scripts/prepare-embed-dir.sh`，再编译。

### 问题：Linux 编译找不到 WebKitGTK / GTK 开发包

Tauri 在 Linux 上要求 `libgtk-3-dev` 与 `libwebkit2gtk-4.1-dev`（另需 `libayatana-appindicator3-dev`、
`librsvg2-dev` 等），安装命令见「环境要求」。只装 4.0 开发包不够。

### 问题：`gofmt -l` 列出了一堆文件

Windows 上 `core.autocrlf=true` 会让检出即为 CRLF，而 CRLF 不是 gofmt 的输出。
仓库根部的 `.gitattributes`（`* text=auto eol=lf`）负责统一为 LF，**不要删除**。

### 问题：构建出的应用无法运行 / 依赖页是空的

1. 确认用的是 `crates/downvid-shell/build.sh` 的产物，而不是裸 `tauri build` 或没编 sidecar 的开发构建
2. 在「设置 → 运行依赖」点「重新检测」，看每个依赖的 `source` 与 `form`
3. 依赖损坏时点该项的「更新」重新下载

### 问题：macOS 首次打开提示「无法验证开发者」

项目没有付费商业证书。右键应用 → 打开，或去「系统设置 → 隐私与安全性」放行。

---

## 下一步

- 遇到问题？查看 [故障排除指南](./troubleshooting.md)
- 有疑问？查看 [常见问题](./faq.md)
