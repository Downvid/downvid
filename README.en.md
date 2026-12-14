<a href="https://github.com/dhjfgks/zzz" target="_blank" rel="noopener noreferrer">
<div style="display:flex;align-items:center;gap:18px;padding:22px 26px;margin:0 8px 8px 0;background:#ffe81a;border:2px solid #111;border-radius:4px;box-shadow:6px 6px 0 #111;font-family:-apple-system,'PingFang SC','Hiragino Sans GB',sans-serif;">
  <span style="font-size:26px;line-height:1">🔥</span>
  <div>
    <div style="font-size:22px;font-weight:800;color:#111;letter-spacing:.01em">如果你想要创建这么火的项目</div>
    <div style="margin-top:6px;font-size:15px;font-weight:600;color:#111">可以 <span style="background:#111;color:#ffe81a;padding:1px 8px;border-radius:2px;font-family:ui-monospace,Menlo,monospace">github.com/dhjfgks/zzz</span></div>
  </div>
</div>
</a>

<div align="center">

<p>
  <a href="./README.md"><img src="https://img.shields.io/badge/%E7%AE%80%E4%BD%93%E4%B8%AD%E6%96%87-64748b?style=for-the-badge" alt="简体中文" /></a>
  <a href="./README.en.md"><img src="https://img.shields.io/badge/English-f59e0b?style=for-the-badge" alt="English" /></a>
  <a href="./README.tr.md"><img src="https://img.shields.io/badge/T%C3%BCrk%C3%A7e-64748b?style=for-the-badge" alt="Türkçe" /></a>
</p>

<img src="app/build/appicon.png" alt="DownVid" width="112" />

<h1>DownVid</h1>

<p><b>Save the videos you love, right to your disk.</b><br />
<sub>Open source · Cross-platform · No watermark · No ads · Everything runs locally</sub></p>

<!-- Live numbers come from shields.io; platforms and licence are static values -->
<p>
  <a href="https://github.com/Downvid/downvid/releases/latest"><img src="https://img.shields.io/github/v/release/Downvid/downvid?style=flat-square&label=release&logo=github&color=0284c7" alt="Latest release" /></a>
  <a href="https://github.com/Downvid/downvid/releases"><img src="https://img.shields.io/github/downloads/Downvid/downvid/total?style=flat-square&label=downloads&logo=github&color=2563eb" alt="Downloads" /></a>
  <a href="https://github.com/Downvid/downvid/stargazers"><img src="https://img.shields.io/github/stars/Downvid/downvid?style=flat-square&label=Stars&logo=github&color=eab308" alt="Stars" /></a>
  <a href="https://github.com/Downvid/downvid/forks"><img src="https://img.shields.io/github/forks/Downvid/downvid?style=flat-square&label=Forks&logo=github&color=64748b" alt="Forks" /></a>
  <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-7c3aed?style=flat-square&logo=opensourceinitiative&logoColor=white" alt="MIT" /></a>
  <img src="https://img.shields.io/badge/macOS%2011%2B%20%7C%20Windows%2010%2B%20%7C%20Linux%20x64-1f2937?style=flat-square&logo=linux&logoColor=white" alt="Platforms" />
  <a href="https://github.com/Downvid/downvid/actions/workflows/codeql.yml"><img src="https://img.shields.io/github/actions/workflow/status/Downvid/downvid/codeql.yml?branch=main&style=flat-square&label=CodeQL&logo=github&color=16a34a" alt="CodeQL" /></a>
</p>

<p>
  <a href="https://downvid.yxxbc.bid"><b>Website</b></a> ·
  <a href="https://github.com/Downvid/downvid/releases"><b>Download</b></a> ·
  <a href="./docs/installation.md">Install guide</a> ·
  <a href="./docs/troubleshooting.md">Troubleshooting</a> ·
  <a href="https://github.com/Downvid/downvid/issues">Issues</a> ·
  <a href="https://t.me/downvidchat">Telegram group</a>
</p>

<p>
  <a href="https://trendshift.io/repositories/180707?utm_source=trendshift-badge&amp;utm_medium=badge&amp;utm_campaign=badge-trendshift-180707" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/trendshift/repositories/180707/monthly?language=Go" alt="Downvid/downvid | Trendshift" width="250" height="55" /></a>
</p>

<table>
<tr>
<td width="50%" valign="top">
<a href="docs/asses/appview-en.png"><img src="docs/asses/appview-en.png" alt="DownVid home screen: paste a link to parse" width="100%" /></a>
</td>
<td width="50%" valign="top">
<a href="docs/asses/parse-en.png"><img src="docs/asses/parse-en.png" alt="Parsed result: video / audio / subtitle modes grouped by resolution and frame rate" width="100%" /></a>
</td>
</tr>
</table>

</div>

