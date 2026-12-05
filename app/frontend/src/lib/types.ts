/**
 * 前端类型契约。
 *
 * 这些类型与 Go 侧的结构体**逐字对应**（字段名即 JSON 键），
 * 改这里等于改前后端契约：改错了不会有类型错误，只会让界面显示空白。
 *
 * 命名去掉了 `Demo` 前缀——原来的 `DemoVideo` 现在就是产品里的 `VideoInfo`。
 */
import type { Dialog, Mode, TaskStatus } from './constants'
export type { Dialog }

/** 站点标识 */
export type PlatformId =
  | 'bilibili'
  | 'youtube'
  | 'douyin'
  | 'xiaohongshu'
  | 'instagram'
  | 'kuaishou'
  | 'other'

/** 一个可选的视频格式（对应后端 `parse.Format`） */
export interface FormatOption {
  /** yt-dlp 的 format_id */
  id: string
  /** 展示标签（「1080P」这类，由后端给 quality） */
  label: string
  ext: string
  sizeBytes: number
  height?: number
  fps?: number
  codec?: string
  /** 是否推荐（后端已按兼容性排序，首个即推荐） */
  recommended?: boolean
  hasAudio?: boolean
}

/** 纯音频格式 */
export interface AudioOption {
  id: string
  label: string
  kbps: number
  ext: string
  sizeBytes: number
  codec?: string
}

/** YouTube 多音轨 */
export interface TrackOption {
  id: string
  name: string
  lang: string
  /**
   * 该音轨对应的 yt-dlp format id。
   *
   * **必须带**：后端要靠它把格式选择器拼成 `bestaudio[language^=xx]`，
   * 或者（m3u8 音轨）直接用这个 format id。少了它，用户在界面上选的语言
   * 完全不起作用——下下来的还是默认音轨，而且没有任何提示。
   */
  formatId: string
  /** m3u8 音轨要单独处理（不能走 `bestaudio` 选择器） */
  isM3u8?: boolean
}

/** 字幕 */
export interface SubtitleOption {
  id: string
  lang: string
  name: string
  ext: string
  auto?: boolean
}

/**
 * 一次解析的结果。
 *
 * 对应后端 `parse.VideoInfo` 在前端加工后的形状：
 * `platformId` / `platformName` / `host` 是**展示层**信息，由前端从 URL 推断
 * （平台名要翻译，后端给死文案就没法 i18n）。
 */
/** 歌曲识别结果（后端 `parse.MusicInfo`）。 */
export interface MusicInfo {
  isMusic: boolean
  track?: string
  artist?: string
  album?: string
  year?: number
}

export interface VideoInfo {
  /**
   * 平台侧的视频 ID（yt-dlp 的 `info.id`）。
   *
   * 判重的第一依据：同一条视频在不同分享入口下 URL 不同，但 ID 相同。
   * 见 `lib/identity.ts`。
   */
  id: string
  url: string
  platformId: PlatformId
  platformName: string
  host: string
  title: string
  uploader: string
  duration: number
  thumbnail: string
  formats: FormatOption[]
  audios: AudioOption[]
  tracks: TrackOption[]
  subtitles: SubtitleOption[]
  /** 自动生成的字幕（机器转录），与人工字幕分开列 */
  automaticCaptions: SubtitleOption[]
  /**
   * 歌曲信息。非空表示这条链接是歌曲而不是视频。
   *
   * 界面据此把「选画质」换成「选音质」，标题显示成「歌手 - 曲名」。
   */
  music?: MusicInfo
  needsCookies: boolean
  notice?: string
  /** 后端缓存的原始 info JSON（下载时 --load-info-json 用） */
  cacheFile?: string
  /**
   * 平台 CDN 直链（仅抖音/快手）。
   *
   * 有它时下载**不经过 yt-dlp**：这两家的直链有效期只有几分钟，
   * 交给 yt-dlp 会二次请求平台接口、拿不到同一份地址。
   */
  directUrl?: string
}

/** 一条下载历史（对应后端 `history.Record`） */
export interface HistoryItem {
  id: string
  /** 视频身份（`平台:ID`），判重用；旧记录没有 */
  videoId?: string
  /** 下载变体键（视频身份 + 模式 + 清晰度/字幕），判重首选；旧记录没有 */
  variantKey?: string
  title: string
  thumbnail: string
  url: string
  filePath: string
  quality: string
  ext: string
  mode: Mode
  sizeBytes: number
  createdAt: number
  /** 展示期字段：文件是否还在（不落盘） */
  fileExists: boolean
}

