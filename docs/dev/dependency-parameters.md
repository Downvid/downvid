# 依赖的完整参数

这份文档回答一个具体问题：**DownVid 到底给 yt-dlp / aria2c / ffmpeg / deno 传了什么参数**。
以前这些只散在代码注释里，改一个值要翻三个文件才能确认影响面。

所有值都以代码为准，本文列出的每个参数都标了来源；代码与本文不一致时以代码为准，
并回来修正本文。

| 依赖 | 来源 | 调用的地方 |
| --- | --- | --- |
| yt-dlp | `~/.downvid/runtime/bin/yt-dlp`（或用户指定） | `app/internal/download/ytdlp_args.go` |
| aria2c | 同上 | `BuildArgs` 的 `--downloader-args` |
| ffmpeg / ffprobe | 同上 | 只由 yt-dlp 调用（`--ffmpeg-location`） |
| deno / node | 同上（也可用系统里已有的） | `--js-runtimes`，探测见 `app/internal/jsruntime` |

---

## 1. yt-dlp

### 1.1 每次调用都带

| 参数 | 值 | 为什么 |
| --- | --- | --- |
| `-o` | 输出模板，默认 `%(title)s.%(ext)s` | 见 1.5 文件名模板 |
| `--no-playlist` | — | 一个链接只下点开的那一条，不下整个播放列表 |
| `--playlist-items` | `1` | 与上一条配合，防止个别 URL 绕过 `--no-playlist` |
| `--encoding` | `utf-8` | 非 UTF-8 系统区域设置（如中文 Windows）下标题会乱码 |
| `--continue` | — | 断点续传。**不要**换 `--force-overwrites`，它等价于关闭续传 |
| `--retries` | `3` | 单次请求失败重试 |
| `--fragment-retries` | `3` | HLS/DASH 分片重试 |
| `--newline` | — | 进度按行刷新，否则 `\r` 会把多行黏在一起 |
| `--progress` | — | `--print` 隐含 `--quiet`，必须显式要求进度 |
| `--progress-template` | 见 1.2 | 进度字段 |
| `--progress-template` | 见 1.2 | 后处理字段 |
| `--print` | `after_move:[dvfile]%(filepath)s` | 最终文件的**绝对路径**，界面据此更新任务 |
| `--concurrent-fragments` | 连接数（见 1.6） | 仅对分片流有效；单 mp4 直链无影响 |
| `--http-chunk-size` | `10M` | 规避「单连接被限速」，常量 `HTTPChunkSize` |
| `--ffmpeg-location` | 边车所在目录 | 传目录而不是文件：yt-dlp 会在其中同时找 ffmpeg 与 ffprobe |

字幕模式（`DownloadMode == "subtitle"`）把 `--print` 换成：

```
after_move:[dvsubs]%(requested_subtitles)j
```

因为字幕模式没有视频文件，要把语言代码与最终路径交给界面。

### 1.2 进度模板（逐字，前端按 `|` 切分）

```
download:[dvp]%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress.speed)s|%(progress.eta)s|%(progress.fragment_index)s|%(progress.fragment_count)s
postprocess:[dvpp]%(progress.postprocessor)s|%(progress.status)s
```

字段顺序是**契约**：前端按下标取值，顺序一变就是进度条乱跳，而且不会报错。
解析在 `app/internal/download/progress_line.go`。

### 1.3 模式差异

| 模式 | 额外参数 |
| --- | --- |
| 视频 | `-f <selector>` + `--merge-output-format mp4` |
| 仅音频 | `-f <format_id>` + `-x --audio-format mp3 --audio-quality 0` + `--postprocessor-args FFmpegMetadata:-write_id3v1 1` + `--postprocessor-args FFmpegExtractAudio:-threads 0` |
| 仅字幕 | `--skip-download --convert-subs srt` + 字幕参数 |
| 视频带字幕 | `--convert-subs srt` + 字幕参数 |

`-write_id3v1 1`：部分车载/老播放器读不到 id3v2 标签。
`-threads 0`：让 ffmpeg 用满可用核心，避免转 MP3 时单线程。