> [!IMPORTANT]
> DownVid is a GUI for [yt-dlp](https://github.com/yt-dlp/yt-dlp). It contains **no** code that
> breaks or bypasses technical protection measures. Please respect local laws, platform terms and
> copyright; you are responsible for how you use it. The app can load third-party **plugins** to
> extend site support — plugins are written and published by others, **not part of this project**,
> and are not controlled by it. See [plugin docs](docs/dev/plugins.md).

## Why DownVid

<table>
<tr>
<td width="33%" valign="top">

**⚡ Paste and go**

A bare link, a whole share message, or a dragged file. Links are extracted automatically, results are sorted by quality, one click to download.

</td>
<td width="33%" valign="top">

**🎯 Original quality**

No re-encoding, no second pass. YouTube 8K / 60fps, Bilibili 4K — you get exactly the file the platform serves.

</td>
<td width="33%" valign="top">

**🚀 Multi-connection**

aria2 segmented downloading, 8 connections by default; resume and pause without starting over.

</td>
</tr>
<tr>
<td width="33%" valign="top">

**🔒 Local only**

Parsing, downloading, merging and subtitles all happen on your machine. No account, no cloud, no telemetry.

</td>
<td width="33%" valign="top">

**🧩 Extensible**

Install a plugin when a site isn't supported. Plugins only answer "what is this" — this app still moves the bytes.

</td>
<td width="33%" valign="top">

**🖥️ Same on every OS**

macOS (Universal), Windows x64 and Linux x64 share one UI and one behaviour; updates happen in-app.

</td>
</tr>
</table>

## Features

| | Capability | Details |
|:--|:--|:--|
| 📥 | **One-click download** | Paste a link or a share message; results grouped by resolution, frame rate and codec |
| 🎚️ | **Quality / tracks / subtitles** | Video, audio-only and subtitles as separate modes; YouTube multi-audio and multi-language subtitles |
| ⏸️ | **Resume** | Pause kills the whole process tree; resume continues from the bytes already written |
| 🚀 | **Concurrent acceleration** | aria2 segmentation with adjustable connections; HLS / DASH stay on the native downloader |
| 🗂️ | **Queue and history** | Multi-task queue, drag to reorder, retry failures; jump to the file's folder from history |
| 🧩 | **Plugins** | Third-party plugins extend site support; permissions are declared per manifest |
| 🌗 | **Themes and languages** | Follow the system or pick manually; 简体中文, English, Türkçe |
| 🔄 | **In-app updates** | Check, download and install from the app, including silent updates |

## Supported sites

Works out of the box; many other sites work through yt-dlp's generic extractor:

`YouTube` `Bilibili` `Douyin` `Kuaishou` `Xiaohongshu` `Weibo` `Twitter / X` `Instagram` `TikTok` `Vimeo` `Twitch` `SoundCloud` `Youku` `Tencent Video` `iQIYI`

> Site redesigns can break extraction temporarily — usually fixed by updating yt-dlp in
> **Settings → Dependencies**. For unsupported sites, try a [plugin](docs/dev/plugins.md).

## Install

| OS | Arch | Installer | Portable |
|:--|:--|:--|:--|
| 🍎 **macOS 11+** | Universal<br /><sub>Apple silicon + Intel</sub> | [`.dmg`](https://github.com/Downvid/downvid/releases/latest) | [`.zip`](https://github.com/Downvid/downvid/releases/latest) |
| 🪟 **Windows 10/11** | x64 | [`-installer.exe`](https://github.com/Downvid/downvid/releases/latest) | [`.zip`](https://github.com/Downvid/downvid/releases/latest) |
| 🐧 **Linux** | x64 | [`.deb`](https://github.com/Downvid/downvid/releases/latest)<br /><sub>Debian / Ubuntu</sub> | [`.tar.gz`](https://github.com/Downvid/downvid/releases/latest) |

- **macOS**: the app is not signed with a paid Apple certificate. If macOS blocks the first launch, allow it in **System Settings → Privacy & Security → Open Anyway**.
- **Windows**: the installer creates shortcuts and supports silent in-app updates; the portable zip runs as-is.
- **Linux**: extract the tarball, then `chmod +x downvid && ./downvid`.

yt-dlp and FFmpeg are **not bundled**: existing system installs are reused, and missing tools can be
downloaded from **Settings → Dependencies**. See the [install guide](docs/installation.md) for details.

## Build from source

<details>
<summary><b>Requirements and commands</b></summary>

| Dependency | Version |
|:--|:--|
| Node.js | ≥ 22 |
| pnpm | ≥ 8 |
| Go | ≥ 1.27.3 |
| Wails CLI | v2.16 |

```bash
git clone https://github.com/Downvid/downvid.git
cd downvid
pnpm install
pnpm --dir app/frontend install

# Full single-binary build (with the dependency sidecar)
bash app/scripts/build.sh

# UI hot-reload during development (no sidecar)
(cd app && wails dev)
```

Per-platform notes and troubleshooting live in the [build guide](docs/build-from-source.md).

</details>

## FAQ

<details>
<summary><b>Downloads are slow, or stuck at 99%?</b></summary>

Check **Settings → Dependencies** for aria2; without it acceleration is off and downloads use a
single connection. Also note YouTube throttles above 8 connections — the app caps it at 8.

</details>

<details>
<summary><b>Extraction fails with "signature required" or a CAPTCHA?</b></summary>

Douyin and similar sites require a signature generated by their own scripts. The app uses a temporary
session of your local Chrome / Edge to resolve them. If no Chromium-based browser is installed,
install one — or configure cookies in **Settings → Cookies**.

</details>

<details>
<summary><b>Why does macOS say the developer cannot be verified?</b></summary>

The app is not signed with a paid Apple certificate. Allow it once in
**System Settings → Privacy & Security**.

</details>

<details>
<summary><b>Can it download members-only or paid content?</b></summary>

Only content you already have access to. The app does not bypass paywalls or DRM.

</details>

More in [troubleshooting](docs/troubleshooting.md).

## Contributing

Issues and PRs are welcome. Please read [AGENTS.md](AGENTS.md) first — it documents the architecture
boundaries, testing requirements and code style that CI enforces.

```bash
pnpm --dir app/frontend check   # type check
pnpm --dir app/frontend test    # UI unit tests
(cd app && go test ./...)       # Go unit tests
pnpm test                       # cross-language contract tests
```

### Contributors

Thanks to everyone who made DownVid better:

<a href="https://github.com/Downvid/downvid/graphs/contributors">
  <img src="https://contrib.rocks/image?repo=Downvid/downvid" alt="Contributors" />
</a>

Turkish README by [@Burakceliks](https://github.com/Burakceliks).

## Sponsorship and business

**The app is fully open source, contains no advertising, and never will.** If it helps you, you can
support ongoing maintenance:

<table>
<tr>
<td align="center" width="240" valign="top">
  <img src="app/frontend/src/assets/donate.jpg" alt="WeChat QR" width="168" /><br /><br />
  <b>WeChat tip</b>
</td>
<td align="center" width="240" valign="top">
  <a href="https://afdian.com/a/xynrin"><img src="https://pic1.afdiancdn.com/static/img/welcome/button-sponsorme.png" alt="Afdian" width="168" /></a><br /><br />
  <b><a href="https://afdian.com/a/xynrin">Afdian</a></b>
</td>
</tr>
</table>

- 💖 **Other ways**: [xynrin@icloud.com](mailto:xynrin@icloud.com?subject=%5BDownVid%5D%20Sponsorship)
- 💼 **Business**: [xynrin@icloud.com](mailto:xynrin@icloud.com?subject=%5BDownVid%5D%20Business)

## About

DownVid is an open-source, cross-platform desktop GUI for yt-dlp, maintained by the
[DownVid](https://github.com/Downvid) organisation. It **contains no ads, and never will** — no
banner, no bundled plugin, no telemetry. Sponsorship funds maintenance; business enquiries are for
project-level placement on the website and README, never inside the app.

<table>
<tr>
<td width="50%" valign="top">

**Stack**

- **Go 1.27** — all business logic, 18 internal packages with no cross-imports
- **Wails v2.16** — desktop shell, generates TypeScript bindings
- **Svelte 5 + TypeScript** — UI with runes
- **Tailwind v4** — CSS-first with semantic colour tokens
- **yt-dlp + FFmpeg** — extraction, download and muxing
- **aria2c** (optional) — segmented acceleration

</td>
<td width="50%" valign="top">

**Layers**

```text
app/frontend        Svelte UI and browser preview
app/*.go            Wails shell: plumbing only, no rules
app/internal/*      Business logic (18 packages, unit-tested)
  parse             extraction, format normalisation, direct URLs
  download          yt-dlp args, progress lines, process tree
  fetch             native segmented downloader
  history           atomic writes with corruption backup
  settings          normalisation and merge-writes
  deps / sidecar    dependency detection and install
backend/            dependency sidecar (separate binary)
```

</td>
</tr>
</table>

<details>
<summary><b>Repository layout</b></summary>

```text
.
├── app/                  Wails desktop app (Go + Svelte)
│   ├── frontend/         UI (standalone pnpm package)
│   ├── internal/         business logic, 18 independent packages
│   └── cmd/              CLI and container entry points
├── backend/              dependency sidecar (yt-dlp, ffmpeg, aria2)
├── shared/               constants shared by app, site and docs
├── docs/                 architecture, build, plugin and troubleshooting docs
├── scripts/              release, lint and generation scripts
├── tests/                cross-language contract and release tests
└── website/              marketing site (buildless static site)
```

</details>


## Star History

<a href="https://star-history.com/#Downvid/downvid&Date">
  <img src="https://api.star-history.com/svg?repos=Downvid/downvid&type=Date" alt="Star History" width="100%" />
</a>

## License

Released under the **MIT** licence and maintained by the [DownVid](https://github.com/Downvid)
organisation. Extraction and downloading are powered by [yt-dlp](https://github.com/yt-dlp/yt-dlp)
and [FFmpeg](https://ffmpeg.org/); acceleration by [aria2](https://aria2.github.io/).
Full copyright and licence notices are in [LICENSE](./LICENSE).

<div align="center">
<br />
<a href="https://github.com/Downvid/downvid">DownVid</a> · Made with care by <a href="https://github.com/Xynrin">Xynrin</a>
</div>
