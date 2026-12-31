#!/usr/bin/env bash
# 构建并打包 Tauri 版 DownVid（2.0 起代替 Wails 产物）。
#
# ## 产出（与 docs/release.md「换框架（兼容迁移）」一致：2.0 只能手动下载）
#
#   macOS     DownVid-mac-universal-<version>.dmg
#   Windows   DownVid-windows-x64-<version>.zip        （exe + 三条 sidecar）
#   Linux     DownVid-linux-x64-<version>.tar.gz       （主程序 + 三条 sidecar）
#             DownVid-linux-x64-<version>.deb
#
# 这一版**刻意不出**会被存量客户端静默自动安装的形态（macOS .zip、
# Windows -installer.exe、Linux .AppImage），所以 `tauri.windows.conf.json`
# 关了 bundle（只出裸 exe，由本脚本 zip），Linux 只要 deb，macOS 只要 dmg。
#
# ## 三条 Go 边车
#
# `tauri.conf.json` 的 `bundle.externalBin` 列出 downvid-deps / downvid-plugins /
# downvid-parse，Tauri 会去找 `binaries/<name>-<target-triple>`（Windows 是
# `<name>-<target-triple>.exe`），打包时放到主程序**同目录**——外壳就是先在那里找。
# 所以构建前必须先把三条边车按 target-triple 编好。
#
# ## 用法（在仓库任意目录执行）
#
#   bash crates/downvid-shell/build.sh                        # 当前平台，版本读 package.json
#   bash crates/downvid-shell/build.sh --version 2.0.0
#   bash crates/downvid-shell/build.sh --platform mac|windows|linux --out artifacts
#   bash crates/downvid-shell/build.sh --debug                # 调 Tauri 的 --debug 构建
#   bash crates/downvid-shell/build.sh --sidecars-only        # 只编三条 Go 边车（CI 的 Rust 检查用）
#
# 环境变量：
#   VERSION              未传 --version 时使用；都没给就读根 package.json
#   OUT_DIR              未传 --out 时使用；默认 <仓库根>/artifacts
#   DOWNVID_BUILD_DATE   未设置时用当天日期 YYYY.MM.DD（与共享常量 BUILD_DATE 一致）
#
# 前置：Go ≥ 1.27、Node（前端构建）、Rust + Tauri CLI（`tauri` 在 PATH，
# 或仓库根装了 @tauri-apps/cli）。macOS universal 需要 rustup 的
# aarch64-apple-darwin / x86_64-apple-darwin 两个 target（缺了会自动 add）。
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
CRATE_DIR="${ROOT}/crates/downvid-shell"
BIN_DIR="${CRATE_DIR}/binaries"

VERSION="${VERSION:-}"
DEBUG=0
SKIP_TAURI=0
PLATFORM=""
OUT_DIR="${OUT_DIR:-}"

usage() {
  sed -n '2,45p' "${BASH_SOURCE[0]}" | sed -n 's/^# \{0,1\}//p'
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --version)
      [[ $# -ge 2 ]] || { echo "--version 缺少值" >&2; exit 1; }
      VERSION="$2"; shift 2 ;;
    --out)
      [[ $# -ge 2 ]] || { echo "--out 缺少值" >&2; exit 1; }
      OUT_DIR="$2"; shift 2 ;;
    --platform)
      [[ $# -ge 2 ]] || { echo "--platform 缺少值（mac|windows|linux）" >&2; exit 1; }
      PLATFORM="$2"; shift 2 ;;
    --debug)
      DEBUG=1; shift ;;
    --sidecars-only)
      SKIP_TAURI=1; shift ;;
    -h|--help)
      usage; exit 0 ;;
    *)
      echo "未知参数：$1" >&2
      usage >&2
      exit 1 ;;
  esac
done

case "${PLATFORM}" in
  mac|macos|darwin) PLATFORM="mac" ;;
  windows|win) PLATFORM="windows" ;;
  linux) PLATFORM="linux" ;;
  "")
    case "$(uname -s)" in
      Darwin) PLATFORM="mac" ;;
      Linux) PLATFORM="linux" ;;
      MINGW*|MSYS*|CYGWIN*) PLATFORM="windows" ;;
      *) echo "无法识别当前平台：$(uname -s)，请用 --platform 指定" >&2; exit 1 ;;
    esac ;;
  *) echo "未知平台：${PLATFORM}（支持 mac|windows|linux）" >&2; exit 1 ;;
esac