/** 一个下载任务 */
export interface TaskItem {
  id: string
  /** 视频身份，跨 URL 形态稳定（见 lib/identity.ts） */
  videoId?: string
  /** 下载变体键；同一视频的同一产物只能有一个 */
  variantKey?: string
  title: string
  thumbnail: string
  url: string
  mode: Mode
  quality: string
  /** 文件名里的清晰度标签（`144p` / `144p60`），见 lib/filename.ts */
  qualityTag?: string
  ext: string
  totalBytes: number
  /** 后端本次实际报告的总字节数；0 表示「流没有总量」（HLS/DASH），与解析估算分开 */
  reportedTotal?: number
  bytesDone: number
  /** 多流进度：第几条 / 共几条（视频+音频 = 2） */
  streamIndex?: number
  streamCount?: number
  progress: number
  speedBps: number
  etaSec: number
  status: TaskStatus
  createdAt: number
  startedAt: number
  /**
   * 这个任务实际下载的格式 / 音轨 / 字幕。
   *
   * **必须存在任务上，不能从解析面板现取**：暂停后点「继续」时，用户很可能
   * 已经解析了另一个视频（甚至清空了结果），此时 `currentPick()` 拿到的是
   * 完全不相干的格式——续传会下成另一个清晰度，而界面上的任务标题还是旧的。
   * 这个 bug 的表现是「继续之后进度从头开始、文件名也变了」。
   */
  formatId: string
  /**
   * 这个格式是否**自带音轨**。
   *
   * 它决定后端拼出的格式选择器：`hasAudio` 时是 `<id>/bv*+ba/b`
   * （单文件带音频），否则是 `<id>+bestaudio`（视频流 + 单独音轨）。
   * 猜错的结果是「下到没有声音的视频」，而这一点在进度条上完全看不出来。
   * 所以必须随任务一起保存，续传时原样用。
   */
  hasAudio: boolean
  /**
   * 选中的音轨快照（仅 YouTube 多音轨）。
   *
   * 存完整对象而不是只存 id：后端要的是 `formatId` + `language` + `isM3u8`
   * 三样，只存 id 的话续传时还得回去查解析结果——而那份结果可能已经被
   * 用户换成别的视频了。
   */
  audioTrack?: { formatId: string; language: string; isM3u8?: boolean }
  /**
   * 平台 CDN 直链（仅抖音/快手）。
   *
   * 固化在任务上：它是几十分钟后过期的地址，续传时若回去读解析面板，
   * 可能已经指向另一个视频了。
   */
  directUrl?: string
  /** 解析缓存的 info JSON 路径（下载时 --load-info-json 用） */
  cacheFile?: string
  /** 选中的**人工**字幕语言码 */
  subtitles: string[]
  /**
   * 选中的**自动**字幕语言码。
   *
   * 与 subtitles 分开存而不是加 `auto:` 前缀塞进同一个数组：
   * 后端要据此分别传 `--write-subs` 与 `--write-auto-subs`（yt-dlp 不会
   * 因为语言码相同就自己分辨——只传 `--write-subs` 时自动字幕一条都下不到）。
   */
  autoSubtitles: string[]
  /** 最近 24 次采样的速度（画迷你折线用） */
  speedHistory: number[]
  filePath: string
  error?: string
  statusMessage?: string
}

/** 一个运行依赖（对应后端 `deps.Result` / `Dependency`） */
export interface DepItem {
  /**
   * 后端返回的 kind（`yt-dlp` / `ffmpeg` / `ffprobe` / `aria2`）。
   *
   * **注意不是二进制名**：aria2 的可执行文件叫 `aria2c`，但 kind 是 `aria2`。
   * 曾经设置页按 `aria2c` 查找，于是「加速页永远显示未找到 aria2c」
   * 而后端其实已经探测到了——两种命名混用不会有任何报错。
   */
  id: string
  name: string
  /** 是否已找到 */
  found: boolean
  /** 可选依赖（ffprobe / aria2）：缺失不影响基本下载 */
  optional: boolean
  path?: string
  version?: string
  /** 来源：system / managed / manual / scanned */
  source?: string
  /** 找到了但版本过旧 */
  stale?: boolean
  /** 未找到的原因 */
  reason?: string
  /** 二进制形态（仅 yt-dlp）：zipapp 启动 0.4s / native 首次 9~12s */
  form?: string

  /** ===== 以下是**界面态**，不是后端字段 ===== */

  /** 三态：`ready` 可用 / `outdated` 版本过旧 / `missing` 未找到 */
  status: 'ready' | 'outdated' | 'missing'
  /** 是否为必需依赖（`!optional` 的镜像，模板里读起来更顺） */
  required: boolean
  /** 正在下载安装 */
  busy: boolean
  /** 安装进度 0..1 */
  progress: number
}

/** 更新状态机 */
export type UpdateStatus =
  | 'idle'
  | 'checking'
  | 'latest'
  | 'available'
  | 'downloading'
  | 'downloaded'
  | 'error'

/** 设置分区（设置页的侧栏） */
export type SettingsSection = 'download' | 'acceleration' | 'network' | 'update' | 'deps' | 'plugins' | 'appearance' | 'language'

/** 一条 toast */
export interface ToastItem {
  id: number
  text: string
  kind: 'info' | 'success' | 'error'
  at: number
}

/** 插件列表里的一条（对应后端 `PluginEntryView`）。 */
export interface PluginEntry {
  id: string
  name: string
  description?: string
  repo: string
  author?: string
  sites?: string[]
  /** emoji 或图片地址；空则界面用名称首字 */
  icon?: string
  /** 索引里的最新版本 */
  version?: string
  /** 本机已装版本（未装为空） */
  installedVersion?: string
  installed: boolean
  /** 非空表示装了但加载失败，界面要显示原因而不是让用户以为装好了 */
  loadError?: string
  /**
   * 非空表示**不允许安装**（当前只用于风险声明不达标）。
   *
   * 界面据此禁用安装按钮——让用户点了才看到失败，是最差的一种提示。
   */
  blockedReason?: string
}

/** 插件页数据（对应后端 `PluginListView`）。 */
export interface PluginList {
  entries: PluginEntry[]
  /** 拉索引失败的原因；此时 entries 里仍有本机已安装的插件 */
  indexError?: string
  /** 插件目录，界面用来提示手动放哪里 */
  dir: string
}
