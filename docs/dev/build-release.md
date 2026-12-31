# 构建与发布

> 从 `AGENTS.md` 拆出，已随 2.0 清理（Tauri 外壳）同步。

```bash
bash crates/downvid-shell/build.sh                    # 当前平台（Tauri）
bash crates/downvid-shell/build.sh --platform mac     # macOS universal（arm64 + amd64 各编一份边车）
bash crates/downvid-shell/build.sh --platform windows
bash crates/downvid-shell/build.sh --platform linux
```

发布流程见 `docs/release.md`。要点：

1. `package.json` 升版本 → `CHANGELOG.md` 加 `## [x.y.z]` 段落 → 推 tag `v*`
   （或在 Actions 页面手动运行 `release.yml`，填与 `package.json` 一致的版本号）
2. `release.yml` 先跑发布门禁（Go 测试 + 静态校验 + 单测 + 边车交叉编译），再由
   `build-tauri` 按 macOS / Windows / Linux 三个矩阵用 `crates/downvid-shell/build.sh` 构建 Tauri 产物，
   最后创建 Release、自检产物完整性、刷新官网版本号并显式部署到 Cloudflare Pages。
3. Release 正文由 `scripts/gen-release-notes.mjs` 生成：按系统、架构、格式列出实际产物。
   发布只同步 GitHub，下载直链统一指向 GitHub Release。

## 未发布的改动记在 `[Unreleased]`

没有发布计划时，`package.json` 的版本号**保持在最近一次已发布的版本**，
CHANGELOG 用 `## [Unreleased]` 段落累积改动。发布时再一次性改成 `## [x.y.z] - 日期` 并升版本号。

---