# ===== 版本号 =====
if [[ -z "${VERSION}" ]]; then
  if command -v node >/dev/null 2>&1; then
    VERSION="$(cd "${ROOT}" && node -p "require('./package.json').version" 2>/dev/null || true)"
  fi
  if [[ -z "${VERSION}" ]]; then
    VERSION="$(grep -m1 '"version":' "${ROOT}/package.json" | sed -E 's/.*"version": *"([^"]+)".*/\1/')"
  fi
fi
if [[ -z "${VERSION}" ]]; then
  echo "✗ 无法确定版本号：请用 --version 指定，或确认根 package.json 有 version 字段" >&2
  exit 1
fi
if ! [[ "${VERSION}" =~ ^[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.+-]+)?$ ]]; then
  echo "✗ 版本号不是合法的 SemVer：${VERSION}（例：2.0.0）" >&2
  exit 1
fi

BUILD_DATE="${DOWNVID_BUILD_DATE:-$(date +%Y.%m.%d)}"

if [[ -z "${OUT_DIR}" ]]; then
  OUT_DIR="${ROOT}/artifacts"
fi
case "${OUT_DIR}" in
  /*) ;;
  *) OUT_DIR="${ROOT}/${OUT_DIR}" ;;
esac

# ===== 目标三元组 =====
# 只有 macOS 做 universal（aarch64 + x86_64 各编一份，Tauri 再 lipo）；
# Windows / Linux 2.0 只出 x64（Linux arm64 需要 arm64 runner 与
# webkit2gtk-4.1 的 arm64 头文件，2.0 先收成 x64，见发布报告）。
TRIPLES=()
GO_TARGETS=()   # 与 TRIPLES 一一对应：goos/goarch
TAURI_TARGET=""

case "${PLATFORM}" in
  mac)
    TRIPLES=(aarch64-apple-darwin x86_64-apple-darwin)
    GO_TARGETS=(darwin/arm64 darwin/amd64)
    TAURI_TARGET="universal-apple-darwin"
    ;;
  windows)
    TRIPLES=(x86_64-pc-windows-msvc)
    GO_TARGETS=(windows/amd64)
    TAURI_TARGET="x86_64-pc-windows-msvc"
    ;;
  linux)
    TRIPLES=(x86_64-unknown-linux-gnu)
    GO_TARGETS=(linux/amd64)
    TAURI_TARGET="x86_64-unknown-linux-gnu"
    ;;
esac

SIDECARS=(downvid-deps downvid-plugins downvid-parse)
# 各边车所在 Go 模块（ADR-006：deps 在 backend，plugins / parse 在 app）
sidecar_module() {
  case "$1" in
    downvid-deps) echo "backend" ;;
    *) echo "app" ;;
  esac
}

# ===== 1. 编译三条 Go 边车到 crates/downvid-shell/binaries/ =====
echo "→ 平台 ${PLATFORM}，版本 ${VERSION}，构建日期 ${BUILD_DATE}"
mkdir -p "${BIN_DIR}"

command -v go >/dev/null 2>&1 || { echo "✗ 找不到 go（需要 Go ≥ 1.27 编译边车）" >&2; exit 1; }

for idx in "${!TRIPLES[@]}"; do
  triple="${TRIPLES[$idx]}"
  goos="${GO_TARGETS[$idx]%%/*}"
  goarch="${GO_TARGETS[$idx]##*/}"
  exe=""
  if [[ "${goos}" == "windows" ]]; then
    exe=".exe"
  fi

  for name in "${SIDECARS[@]}"; do
    module="$(sidecar_module "${name}")"
    pkg="./cmd/${name}"
    if [[ ! -d "${ROOT}/${module}/cmd/${name}" ]]; then
      echo "✗ 找不到 Go 子进程源码：${module}/cmd/${name}" >&2
      exit 1
    fi
    out="${BIN_DIR}/${name}-${triple}${exe}"
    echo "  · ${name} (${goos}/${goarch}) → ${out#${ROOT}/}"
    (
      cd "${ROOT}/${module}"
      CGO_ENABLED=0 GOOS="${goos}" GOARCH="${goarch}" \
        go build -trimpath -ldflags "-s -w" -o "${out}" "${pkg}"
    )
    if [[ ! -f "${out}" ]]; then
      echo "✗ 边车编译失败：${out} 不存在" >&2
      exit 1
    fi
  done
done

