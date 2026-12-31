#!/usr/bin/env bash
# 为 Tauri 的 `frontendDist`（`app/frontend/dist`）准备一个**存在**的目录。
#
# ## 它解的是什么问题
#
# `tauri.conf.json` 的 `build.frontendDist` 指向 `../../app/frontend/dist`；
# Tauri 在编译期（`tauri::generate_context!`）会检查这个目录存在，不存在时
# cargo 编译失败。而 `vite build` 会清空 dist（`emptyOutDir` 默认 true），
# 所以不能靠提交占位文件，也不能保证新检出时目录已经存在。
# 由脚本创建（放一个 `.gitkeep` 占位）就不受构建工具影响——
# `rust.yml` 的 shell job 与 `release.yml` 的 gate 都会在跑 Go / Rust 检查前调用它。
#
# ## 为什么不把占位文件提交进 dist/
#
# `vite build` 会清空 dist（`emptyOutDir` 默认 true），提交进去的文件
# 在下一次构建后就消失，git 会一直显示「已删除」。
# 由脚本创建就不受构建工具影响。
#
# ## 为什么这个占位文件不会被用户看到
#
# 因为它会在真正的 `pnpm --dir app/frontend build`（Tauri 的 beforeBuildCommand）之后被清掉；
# 而且即使残留，它也只是一个空的 `.gitkeep`，不影响 `index.html` 的加载。
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p frontend/dist
touch frontend/dist/.gitkeep
echo "已准备 frontend/dist（含 .gitkeep 占位）"