格式选择器（`BuildFormatSelector`）：

| 情况 | selector |
| --- | --- |
| 仅音频 | `<format_id>` |
| 选中的音轨是 m3u8 | `<audio_format_id>` |
| 该格式自带音轨 | `<format_id>/bv*+ba/b` |
| 其他 | `<format_id>+<audio>/<format_id>+bestaudio/<format_id>/bv*+ba/b`，其中 `<audio>` 默认 `bestaudio[ext=m4a]`，指定语言时是 `bestaudio[language^=<lang>]` |

### 1.4 字幕参数

| 用户选择 | 参数 |
| --- | --- |
| 人工字幕 | `--write-subs --sub-langs <逗号分隔>` |
| 自动字幕 | `--write-auto-subs --sub-langs <逗号分隔>` |

两者**必须分开**：yt-dlp 用两个不同的开关，混用会静默跳过其中一类。

### 1.5 文件名模板

- 默认 `%(title)s.%(ext)s`，用户可在设置里改。
- 模板里没有 `%(ext)` 时自动补 `.%(ext)s`。
- 模板里没有区分清晰度的字段时，在扩展名前追加 ` [%(height,format_id)s]`。
  用 `%(height,format_id)s` 而不是 `%(height)sp`：高度可能不存在（纯音频/直链），
  后者会渲染成 `[NAp]` 写进文件名。

### 1.6 连接数

| 设置 | 实际值 |
| --- | --- |
| 未设置（默认） | 8 |
| 关闭加速 | 1（此时不用 aria2） |
| 滑块 4 / 8 / 12 / 16 | 同值，上限 16 |
| 任意值 + YouTube | **最多 8** |

YouTube 超过 8 条连接会被 googlevideo 限流，表现为速度抖动、频繁重试。
`--concurrent-fragments` 与 aria2 的 `--split` 用同一个数。

### 1.7 代理与 JS 运行时

| 条件 | 参数 |
| --- | --- |
| 设置了代理 | `--proxy <url>` |
| YouTube 且找到 JS 运行时 | `--js-runtimes <node|deno>:<绝对路径>` |

`--js-runtimes` 必须带显式 kind：Electron 的二进制路径里没有 `node` 字样，
靠字符串猜会把 Electron 当成 deno 拉起来。运行时最低版本 Node 22.0.0 / Deno 2.3.0，
与 yt-dlp 的 `MIN_SUPPORTED_VERSION` 一致。

---

## 2. aria2c

只在「加速开启 且 连接数 > 1 且 找到 aria2c」时启用，且**只接管 HTTP**：

```
--downloader http:<aria2c 绝对路径>
--downloader dash,m3u8:native
```

HLS / DASH 仍由 yt-dlp 处理，因为它要负责鉴权、分片顺序与合并。

`--downloader-args aria2c:<参数串>`（`%d` = 连接数）：

```
--no-conf=true --continue=true --auto-file-renaming=false --allow-overwrite=true
--max-connection-per-server=%d --split=%d --min-split-size=1M
--file-allocation=none --max-tries=3 --retry-wait=1 --connect-timeout=10 --timeout=15
--lowest-speed-limit=10K --auto-save-interval=1 --check-certificate=true --enable-color=false
--human-readable=false --truncate-console-readout=false --summary-interval=1
```

| 参数 | 为什么 |
| --- | --- |
| `--no-conf=true` | 忽略用户 `~/.aria2/aria2.conf`，否则行为随机器漂移 |
| `--continue=true` | 断点续传 |
| `--auto-file-renaming=false` + `--allow-overwrite=true` | 重下同一文件时覆盖而不是生成 `.1` |
| `--min-split-size=1M` | 小文件不切分，避免碎片请求比正文还多 |
| `--file-allocation=none` | 预分配在 NTFS/APFS 上会卡住大文件 |
| `--auto-save-interval=1` | 每秒写一次控制文件，暂停后能续传 |
| `--summary-interval=1` | 每秒一行进度，界面才有进度可看 |
| `--enable-color=false` / `--human-readable=false` / `--truncate-console-readout=false` | 输出要能被正则解析，不要 ANSI 颜色与 `1.2MiB` 这种人类可读单位 |
| `--lowest-speed-limit=10K` / `--timeout=15` | 卡死的连接尽早断开重试 |