# macOS：给每条边车再生成一份 lipo 合并的 universal 副本。
#   · 编译期（tauri-build 的 externalBin）：按 cargo 的实际 TARGET 找
#     `-aarch64-apple-darwin` / `-x86_64-apple-darwin` 两份，分别拷进各自
#     target 目录——所以架构命名的两份必须有；
#   · 打包期（tauri-bundler）：universal 构建时按 `--target` 三元组找
#     `-universal-apple-darwin`（tauri-bundler Settings.external_bin 的注释
#     明写「bundler expects your external binary to also be universal」）——
#     所以这一份也必须有。
if [[ "${PLATFORM}" == "mac" ]] && command -v lipo >/dev/null 2>&1; then
  for name in "${SIDECARS[@]}"; do
    lipo -create \
      "${BIN_DIR}/${name}-aarch64-apple-darwin" \
      "${BIN_DIR}/${name}-x86_64-apple-darwin" \
      -output "${BIN_DIR}/${name}-universal-apple-darwin"
    chmod +x "${BIN_DIR}/${name}-universal-apple-darwin"
  done
  echo "  ✓ 已生成 universal 边车（lipo）"
fi

if [[ "${SKIP_TAURI}" == "1" ]]; then
  echo "✓ 仅构建边车完成（--sidecars-only）"
  exit 0
fi

# ===== 2. Tauri CLI =====
TAURI=()
if command -v tauri >/dev/null 2>&1; then
  TAURI=(tauri)
elif [[ -f "${ROOT}/node_modules/@tauri-apps/cli/tauri.js" ]]; then
  # 直接由 node 跑 CLI 入口：不依赖 .bin/tauri 的可执行位（Windows MSYS 上
  # `[[ -x ]]` 结果不确定），也不走 `pnpm --dir`——那条会把 cwd 改成仓库根，
  # 而 beforeBuildCommand 的 cwd 是「调用处 cwd 的上一级」→ 会找不到
  # `../app/frontend`（j18 审计发现）。
  TAURI=(node "${ROOT}/node_modules/@tauri-apps/cli/tauri.js")
elif [[ -f "${ROOT}/node_modules/.bin/tauri" ]]; then
  TAURI=(sh "${ROOT}/node_modules/.bin/tauri")
else
  echo "✗ 找不到 Tauri CLI：请把 tauri 放进 PATH，或在仓库根安装 devDependency @tauri-apps/cli（pnpm install）" >&2
  exit 1
fi

# macOS universal 需要两个 rust target；缺了就补（rustup target add 是幂等的）
if [[ "${PLATFORM}" == "mac" ]]; then
  if command -v rustup >/dev/null 2>&1; then
    installed="$(rustup target list --installed 2>/dev/null || true)"
    for t in aarch64-apple-darwin x86_64-apple-darwin; do
      if ! grep -qx "${t}" <<< "${installed}"; then
        echo "→ rustup target add ${t}"
        rustup target add "${t}"
      fi
    done
  else
    echo "  · 没找到 rustup：请确认已安装 aarch64-apple-darwin 与 x86_64-apple-darwin 两个 target" >&2
  fi
fi

# Tauri 打包参数：
#   · --config 里的 version：tauri.conf.json 没写 version（走 crate version），
#     这里用 --version 覆盖，保证包内版本与产物名一致（主代理统一改
#     Cargo.toml 之前也不会错位）
#   · 各平台的 targets 在 tauri.<os>.conf.json 里（mac: dmg / linux: deb /
#     windows: bundle 关闭只出 exe）
TAURI_ARGS=(build --config "{\"version\":\"${VERSION}\"}" --target "${TAURI_TARGET}")
case "${PLATFORM}" in
  mac) TAURI_ARGS+=(--bundles dmg) ;;
  linux) TAURI_ARGS+=(--bundles deb) ;;
  windows) TAURI_ARGS+=(--no-bundle) ;;
esac
if [[ "${DEBUG}" == "1" ]]; then
  TAURI_ARGS+=(--debug)
fi

echo "→ ${TAURI[*]} ${TAURI_ARGS[*]}"
(
  cd "${CRATE_DIR}"
  # DOWNVID_APP_VERSION / DOWNVID_BUILD_DATE 由 main.rs 的 option_env! 读取
  DOWNVID_APP_VERSION="${VERSION}" DOWNVID_BUILD_DATE="${BUILD_DATE}" \
    "${TAURI[@]}" "${TAURI_ARGS[@]}"
)

# ===== 3. 收集产物并改名为约定名 =====
TARGET_DIR="${CARGO_TARGET_DIR:-${ROOT}/target}"
PROFILE_DIR="release"
if [[ "${DEBUG}" == "1" ]]; then
  PROFILE_DIR="debug"
fi

mkdir -p "${OUT_DIR}"
PRODUCED=()

