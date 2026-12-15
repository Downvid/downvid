#!/usr/bin/env bash
# 把 Linux 版 Wails 二进制打成四种安装形态：
#
#   *.AppImage  自包含、免安装、支持应用内替换升级
#   *.tar.gz    自包含便携包（解压运行 ./AppRun，不依赖系统 GTK / WebKit）
#   *.deb       Debian / Ubuntu 安装包（自带运行库，不拉取系统依赖）
#   *.rpm       Fedora / RHEL / openSUSE 安装包（自带运行库）
#
# 关键点：GTK / WebKitGTK 与剪贴板工具（wl-paste / xclip / xsel）由
# linuxdeploy-plugin-gtk 一起打进 AppDir，再让 deb/rpm 安装到 /opt/downvid。
# 这样用户装完就能用，不再需要手动补 libgtk-3-0 / libwebkit2gtk-4.x。
#
# 用法：scripts/package-linux.sh <版本号> <linux-x64|linux-arm64>
set -euo pipefail

VERSION="${1:-}"
SUFFIX="${2:-}"
if [[ -z "${VERSION}" || -z "${SUFFIX}" ]]; then
  echo "用法: $0 <版本号> <linux-x64|linux-arm64>" >&2
  exit 1
fi

case "${SUFFIX}" in
  linux-x64)
    DEB_ARCH="amd64"
    RPM_ARCH="x86_64"
    APPIMAGE_ARCH="x86_64"
    ;;
  linux-arm64)
    DEB_ARCH="arm64"
    RPM_ARCH="aarch64"
    APPIMAGE_ARCH="aarch64"
    ;;
  *)
    echo "未知 Linux 产物后缀：${SUFFIX}" >&2
    exit 1
    ;;
esac

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
BIN="${ROOT}/app/build/bin/downvid"
ICON="${ROOT}/app/build/appicon.png"
if [[ ! -f "${BIN}" ]]; then
  echo "找不到构建产物：${BIN}" >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "${STAGE}"' EXIT
APPDIR="${STAGE}/AppDir"
DESKTOP="${STAGE}/downvid.desktop"

mkdir -p \
  "${APPDIR}/usr/bin" \
  "${APPDIR}/usr/share/applications" \
  "${APPDIR}/usr/share/icons/hicolor/512x512/apps"

cp "${BIN}" "${APPDIR}/usr/bin/downvid"
chmod 755 "${APPDIR}/usr/bin/downvid"
cp "${ICON}" "${APPDIR}/usr/share/icons/hicolor/512x512/apps/downvid.png"

printf '%s\n' \
  '[Desktop Entry]' \
  'Name=DownVid' \
  'Comment=Desktop Video Downloader' \
  'Exec=downvid' \
  'Icon=downvid' \
  'Terminal=false' \
  'Type=Application' \
  'Categories=AudioVideo;Network;Utility;' \
  > "${DESKTOP}"
cp "${DESKTOP}" "${APPDIR}/usr/share/applications/downvid.desktop"

# 把 Linux 剪贴板工具一起带进 AppDir：宿主没装 wl-clipboard / xclip / xsel
# 时，内置副本仍能工作（它们依赖的 X11 / Wayland 库由 linuxdeploy 收集）。
EXECUTABLES=("${APPDIR}/usr/bin/downvid")
for tool in wl-paste wl-copy xclip xsel xdg-open; do
  if command -v "${tool}" >/dev/null 2>&1; then
    src="$(command -v "${tool}")"
    cp -L "${src}" "${APPDIR}/usr/bin/${tool}"
    chmod 755 "${APPDIR}/usr/bin/${tool}"
    # xdg-open 是脚本，不需要也不应该交给 linuxdeploy 解析 ELF 依赖
    if [[ "${tool}" != "xdg-open" ]]; then
      EXECUTABLES+=("${APPDIR}/usr/bin/${tool}")
    fi
  else
    echo "::warning::构建环境缺少 ${tool}，内置包不会包含它" >&2
  fi
done

export ARCH="${APPIMAGE_ARCH}"
export DEPLOY_GTK_VERSION=3

echo "→ linuxdeploy：收集 GTK / WebKitGTK 与剪贴板工具依赖"
DEPLOY_ARGS=(
  --appdir "${APPDIR}"
  --desktop-file "${DESKTOP}"
  --icon-file "${ICON}"
  --plugin gtk
)
for exe in "${EXECUTABLES[@]}"; do
  DEPLOY_ARGS+=(--executable "${exe}")
done
linuxdeploy "${DEPLOY_ARGS[@]}"

if [[ ! -x "${APPDIR}/AppRun" ]]; then
  echo "linuxdeploy 没有生成 AppRun" >&2
  exit 1