启用 aria2 时额外传：

```
--paths home:<输出目录>
--paths temp:<输出目录>/.downvid-tmp/<taskId>
```

按任务隔离临时目录：中途换引擎时，稀疏片段不会被顺序下载器误认为连续数据；
清理时也只删本任务那一个目录。

---

## 3. ffmpeg / ffprobe

DownVid **不直接调用** ffmpeg，只把它所在目录通过 `--ffmpeg-location` 交给 yt-dlp。
实际用到的能力与参数：

| 场景 | yt-dlp 传给 ffmpeg 的参数 | 说明 |
| --- | --- | --- |
| 音视频合并 | `-c copy`（默认） | 不重编码，秒级完成 |
| 转 MP3 | `-x --audio-format mp3 --audio-quality 0` | 质量 0 = 最高 VBR，码率约 245 kbps |
| MP3 标签 | `-write_id3v1 1` | 兼容老播放器 |
| 转 MP3 线程 | `-threads 0` | 用满核心 |
| 字幕转 SRT | `--convert-subs srt` | 由 ffmpeg 直接转 |

`ffprobe` 用于探测媒体信息（`-version` 判版本，实际探测走 yt-dlp 的 `--dump-json` 分支时按需调用）。

---

## 4. deno / node

| 项目 | 值 |
| --- | --- |
| 用途 | YouTube 的 JS 挑战（signature / nsig）|
| 最低版本 | Node 22.0.0 / Deno 2.3.0 |
| 传给 yt-dlp | `--js-runtimes node:<path>` 或 `deno:<path>` |
| 探测方式 | `node --version` / `deno --version`，解析首行版本号 |

候选路径（不扫描 PATH，见 `app/internal/jsruntime/paths.go`）：

- 托管副本 `~/.downvid/runtime/bin/`
- 设置里手动指定
- 版本管理器目录：nvm、fnm、mise、asdf、Volta、nvm-windows、Homebrew `node@22`（keg-only）、MacPorts

---

## 5. 版本探测

| 二进制 | 参数 |
| --- | --- |
| `yt-dlp` | `--version` |
| `ffmpeg` | `-version` |
| `ffprobe` | `-version` |
| `aria2c` | `--version`（首行是本地化的，解析另有分支） |
| `deno` | `--version`（只取首行里的 deno 版本） |

超时按**候选来源**分两档（`backend/internal/probe`）：

| 候选 | 超时 | 为什么 |
| --- | --- | --- |
| 托管副本 `~/.downvid/runtime/bin/` | 15 秒 | yt-dlp 的 macOS 版是 PyInstaller 单文件，首次执行实测 8–12 秒 |
| 系统里已有的 | 5 秒 | 通常是 zipapp，0.2 秒就够；卡死的候选有一堆，不能每个都给 15 秒 |

最低版本：yt-dlp 2024 及以上（按年份判）、ffmpeg / ffprobe 4+、deno 2.3+、aria2 1.36+。
版本号从首行非空输出里解析；解析失败按「不可用」处理，而不是当成正常。
探测结果缓存 60 秒（`app/internal/deps`）。

---

## 6. 改参数时的检查清单

1. 改 yt-dlp 参数 → `app/internal/download/ytdlp_args_test.go` 的断言要一起更新
   （它逐字钉住了参数顺序与默认值）。
2. 改进度模板 → 同时改 `app/internal/download/progress_line.go` 与前端解析，
   两边都按 `|` 下标取值。
3. 改连接数 → `shared/acceleration.ts`、`NormalizeAcceleration`、设置页滑块三处一致。
4. 改探测超时 → `backend/internal/probe`，并在 `AGENTS.md` 的依赖章节同步。