# 在若干通配模式里找最新修改的文件（Tauri 不同版本/目标把 bundle 放在
# target/<triple>/release 或 target/release，两种都兜）。
# 不用 `ls -t | head`：pipefail 下 head 提前退出会让 ls 吃 SIGPIPE 变成失败。
newest_among() {
  local files=()
  local pattern
  for pattern in "$@"; do
    # shellcheck disable=SC2207
    files+=($(compgen -G "${pattern}" || true))
  done
  if [[ ${#files[@]} -eq 0 ]]; then
    return 1
  fi
  local newest=""
  local newest_time=0
  local f mtime
  for f in "${files[@]}"; do
    # 先 GNU 的 `-c %Y`，失败再 BSD/macOS 的 `-f %m`。反过来不行：GNU 的
    # `stat -f` 是「看文件系统」，会输出 `File: ...` 多行文本，进算术比较
    # 就报 `File: unbound variable`。
    mtime="$(stat -c %Y "${f}" 2>/dev/null || stat -f %m "${f}" 2>/dev/null || echo 0)"
    [[ "${mtime}" =~ ^[0-9]+$ ]] || mtime=0
    if [[ -n "${mtime}" && "${mtime}" -gt "${newest_time}" ]]; then
      newest_time="${mtime}"
      newest="${f}"
    fi
  done
  [[ -n "${newest}" ]] || return 1
  echo "${newest}"
}

# release 目录里的主程序文件名：cargo 包名是 downvid-shell；Tauri 可能在
# Windows 上按 productName 改成 DownVid.exe。两个都找，不猜。
find_main_binary() {
  local rel="$1"
  local exe="$2"
  local cand
  for cand in "downvid-shell${exe}" "DownVid${exe}" "downvid${exe}"; do
    if [[ -f "${rel}/${cand}" ]]; then
      echo "${cand}"
      return 0
    fi
  done
  return 1
}

# 把编好的边车拷到主程序所在目录（文件名去掉 target-triple）。
#
# Tauri 的 externalBin 只在**打包**时把边车放进包里（macOS .app 的 Contents/MacOS、
# Linux deb 的 /usr/bin）；裸的 cargo `target/<triple>/release` 目录里没有它们。
# Windows 用 --no-bundle、Linux 的 tar.gz 便携包都直接取那个目录，所以这两处
# 自己把 `binaries/<name>-<triple><exe>` 拷成 `<name><exe>`（外壳先在 exe 同目录找）。
copy_sidecars_to() {
  local rel="$1"
  local exe="$2"
  local triple="$3"
  local name src
  for name in "${SIDECARS[@]}"; do
    src="${BIN_DIR}/${name}-${triple}${exe}"
    if [[ ! -f "${src}" ]]; then
      echo "✗ 找不到已编好的边车：${src}" >&2
      exit 1
    fi
    cp "${src}" "${rel}/${name}${exe}"
    chmod +x "${rel}/${name}${exe}" 2>/dev/null || true
  done
}

case "${PLATFORM}" in
  mac)
    DMG="$(newest_among \
      "${TARGET_DIR}/${TAURI_TARGET}/${PROFILE_DIR}/bundle/dmg/*.dmg" \
      "${TARGET_DIR}/${PROFILE_DIR}/bundle/dmg/*.dmg" \
      "${TARGET_DIR}/aarch64-apple-darwin/${PROFILE_DIR}/bundle/dmg/*.dmg" \
      "${TARGET_DIR}/x86_64-apple-darwin/${PROFILE_DIR}/bundle/dmg/*.dmg" || true)"
    if [[ -z "${DMG}" || ! -f "${DMG}" ]]; then
      echo "✗ 没有找到 Tauri 生成的 DMG（查找 ${TARGET_DIR}/${TAURI_TARGET}/${PROFILE_DIR}/bundle/dmg/）" >&2
      exit 1
    fi
    OUT_FILE="${OUT_DIR}/DownVid-mac-universal-${VERSION}.dmg"
    cp "${DMG}" "${OUT_FILE}"
    PRODUCED+=("${OUT_FILE}")
    ;;
  windows)
    REL="${TARGET_DIR}/${TAURI_TARGET}/${PROFILE_DIR}"
    MAIN="$(find_main_binary "${REL}" ".exe")" || {
      echo "✗ 找不到 Windows 主程序（${REL}）" >&2; exit 1;
    }
    copy_sidecars_to "${REL}" ".exe" "${TRIPLES[0]}"
    OUT_FILE="${OUT_DIR}/DownVid-windows-x64-${VERSION}.zip"
    rm -f "${OUT_FILE}"
    ZIP_ARGS=("${MAIN}" downvid-deps.exe downvid-plugins.exe downvid-parse.exe)
    if command -v zip >/dev/null 2>&1; then
      (cd "${REL}" && zip -q -X "${OUT_FILE}" "${ZIP_ARGS[@]}")
    elif command -v 7z >/dev/null 2>&1; then
      (cd "${REL}" && 7z a -tzip "${OUT_FILE}" "${ZIP_ARGS[@]}" >/dev/null)
    elif command -v powershell.exe >/dev/null 2>&1; then
      # Git Bash 调 PowerShell：目标路径要转成 Windows 形式，文件列表按
      # PowerShell 数组（单引号逗号分隔）传，工作目录切到 ${REL} 用相对文件名
      OUT_WIN="${OUT_FILE}"
      if command -v cygpath >/dev/null 2>&1; then OUT_WIN="$(cygpath -w "${OUT_FILE}")"; fi
      PS_PATHS=""
      for a in "${ZIP_ARGS[@]}"; do
        PS_PATHS="${PS_PATHS:+${PS_PATHS},}'${a}'"
      done
      (cd "${REL}" && powershell.exe -NoProfile -Command \
        "Compress-Archive -Force -Path @(${PS_PATHS}) -DestinationPath '${OUT_WIN}'")
    else
      echo "✗ 没有可用的 zip 工具（zip / 7z / powershell.exe 都找不到）" >&2
      exit 1
    fi
    PRODUCED+=("${OUT_FILE}")
    ;;
  linux)
    REL="${TARGET_DIR}/${TAURI_TARGET}/${PROFILE_DIR}"
    MAIN="$(find_main_binary "${REL}" "")" || {
      echo "✗ 找不到 Linux 主程序（${REL}）" >&2; exit 1;
    }
    copy_sidecars_to "${REL}" "" "${TRIPLES[0]}"

    # 便携包：主程序 + 三条边车，解压即可运行（需要系统有 webkit2gtk-4.1）
    OUT_TAR="${OUT_DIR}/DownVid-linux-x64-${VERSION}.tar.gz"
    tar -czf "${OUT_TAR}" -C "${REL}" "${MAIN}" downvid-deps downvid-plugins downvid-parse
    PRODUCED+=("${OUT_TAR}")

    # Tauri 生成的 deb（文件名形如 <pkg>_<version>_<arch>.deb）
    DEB="$(newest_among \
      "${TARGET_DIR}/${TAURI_TARGET}/${PROFILE_DIR}/bundle/deb/*.deb" \
      "${TARGET_DIR}/${PROFILE_DIR}/bundle/deb/*.deb" || true)"
    if [[ -z "${DEB}" || ! -f "${DEB}" ]]; then
      echo "✗ 没有找到 Tauri 生成的 deb（查找 ${TARGET_DIR}/${TAURI_TARGET}/${PROFILE_DIR}/bundle/deb/）" >&2
      exit 1
    fi
    # Tauri 把 externalBin 拷进 deb 的 /usr/bin（与主程序同目录）——外壳在
    # exe 同目录找边车才生效。能用 dpkg-deb 就顺手核对一眼。
    if command -v dpkg-deb >/dev/null 2>&1; then
      # 别写 `dpkg-deb -c | grep -q`：`set -o pipefail` 下 grep -q 一匹配就退出，
      # dpkg-deb 吃 SIGPIPE（141）→ 整条管道判失败，误报「deb 里没有边车」。
      # 先把清单整个读出来，再用不带 -q 的 grep 比对（它会把输入读完，不会 SIGPIPE）。
      DEB_LIST="$(dpkg-deb -c "${DEB}" 2>/dev/null || true)"
      for name in "${SIDECARS[@]}"; do
        # 别给路径加前导 `/`：tar 条目可能是 `usr/bin/x`（无 `./` 前缀）也可能是
        # `./usr/bin/x`，`usr/bin/x$` 两种都匹配（上一版写成 `/usr/bin/x` 在 CI 又挂一轮）。
        if ! printf '%s\n' "${DEB_LIST}" | grep -E "usr/bin/${name}$" >/dev/null; then
          echo "✗ deb 里没有边车 ${name}（externalBin 没进包？）：${DEB}" >&2
          printf '%s\n' "${DEB_LIST}" | tail -25 >&2
          exit 1
        fi
      done
    fi
    OUT_DEB="${OUT_DIR}/DownVid-linux-x64-${VERSION}.deb"
    cp "${DEB}" "${OUT_DEB}"
    PRODUCED+=("${OUT_DEB}")
    ;;
esac

echo "✓ 构建完成："
for f in "${PRODUCED[@]}"; do
  size="$(wc -c < "${f}" | tr -d ' ')"
  echo "  ${f#${ROOT}/}（${size} 字节）"
done
