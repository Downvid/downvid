# 安装指南

本文档详细介绍如何在各平台安装 DownVid。

---

## 目录

- [直接下载安装（推荐）](#直接下载安装推荐)
- [macOS 安装](#macos-安装)
- [Windows 安装](#windows-安装)
- [Linux 安装](#linux-安装)
- [从源码构建](#从源码构建)

---

## 直接下载安装（推荐）

**这是绝大多数用户应该选择的方式。** 安装包**不内置** yt-dlp 与 ffmpeg：启动时会自动识别机器上已安装的版本并直接复用，识别不到时会在「设置 → 运行依赖」里提示你一键下载（带 SHA-256 校验，装在 DownVid 自己的数据目录里，不污染系统）。

### 下载地址

👉 **[点击这里前往 Releases 页面下载最新版](https://github.com/Downvid/downvid/releases/latest)**

### 选择正确的文件

产物内嵌原生 Webview 界面与依赖边车（不含 yt-dlp / ffmpeg），Linux 包还把
GTK / WebKitGTK 与剪贴板工具一起带上，装完不需要再补系统运行库：

| 你的系统 | 安装包 | 便携版 / 其他格式 |
|----------|--------|-------------------|
| macOS（Apple 芯片 / Intel 通用） | `DownVid-Wails-mac-universal-<版本>.dmg` | `DownVid-Wails-mac-universal-<版本>.zip` |
| Windows x64 | `DownVid-Wails-windows-x64-<版本>-installer.exe` | `DownVid-Wails-windows-x64-<版本>.zip` |
| Linux x64 / arm64 | `DownVid-Wails-linux-<arch>-<版本>.AppImage`（推荐，免安装）<br />`DownVid-Wails-linux-<arch>-<版本>.deb` · `.rpm` | `DownVid-Wails-linux-<arch>-<版本>.tar.gz` |

> 💡 **提示**：macOS 的 `.dmg` 拖入「应用程序」即可；Windows 的安装器会创建快捷方式并支持应用内更新，`.zip` 解压即用；
> Linux 的 AppImage 加执行权限就能运行，`.deb` / `.rpm` 交给包管理器安装，`.tar.gz` 解压后运行 `./AppRun`。
> Linux 提供 `x64` 与 `arm64` 两种架构，按机器选择（`uname -m`）。

> ⚠️ **怎么知道自己是 Apple Silicon 还是 Intel？**
> 点击左上角苹果图标 → "关于本机" → 查看"芯片"一栏。如果显示 Apple M1/M2/M3/M4 就是 Apple Silicon，如果显示 Intel 就是 x64。

---

## macOS 安装

1. 下载并打开 `DownVid-Wails-mac-universal-<版本>.dmg`
2. 把 `DownVid.app` 拖到「应用程序」文件夹（也可以解压 `.zip` 便携包手动拖入）
3. 首次打开时，macOS 可能会阻止你运行（见下）

### 解决 macOS "无法打开" 警告

macOS 默认只允许运行 App Store 中的应用。首次打开 DownVid 时你会看到类似这样的警告：

> "DownVid" 无法打开，因为无法验证开发者。

**解决方法（任选一种）：**

#### 方法 A：右键打开（最简单）

1. 在"应用程序"文件夹中找到 `DownVid`
2. **右键点击**（或按住 Control 点击）
3. 选择 **"打开"**
4. 在弹出的对话框中再次点击 **"打开"**
5. 之后就可以正常双击打开了

#### 方法 B：系统设置中放行

1. 打开 **"系统设置"**（或"系统偏好设置"）
2. 进入 **"隐私与安全性"**
3. 在"安全性"部分你会看到一条关于 DownVid 被阻止的消息
4. 点击 **"仍要打开"**
5. 输入密码确认

#### 方法 C：终端命令（高级用户）

```bash
# 移除下载标记（让 macOS 不再阻止）
xattr -cr /Applications/DownVid.app
```

> 应用内更新下载的新版本会自动去除隔离属性并重新签名，这一步不用你手动做；
> 首次安装时请按上面的任一方法放行一次。

### macOS 权限说明

DownVid **不需要**任何特殊权限：
- ❌ 不需要辅助功能权限
- ❌ 不需要屏幕录制权限
- ❌ 不需要完全磁盘访问权限
- ✅ 只需要正常的网络访问和文件读写权限

### 运行依赖（不用自己装）

打开「设置 → 运行依赖」，可以看到每一项的**版本、来源（DownVid 托管 / 手动指定）与完整路径**，以及没找到时的原因。点「重新检测」可刷新。

- **显示「DownVid 托管」**：由应用下载，可点「更新」重新下载到清单里的版本
- **显示缺失**：点「下载」，应用会装到 `~/.downvid/runtime/bin`，不需要 Homebrew、Python 或 Node
- **Deno**：只在解析 YouTube 时用到（yt-dlp 解析 YouTube 需要 JS 运行时）。新电脑上
  点一下就能装好；已经装了 Node.js 22+ 的机器会直接用现成的那份
- **手动指定**：只对探测生效，适合想复用自己那份二进制的用户

> 应用**不会**去扫描 PATH 或 Homebrew 目录。缺什么就在这一页下载什么，
> 装完立即生效、不用重启。

---

## Windows 安装

产物是安装器 `DownVid-Wails-windows-x64-<版本>-installer.exe` 与绿色版
`DownVid-Wails-windows-x64-<版本>.zip`：

1. 安装器：双击运行，按提示安装；支持应用内静默更新
2. 绿色版：解压到任意目录，双击 `downvid.exe` 运行；不写注册表，更新需手动替换

### Windows Defender / 杀毒软件警告

开源项目没有代码签名证书，Defender 可能弹出警告：

1. SmartScreen 提示「Windows 已保护你的电脑」时 → **更多信息** → **仍要运行**
2. 若被隔离 → 在杀毒软件的隔离区恢复，并添加信任

### Windows 常见路径

| 内容 | 路径 |
|------|------|
| 用户数据 | `C:\Users\用户名\AppData\Roaming\DownVid\` |
| 下载历史 | `C:\Users\用户名\.downvid\download-history.json` |
| 运行依赖 | `C:\Users\用户名\.downvid\runtime\bin\` |
| 设置 | 同上「用户数据」目录下的 `settings.json` |

---

## Linux 安装

提供 `x64` 与 `arm64` 两种架构，按 `uname -m` 选择（`x86_64` → `x64`，`aarch64` → `arm64`）。
每个架构都有四种格式，**运行库已打包进产物，不需要手动安装 GTK / WebKitGTK**：

| 格式 | 适合场景 | 安装 / 运行 |
|------|----------|-------------|
| `.AppImage` | 推荐，免安装，支持应用内更新 | `chmod +x DownVid-Wails-linux-<arch>-*.AppImage && ./DownVid-Wails-linux-<arch>-*.AppImage` |
| `.deb` | Debian / Ubuntu | `sudo apt install ./DownVid-Wails-linux-<arch>-*.deb` |
| `.rpm` | Fedora / RHEL / openSUSE | `sudo dnf install ./DownVid-Wails-linux-<arch>-*.rpm` 或 `sudo rpm -i ...` |
| `.tar.gz` | 任意发行版，便携 | `tar -xzf ... && cd 解压目录 && ./AppRun` |

- **免依赖**：包内自带 GTK3 / WebKitGTK 与剪贴板工具（`wl-paste` / `wl-copy` / `xclip` / `xsel` / `xdg-open`），
  目标机器无需预装这些运行库；`.deb` / `.rpm` 安装到 `/opt/downvid`，不通过 apt/dnf 拉取额外依赖。
- **应用内更新**：只有 AppImage 支持自替换升级（通过 `APPIMAGE` 环境变量定位原文件）；
  `.deb` / `.rpm` 请用系统包管理器升级，`.tar.gz` 需手动替换。
- **没有 FUSE**：AppImage 无法挂载时可用 `./DownVid-*.AppImage --appimage-extract-and-run`，
  或直接使用 `.tar.gz`。

### 集成到桌面环境（可选）

AppImage / `.deb` / `.rpm` 已自带 `.desktop` 与图标；手动解压 `.tar.gz` 或想固定 AppImage 时可自行创建：

```bash
mkdir -p ~/.local/share/applications
cat > ~/.local/share/applications/downvid.desktop << 'EOF'
[Desktop Entry]
Name=DownVid
Exec=/path/to/DownVid.AppImage
Icon=downvid
Type=Application
Categories=AudioVideo;Network;Utility;
EOF
```

### Wayland / X11

打包后的 AppRun 默认用 X11（XWayland）后端以避开 Wayland 下的崩溃；如遇到显示问题可显式用
`GDK_BACKEND=x11 ./DownVid-*.AppImage` 启动。

## 从源码构建

如果你需要修改源码或参与开发，请参考 [从源码构建指南](./build-from-source.md)。

---

## 下一步

- 遇到问题？查看 [故障排除指南](./troubleshooting.md)
- 有疑问？查看 [常见问题](./faq.md)