fi

# 1. AppImage：自包含、免安装，并支持应用内替换升级
echo "→ 生成 AppImage"
ARCH="${APPIMAGE_ARCH}" appimagetool "${APPDIR}" \
  "${ROOT}/DownVid-Wails-${SUFFIX}-${VERSION}.AppImage"

# 2. 自包含 tar.gz：解压后运行 ./AppRun
echo "→ 生成 tar.gz"
tar -czf "${ROOT}/DownVid-Wails-${SUFFIX}-${VERSION}.tar.gz" -C "${APPDIR}" .

# 3. DEB：安装到 /opt/downvid，/usr/bin/downvid 是带 APPDIR 的启动脚本
echo "→ 生成 deb"
DEB_DIR="${STAGE}/deb"
mkdir -p \
  "${DEB_DIR}/DEBIAN" \
  "${DEB_DIR}/opt/downvid" \
  "${DEB_DIR}/usr/bin" \
  "${DEB_DIR}/usr/share/applications" \
  "${DEB_DIR}/usr/share/icons/hicolor/512x512/apps"
cp -a "${APPDIR}/." "${DEB_DIR}/opt/downvid/"
printf '%s\n' \
  '#!/bin/sh' \
  'export APPDIR=/opt/downvid' \
  'exec /opt/downvid/AppRun "$@"' \
  > "${DEB_DIR}/usr/bin/downvid"
chmod 755 "${DEB_DIR}/usr/bin/downvid"
cp "${DESKTOP}" "${DEB_DIR}/usr/share/applications/downvid.desktop"
cp "${ICON}" "${DEB_DIR}/usr/share/icons/hicolor/512x512/apps/downvid.png"
# Debian 版本号里 '-' 是修订分隔符，预发布用 '~' 保证排序正确
DEB_VERSION="${VERSION//-/\~}"
printf '%s\n' \
  'Package: downvid' \
  "Version: ${DEB_VERSION}" \
  'Section: utils' \
  'Priority: optional' \
  "Architecture: ${DEB_ARCH}" \
  'Maintainer: DownVid <xynrin@icloud.com>' \
  'Description: DownVid open-source desktop video downloader.' \
  > "${DEB_DIR}/DEBIAN/control"
chmod 644 "${DEB_DIR}/DEBIAN/control"
dpkg-deb --build --root-owner-group "${DEB_DIR}" \
  "${ROOT}/DownVid-Wails-${SUFFIX}-${VERSION}.deb"

# 4. RPM：与 deb 同样的自包含布局
echo "→ 生成 rpm"
RPM_ROOT="${STAGE}/rpmbuild"
mkdir -p "${RPM_ROOT}"/{BUILD,RPMS,SOURCES,SPECS,SRPMS}
RPM_VERSION="${VERSION//-/_}"
SPEC="${RPM_ROOT}/SPECS/downvid.spec"
cat > "${SPEC}" <<EOF
%global debug_package %{nil}
Name: downvid
Version: ${RPM_VERSION}
Release: 1
Summary: DownVid open-source desktop video downloader
License: MIT
BuildArch: ${RPM_ARCH}

%description
DownVid open-source desktop video downloader.

%install
mkdir -p %{buildroot}/opt/downvid
cp -a "${APPDIR}/." %{buildroot}/opt/downvid/
mkdir -p %{buildroot}/usr/bin
printf '%s\n' '#!/bin/sh' 'export APPDIR=/opt/downvid' 'exec /opt/downvid/AppRun "\$@"' > %{buildroot}/usr/bin/downvid
chmod 755 %{buildroot}/usr/bin/downvid
mkdir -p %{buildroot}/usr/share/applications
cp "${DESKTOP}" %{buildroot}/usr/share/applications/downvid.desktop
mkdir -p %{buildroot}/usr/share/icons/hicolor/512x512/apps
cp "${ICON}" %{buildroot}/usr/share/icons/hicolor/512x512/apps/downvid.png

%files
/opt/downvid
/usr/bin/downvid
/usr/share/applications/downvid.desktop
/usr/share/icons/hicolor/512x512/apps/downvid.png
EOF
rpmbuild --define "_topdir ${RPM_ROOT}" -bb "${SPEC}" >/dev/null
RPM_FILE="$(find "${RPM_ROOT}/RPMS" -name '*.rpm' -print -quit)"
if [[ -z "${RPM_FILE}" ]]; then
  echo "rpmbuild 没有产出 rpm" >&2
  exit 1
fi
cp "${RPM_FILE}" "${ROOT}/DownVid-Wails-${SUFFIX}-${VERSION}.rpm"

ls -lh "${ROOT}"/DownVid-Wails-"${SUFFIX}"-"${VERSION}".*
