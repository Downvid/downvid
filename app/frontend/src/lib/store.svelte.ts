/**
 * 应用状态机（单例）。
 *
 * 一个类实例 = 整个应用的状态。组件只读它、调它的方法。
 *
 * ## 与旧版（演示版）的差别
 *
 * 旧版每个方法里都是 `await sleep(1100)` + `Math.random()` 造假进度。
 * 现在**全部走后端**：
 *
 * | 行为 | 后端接口 |
 * |---|---|
 * | 解析 | `parseUrl()` → `Parse` |
 * | 下载 | `startDownload()` → `StartDownload` |
 * | 进度 | `onProgress()` 订阅 `download:progress` 事件 |
 * | 暂停 | `pauseDownload()` |
 * | 历史 | `historyList` / `historyAdd` / `historyDelete` |
 * | 依赖 | `detectDeps` / `installDeps` / `onDepsProgress` |
 * | 设置 | `loadSettings` / `saveSettings` |
 * | 更新 | `checkUpdate` |
 * | 系统 | `openPath` / `showInFolder` / `openExternal` / `diskSpace` |
 *
 * ## 保留的三条硬规则（都是真实产品的行为，不是演示的凑数）
 *
 * 1. **最多 3 个任务并发**（`downloading` / `merging` 占槽）
 * 2. **暂停不占槽**；继续要先回 `queued` 再调度
 * 3. **合并阶段单独展示**，完成后才写历史
 *
 * 注意规则 1 应该由**主进程**保证（它是唯一知道真实并发的地方），
 * 前端这份只是「别一次发 10 个请求」的本地节流。两者不一致时
 * 以主进程为准——前端多发的会被后端排队或拒绝。
 */
import {
  appBuildDate,
  appVersion,
  checkUpdate as backendCheckUpdate,
  defaultDownloadDir,
  depsSummary,
  detectDeps,
  diskSpace,
  errorMarker,
  fetchImage,
  loadPendingTasks,
  savePendingTasks,
  getCookieStatus,
  type CookieStatus,
  historyAdd,
  historyClear,
  historyDelete,
  historyList,
  onHistoryUpdated,
  onDataError,
  installDeps,
  installPlugin,
  loadSettings,
  managedDir,
  onDepsProgress,
  onPluginProgress,
  onProgress,
  openExternal,
  openPath,
  listPlugins,
  parseUrl,
  pauseDownload,
  reloadPlugins,
  uninstallPlugin,
  resetSettings as backendResetSettings,
  saveSettings,
  showInFolder,
  updatePlugin,
  pickDirectory,
  pickFile,
  platform as backendPlatform,
  onUpdateProgress,
  requestUpdateDownload,
  requestUpdateInstall,
  type MigrationHint,
  startDownload,
  stripMarker,
  testProxy as backendTestProxy,
} from './backend'
import { APP_VERSION, BUILD_DATE, CONNECTION_STOPS, nearestConnectionStop, type Mode, type Tab } from './constants'
import { getLocale, resolveLocale, setLocale, t, type Locale } from './i18n.svelte'
import {
  DEFAULT_SETTINGS,
  fromBackend,
  loadLocalPrefs,
  saveLocalPrefs,
  toBackendPatch,
  type AppSettings,
} from './settings'
import { fetchAnnouncement, loadLocalAnnouncement, type AnnouncementDoc } from './announcement'
import { fetchSponsors, type Sponsor } from './sponsors'
import { applyDepInstallEvent, totalDepInstallProgress, type DepInstallEvent } from './dep-install-progress'
import type {
  DepItem,
  Dialog,
  HistoryItem,
  PluginEntry,
  PluginList,
  SettingsSection,
  TaskItem,
  ToastItem,
  UpdateStatus,
  VideoInfo,
} from './types'
import { detectPlatform, extractUrl, hostOf, platformName } from './url'
import { countPlugins, filterPlugins, type PluginFilter } from './plugin-filter'

/** 在数组里加入/移除一个值（纯函数，便于单测）。 */
function toggle(list: string[], value: string): string[] {
  return list.includes(value) ? list.filter((x) => x !== value) : [...list, value]
}
import { findExistingDownload } from './dedupe'
import { variantKeyFor, videoIdentity } from './identity'
import { applyQualityDisambiguation, audioQualityTag, qualityTag } from './filename'
import { snapshotForRun } from './snapshot'
import { dayGroup, formatBytes as formatBytesUtil } from './format'

export type ParseState = 'idle' | 'parsing' | 'done' | 'error'

/**
 * 后端依赖结果 → 界面模型。
 *
 * 后端的 `kind` 是 `"yt-dlp"` 这种 id，界面还要显示名与「是否可选」——
 * 那两项后端也给了（`optional`），但 `id`/`name` 得在这里补。
 * 补而不是让后端加：显示名要翻译，不该由后端给死中文。
 */
function toDepItems(
  list: Array<{
    kind: string
    found: boolean
    optional?: boolean
    stale?: boolean
    path?: string
    version?: string
    source?: string
    reason?: string
    form?: string
  }>,
  /** 上一次的界面态（busy / progress）：探测不该把「正在下载」冲掉 */
  previous: DepItem[] = [],
): DepItem[] {
  const labels: Record<string, string> = {
    'yt-dlp': 'yt-dlp',
    ffmpeg: 'FFmpeg',
    ffprobe: 'FFprobe',
    // key 是**后端 kind**（aria2），显示名才是二进制名（aria2c）。
    // 早先整个前端用 'aria2c' 当 id，于是 `deps.find(id==='aria2c')` 永远
    // 找不到——加速页就一直显示「未找到 aria2c」，而后端其实探测到了。
    aria2: 'aria2c',
    // Deno 是 YouTube 解析需要的 JS 运行时（issue #107）。名字保持 Deno 大写，
    // 与设置页其他行（FFmpeg / aria2c）一致。
    deno: 'Deno',
  }
  const optional = new Set(['ffprobe', 'aria2', 'deno'])
  return list.map((d) => {
    const prev = previous.find((p) => p.id === d.kind)
    return {
      id: d.kind,
      name: labels[d.kind] ?? d.kind,
      found: d.found,
      // 后端给了 optional 就用后端的（单一真相），没有才退回本地表
      optional: d.optional ?? optional.has(d.kind),
      path: d.path,
      version: d.version,
      source: d.source,
      reason: d.reason,
      form: d.form,
      stale: d.stale,
      required: !(d.optional ?? optional.has(d.kind)),
      // 「找到了但版本过旧」与「压根没找到」是两种处置：前者要引导更新，
      // 后者要引导安装。界面上的圆点颜色与按钮文案都靠这个区分。
      status: d.found ? 'ready' : d.stale ? 'outdated' : 'missing',
      busy: prev?.busy ?? false,
      progress: prev?.progress ?? 0,
    }
  })
}

function uid(): string {
  return Date.now().toString(36) + Math.random().toString(36).slice(2, 6)
}

class AppStore {
  // ===== 导航 =====
  tab = $state<Tab>('download')
  dialog = $state<Dialog>('none')
  railOpen = $state(false)
  settingsSection = $state<SettingsSection>('download')

  // ===== 解析 =====
  parseState = $state<ParseState>('idle')
  parseStage = $state(0)
  parseElapsed = $state(0)
  parseError = $state('')
  parseErrorDetail = $state('')
  /**
   * 解析失败的类别（`[[parse-error:kind]]` 里的 kind）。
   *
   * 单独存一份而不是让视图从文案里正则抠：界面要按类别换提示
   * （platform-blocked 不能继续引导用户去配 Cookie，那条路是死的）。
   */
  parseErrorKind = $state('')
  /**
   * 解析失败时缺的那个依赖（`yt-dlp` / `deno`）；空串表示不是缺依赖。
   *
   * 与 `parseErrorKind` 分开：前者决定「能不能一键装好继续」，
   * 后者决定提示往哪个方向引导（配 Cookie / 换链接 / 装依赖）。
   */
  parseMissingKind = $state('')
  url = $state('')
  video = $state<VideoInfo | null>(null)
  mode = $state<Mode>('video')
  selectedFormatId = $state<string | null>(null)
  selectedAudioId = $state<string | null>(null)
  selectedTrackId = $state<string | null>(null)
  subtitles = $state<string[]>([])
  /** 选中的自动字幕语言码（与人工字幕分开，见 TaskItem.autoSubtitles） */
  autoSubtitles = $state<string[]>([])

  // ===== 任务与历史 =====
  tasks = $state<TaskItem[]>([])
  history = $state<HistoryItem[]>([])
  private historyRevision = 0
  historySearch = $state('')
  historyFilter = $state<'all' | 'done' | 'missing'>('all')

  // ===== 设置 =====
  settings = $state<AppSettings>({ ...DEFAULT_SETTINGS, ...loadLocalPrefs() })
  resolvedTheme = $state<'light' | 'dark'>('light')
  autoSaveVisible = $state(false)
  proxyTesting = $state(false)
  proxyOk = $state(false)
  lang = $state<Locale>('zh-CN')

  // ===== 依赖 =====
  deps = $state<DepItem[]>([])
  depsChecking = $state(false)
  private depsCheckTask: Promise<void> | null = null
  private depsRefreshPending = false
  private depsBatchProgress = new Map<string, number>()
  /** 插件列表（索引 + 本机状态） */
  plugins = $state<PluginList>({ entries: [], dir: '' })
  pluginsLoading = $state(false)
  /** 正在安装/更新的插件 id → 阶段文案 */
  pluginBusy = $state<Record<string, string>>({})
  /** 插件搜索词（纯前端过滤，不发请求） */
  pluginSearch = $state('')
  /** 插件筛选：全部 / 已安装 / 可更新 / 未安装 */
  pluginFilter = $state<PluginFilter>('all')
  /** 详情弹窗里正在看的插件 id；列表刷新后详情自动跟着更新 */
  pluginDetailId = $state('')
  /** 是否已拉过一次：重复切页不重复请求 */
  private pluginsLoaded = false
  /** 列表加载中又被要求重扫：等本次结束后补一次，不能直接丢掉 */
  private pluginsReloadPending = false
  depsPromptBusy = $state(false)
  depsPromptProgress = $state(0)
  /**
   * 非空时「下载运行依赖」对话框只针对这一个依赖。
   *
   * 必需依赖缺失（yt-dlp / ffmpeg）走默认的「全部缺失项」；
   * Deno 这类可选依赖不会出现在 `missingRequiredDeps` 里，必须显式指定，
   * 否则对话框会显示「当前缺少：。」（issue #107）。
   */
  depsPromptKind = $state('')

  // ===== 更新 =====
  /**
   * 更新检查/下载的状态快照。
   *
   * 叫 `updateInfo` 而不是 `update`：`AppStore` 上已经有一个 `update(patch)`
   * 方法（写设置）。同名会让组件里 `app.update.status` 解析成**方法对象**，
   * 于是 `status` 永远是 undefined——界面上的更新按钮因此从来不会变状态。
   */
  updateInfo = $state<{
    status: UpdateStatus
    progress: number
    version?: string
    planId?: string
    manualOnly?: boolean
    notes?: string
    summary?: string
    /** Release 发布时间（ISO），仅用于展示 */
    date?: string
    /** 当前二进制属于哪个架构（electron 过渡版 / wails 新架构） */
    architecture?: 'electron' | 'wails'
    /** 新架构迁移判定：这一版有没有发布适合本机的 Wails 包 */
    migration?: MigrationHint
  }>({ status: 'idle', progress: 0 })

  // ===== 公告 =====
  announcementRead = $state(false)

  /**
   * 公告（作者的话）的正文。
   *
   * 优先从**远端**拉（GitHub raw → jsDelivr → gh-proxy 三级降级），
   * 全失败才用构建时打进包里的那一份。
   *
   * 早先只读本地：`fetchAnnouncement()` 写好了却从来没被调用过——
   * 于是「作者的话」永远停在打包那天的内容，作者改了什么用户看不到。
   */
  announcement = $state<AnnouncementDoc | null>(null)
  /** 公告的加载状态：远端取到 vs 用了本地兜底 */
  announcementSource = $state<'idle' | 'loading' | 'remote' | 'local'>('idle')

  // ===== 赞助商 =====
  /**
   * 赞助商名单，**在线读取**（仓库根部的 `sponsors.json`，镜像链降级）。
   *
   * 为空就不渲染「关于」页的那一块：没赞助时不该摆一个空壳占位。
   * 拉取失败（返回 null）时保留上一次的名单，不让网络抖动把赞助商抹掉。
   */
  sponsors = $state<Sponsor[]>([])
  private sponsorsLoading = false

  // ===== Toast =====
  toasts = $state<ToastItem[]>([])

  // ===== 磁盘 =====
  storageFree = $state(0)
  storageTotal = $state(0)

  // ===== Cookie 状态 =====
  cookieStatus = $state<CookieStatus | null>(null)

  // ===== 应用信息 =====
  version = $state(APP_VERSION)
  buildDate = $state(BUILD_DATE)

  /**
   * 平台标识（`darwin` / `windows` / `linux`）。
   *
   * macOS 上要给窗口红绿灯让出左上角，否则「DownVid」标识被三个圆点压住，
   * 而且那块区域既是红绿灯又拦住了拖拽。浏览器预览时为空串（按非 mac 处理）。
   */
  platform = $state('')

  private started = false
  private toastSeq = 0
  private cleanups: Array<() => void> = []
  private taskHeights = new Map<string, number>()
  private parseCache = new Map<string, { video: VideoInfo; at: number }>()
  private pumping = false
  private pumpPending = false
  private lastTaskPersistAt = 0
  private readonly maxConcurrentTasks = 3
  private readonly parseCacheTtlMs = 3 * 60 * 1000

  // ============================================================
  // 生命周期
  // ============================================================

  async init(): Promise<void> {
    if (this.started) return
    this.started = true

    await this.restoreTasks()

    this.applyTheme(this.settings.theme)
    this.applyRadius(this.settings.radius)
    this.applyLanguage(this.settings.language)

    // 后端设置优先于本地默认值（本地只提供 theme / radius）
    const raw = await loadSettings()
    if (raw) this.settings = fromBackend(raw, loadLocalPrefs())
    else this.settings = { ...this.settings, ...loadLocalPrefs() }

    this.applyTheme(this.settings.theme)
    this.applyRadius(this.settings.radius)
    this.applyLanguage(this.settings.language)

    const [v, bd] = await Promise.all([appVersion(), appBuildDate()])
    this.version = v || APP_VERSION
    this.buildDate = bd || BUILD_DATE
    this.platform = await backendPlatform()

    // 默认下载目录：后端返回空时（浏览器预览）留空
    if (!this.settings.downloadDir) {
      const dir = await defaultDownloadDir()
      if (dir) this.settings = { ...this.settings, downloadDir: dir }
    }

    void this.refreshStorage()
    void this.refreshCookieStatus()

    // 订阅后端事件。**必须保存 unsubscribe 并在 destroy 时调用**，
    // 否则热重载会累积监听（旧版漏过，表现为「用久了越来越卡」）。
    this.cleanups.push(await onHistoryUpdated((rows) => this.applyHistorySnapshot(rows)))
    // 数据层错误必须可见：历史文件损坏 / 设置写盘失败时，界面否则只会「静默不生效」
    this.cleanups.push(
      await onDataError('history:error', (message, backup) => {
        this.toast(
          backup ? t('toast.historyErrorBackup', { message, backup }) : t('toast.historyError', { message }),
          'error',
        )
      }),
    )
    this.cleanups.push(
      await onDataError('settings:error', (message) => {
        this.toast(t('toast.settingsError', { message }), 'error')
      }),
    )
    void this.loadHistory()
    this.cleanups.push(await onProgress((p) => this.onBackendProgress(p as never)))
    this.cleanups.push(
      await onDepsProgress((p) => {
        const batch = this.depsPromptBusy ? this.depsBatchProgress : undefined
        this.deps = applyDepInstallEvent(this.deps, p as DepInstallEvent, batch)
        if (batch) {
          this.depsPromptProgress = totalDepInstallProgress(batch)
        }
      }),
    )

    // 更新下载进度
    this.cleanups.push(
      await onUpdateProgress((p: unknown) => {
        const ev = p as { status?: string; percent?: number; message?: string; version?: string }
        if (ev.status === 'downloading') {
          this.updateInfo = {
            ...this.updateInfo,
            status: 'downloading',
            progress: (ev.percent ?? 0) / 100,
          }
        } else if (ev.status === 'downloaded') {
          this.updateInfo = {
            ...this.updateInfo,
            status: 'downloaded',
            progress: 1,
            version: ev.version ?? this.updateInfo.version,
          }
          this.toast(t('update.downloadedReady'), 'success')
        } else if (ev.status === 'error') {
          this.updateInfo = { ...this.updateInfo, status: 'error', summary: ev.message }
          this.toast(ev.message || t('update.downloadFailed'), 'error')
        }
      }),
    )

    // 依赖探测：不阻塞首屏，失败也不弹错（缺依赖时解析会给出可行动提示）
    void this.checkDeps()

    // 自动检查更新（用户关掉就不查）
    if (this.settings.autoCheckUpdate) {
      void this.checkUpdate(true)
    }
  }

  destroy(): void {
    for (const off of this.cleanups) {
      try {
        off()
      } catch {
        // 单个 unsubscribe 失败不该阻止其它清理
      }
    }
    this.cleanups = []
    this.started = false
  }

  // ============================================================
  // 主题 / 圆角 / 语言（纯前端）
  // ============================================================

  applyRadius(setting: AppSettings['radius']): void {
    const root = document.documentElement
    root.dataset.radius = setting
  }

  applyTheme(setting: AppSettings['theme']): void {
    const prefersDark = window.matchMedia('(prefers-color-scheme: dark)').matches
    const dark = setting === 'dark' || (setting === 'auto' && prefersDark)
    this.resolvedTheme = dark ? 'dark' : 'light'
    document.documentElement.dataset.theme = this.resolvedTheme
    document.documentElement.classList.toggle('dark', dark)
  }

  private applyLanguage(setting: AppSettings['language']): void {
    const next = resolveLocale(setting)
    setLocale(next)
    this.lang = getLocale()
  }

  setLanguage(setting: AppSettings['language']): void {
    this.settings = { ...this.settings, language: setting }
    this.applyLanguage(setting)
    void this.persistSettings({ language: setting })
  }

  toggleLocale(): void {
    this.setLanguage(getLocale() === 'zh-CN' ? 'en-US' : 'zh-CN')
  }

  setTheme(setting: AppSettings['theme']): void {
    this.settings = { ...this.settings, theme: setting }
    this.applyTheme(setting)
    // 只存前端：主题是展示偏好，后端不关心
    saveLocalPrefs({ theme: this.settings.theme, radius: this.settings.radius })
  }

  setRadius(setting: AppSettings['radius']): void {
    this.settings = { ...this.settings, radius: setting }
    this.applyRadius(setting)
    saveLocalPrefs({ theme: this.settings.theme, radius: this.settings.radius })
  }

  setTab(tab: Tab): void {
    this.tab = tab
  }

  // ============================================================
  // 解析
  // ============================================================

  /**
   * 解析当前 URL。
   *
   * 旧版这里是 `setTimeout(3050)` + `makeVideoInfo()` 造假数据。
   * 现在调后端，**失败不抛异常**（`parseUrl` 返回 `{ok:false}`）——
   * 解析失败是预期内的常见情况（离线、限流、需要登录）。
   */
  async parse(): Promise<void> {
    if (this.parseState === 'parsing') return

    const raw = this.url.trim()
    if (!raw) {
      this.toast(t('toast.parseFirst'), 'error')
      return
    }
    const extracted = extractUrl(raw)
    if (!extracted) {
      this.showParseError(t('error.invalidLink'), raw)
      return
    }

    this.url = extracted
    this.video = null
    this.parseError = ''
    this.parseErrorDetail = ''
    this.parseErrorKind = ''
    this.parseMissingKind = ''

    const cacheKey = `${extracted}|${this.settings.bypassProxy ? 'direct' : this.settings.proxy}|${this.settings.cookieMode}`
    const cached = this.parseCache.get(cacheKey)
    if (cached && Date.now() - cached.at < this.parseCacheTtlMs) {
      this.video = cached.video
      this.parseState = 'done'
      this.applyDefaults(cached.video)
      return
    }

    this.parseState = 'parsing'
    this.parseStage = 0
    this.parseElapsed = 0

    // 解析阶段拿不到真实进度（yt-dlp 只在下载阶段输出进度行），
    // 所以只显示已用秒数 + 一个不确定进度条。
    const startedAt = Date.now()
    const timer = window.setInterval(() => {
      this.parseElapsed = Math.round((Date.now() - startedAt) / 1000)
    }, 1000)

    try {
      const outcome = await parseUrl(extracted, this.settings.proxy)

      if (!outcome.ok || !outcome.video) {
        this.parseState = 'error'
        this.showParseError(
          outcome.message || t('error.parseFailed'),
          outcome.missingKind ?? '',
          outcome.parseErrorKind ?? '',
          outcome.missingKind ?? '',
        )
        return
      }

      this.video = outcome.video
      this.parseState = 'done'
      this.applyDefaults(outcome.video)

      // 写入短时解析缓存，重复解析同一链接时秒出；最多保留 10 条
      this.parseCache.set(cacheKey, { video: outcome.video, at: Date.now() })
      if (this.parseCache.size > 10) {
        const oldest = this.parseCache.keys().next().value
        if (oldest) this.parseCache.delete(oldest)
      }

      // B 站封面有防盗链，得由主进程代抓（带 Referer）
      const parsed = this.video
      if (/^https?:\/\//i.test(parsed.thumbnail)) {
        const referer = outcome.video.host ? `https://${outcome.video.host}/` : ''
        const dataUrl = await fetchImage(parsed.thumbnail, referer)
        if (dataUrl && this.video === parsed) {
          const updated = { ...parsed, thumbnail: dataUrl }
          this.video = updated
          this.parseCache.set(cacheKey, { video: updated, at: Date.now() })
        }
      }
    } finally {
      clearInterval(timer)
      if (this.parseState === 'parsing') this.parseState = 'idle'
    }
  }

  cancelParse(): void {
    // 解析没有可中断的后端句柄（yt-dlp 进程由主进程管，它自己有超时）。
    // 用户点取消时只清界面状态——后端那次解析会在超时后自行退出。
    this.parseState = 'idle'
    this.parseStage = 0
    this.parseElapsed = 0
  }

  clearResult(): void {
    this.parseState = 'idle'
    this.video = null
    this.selectedFormatId = null
    this.selectedAudioId = null
    this.selectedTrackId = null
    this.subtitles = []
    this.autoSubtitles = []
  }

  /**
   * 找出「这条视频 + 这个清晰度 + 这个模式」已经下过的那条历史。
   *
   * ## 为什么必须带上清晰度
   *
   * 早先只比 URL（`normalize(h.url) === normalize(url)`），于是
   * **下过 1080P 就再也下不了 4K**：解析完成后 `alreadyDownloaded` 非空，
   * 底部按钮直接变成「打开历史」，用户完全没有别的入口。
   * 而「同一个视频想要另一个清晰度」恰恰是最常见的一次重复使用——
   * 手机上是 720P、投屏前要 4K，或者先要视频后要音频。
   *
   * 现在的判据是三件事都相同：URL、清晰度、模式（视频/音频/字幕）。
   * 任一不同就允许再下一次，历史里会多一条——**这是对的**：
   * 它们本来就是两个文件。
   *
   * 标题兜底只在 URL 为空时启用：只比标题会把「同名不同视频」
   * （如两个都叫《预告片》）误判成重复。
   */
  private findExistingDownload(
    video: VideoInfo,
    url: string,
    pick: { quality: string; mode: Mode; variantKey?: string } | null,
  ): HistoryItem | null {
    // 判据抽在 lib/dedupe.ts：那里是不碰 runes 的纯函数，vitest 能直接测。
    return findExistingDownload(this.history, video, url, pick)
  }

  /** 默认选中第一个格式（让「粘贴 → 解析 → 下载」能一路点完） */
  private applyDefaults(video: VideoInfo): void {
    // 纯音频 / 歌曲：默认落在「仅音频」并选中最高音质。
    //
    // 变异点：早先无条件优先 video，而纯音频站点（SoundCloud 等）的视频列表
    // 现在为空（见 formats.go 的兜底注释），若只按 formats[0] 取值会得到 null，
    // 界面停在一个既没格式也没音频的「空选择」上。
    const isMusicOnly = video.formats.length === 0 && video.audios.length > 0
    this.selectedFormatId = video.formats[0]?.id ?? null
    this.selectedAudioId = isMusicOnly ? (video.audios[0]?.id ?? null) : null
    this.selectedTrackId = video.tracks[0]?.id ?? null
    this.subtitles = []
    this.autoSubtitles = []
    this.mode = video.formats.length > 0 ? 'video' : video.audios.length > 0 ? 'audio' : 'subtitle'
  }

  /** 当前链接是否是歌曲（后端识别，界面据此换标题与默认模式）。 */
  get isMusic(): boolean {
    return Boolean(this.video?.music?.isMusic)
  }

  /**
   * 展示用的标题：歌曲显示「歌手 - 曲名」。
   *
   * 只有识别成歌曲才换：视频的 `<title>` 里已经常带歌手名，再拼一次会重复。
   */
  get displayTitle(): string {
    const v = this.video
    if (!v) return ''
    const m = v.music
    if (!m?.isMusic) return v.title
    const track = m.track || v.title
    return m.artist ? `${m.artist} - ${track}` : track
  }

  private showParseError(message: string, detail: string, kind = '', missingKind = ''): void {
    this.parseState = 'error'
    this.parseError = message
    this.parseErrorDetail = detail
    this.parseErrorKind = kind
    this.parseMissingKind = missingKind
  }

  /**
   * 打开「下载运行依赖」对话框。
   *
   * `kind` 为空时不限定（装全部缺失项）；非空时只装那一个，
   * 这样可选依赖（Deno）也能从这里一键装好。
   */
  openDepsPrompt(kind = ''): void {
    this.depsPromptKind = kind
    this.dialog = 'deps'
    // 依赖列表可能还没探测过（用户直接粘贴链接就解析），补一次背景探测，
    // 否则对话框里的名字会是空的。
    if (this.deps.length === 0) void this.checkDeps()
  }

  /** 关闭对话框并清掉「只装这一项」的限定，免得影响下一次提示 */
  closeDepsPrompt(): void {
    this.depsPromptKind = ''
    this.dialog = 'none'
  }

  setMode(mode: Mode): void {
    this.mode = mode
  }

  selectFormat(id: string): void {
    this.selectedFormatId = id
    this.mode = 'video'
  }

  selectAudio(id: string): void {
    this.selectedAudioId = id
    this.mode = 'audio'
  }

  selectTrack(id: string): void {
    this.selectedTrackId = id
  }

  toggleSubtitle(lang: string): void {
    this.subtitles = toggle(this.subtitles, lang)
    this.afterSubtitleToggle()
  }

  /**
   * 切换【自动】字幕。
   *
   * 与人工字幕分开维护：同一个语言码 `en` 可能同时存在人工与自动两版，
   * 用同一个数组会把两者混成一个勾，后端也就分不清该传
   * `--write-subs` 还是 `--write-auto-subs`（实测只传前者时自动字幕
   * 一条都下不到，界面却显示"已完成"）。
   */
  toggleAutoSubtitle(lang: string): void {
    this.autoSubtitles = toggle(this.autoSubtitles, lang)
    this.afterSubtitleToggle()
  }

  private afterSubtitleToggle(): void {
    const any = this.subtitles.length + this.autoSubtitles.length > 0
    this.mode = any ? 'subtitle' : this.mode === 'subtitle' ? 'video' : this.mode
  }

  // ============================================================
  // 任务
  // ============================================================

  /** 当前选中的格式（视频 / 音频 / 字幕三选一） */
  private currentPick(): {
    formatId: string
    quality: string
    ext: string
    totalBytes: number
    hasAudio: boolean
    /** 分辨率高度；0 / undefined 表示这一格式没有高度（纯音频、直链等） */
    height?: number
    /** 帧率。同分辨率的两档（144P / 144P 60fps）靠它区分文件名 */
    fps?: number
    /** 音频码率（仅音频模式） */
    kbps?: number
  } | null {
    const v = this.video
    if (!v) return null
    if (this.mode === 'video') {
      const f = v.formats.find((x) => x.id === this.selectedFormatId)
      return f
        ? {
            formatId: f.id,
            quality: f.label,
            ext: f.ext,
            totalBytes: f.sizeBytes,
            hasAudio: Boolean(f.hasAudio),
            height: f.height,
            fps: f.fps,
          }
        : null
    }
    if (this.mode === 'audio') {
      const a = v.audios.find((x) => x.id === this.selectedAudioId)
      return a
        ? {
            formatId: a.id,
            quality: a.label,
            ext: a.ext,
            totalBytes: a.sizeBytes,
            hasAudio: true,
            kbps: a.kbps,
          }
        : null
    }
    // 字幕：后端按 formatId 无意义，传视频格式即可（后端看 downloadMode）
    const f = v.formats.find((x) => x.id === this.selectedFormatId)
    return f
      ? { formatId: f.id, quality: t('mode.subtitle'), ext: 'SRT', totalBytes: 0, hasAudio: false }
      : null
  }

  /**
   * 当前「视频 + 清晰度 + 模式」是否已经下过。
   *
   * **必须是派生值，不能是解析时算一次的状态**：用户解析完会换清晰度，
   * 早先算一次的实现会让「换成 4K 之后」仍然显示「已下载过」，
   * 而且底部按钮停在该分支上，根本没有再次下载的入口。
   */
  get alreadyDownloaded(): HistoryItem | null {
    const video = this.video
    if (!video || this.parseState !== 'done') return null
    const pick = this.currentPick()
    return this.findExistingDownload(video, this.url || video.url, {
      quality: pick?.quality ?? '',
      mode: this.mode,
      variantKey: this.currentVariantKey,
    })
  }

  /**
   * 把当前选中的音轨转成下载用的快照。
   *
   * 返回 undefined 表示「不指定音轨」（走后端默认的 `bestaudio`）。
   * 注意 `formatId` 为空时**也要**带上 language：后端会退化成
   * `bestaudio[language^=xx]`，这比丢掉选择要好。
   */
  private currentTrackSnapshot(): { formatId: string; language: string; isM3u8?: boolean } | undefined {
    if (!this.selectedTrackId) return undefined
    const track = this.video?.tracks.find((x) => x.id === this.selectedTrackId)
    if (!track) return undefined
    return { formatId: track.formatId, language: track.lang, isM3u8: track.isM3u8 }
  }

  /** 当前视频的稳定身份（判重第一依据，见 lib/identity.ts） */
  get currentVideoId(): string {
    return this.video ? videoIdentity(this.video) : ''
  }

  /**
   * 当前选择的下载变体键。
   *
   * 同一条视频 + 同一 mode + 同一 format（或同一组字幕语言）= 同一个文件。
   * 用 format id 而不是清晰度文案：144P 与 144P 60fps 的文案可能重复，
   * format id 才能稳定区分（见 lib/identity.ts）。
   */
  get currentVariantKey(): string {
    const video = this.video
    if (!video) return ''
    const pick = this.currentPick()
    const selector = pick?.formatId || (pick?.quality ?? '')
    const langs = this.mode === 'subtitle' ? [...this.subtitles, ...this.autoSubtitles] : []
    return variantKeyFor(video, this.mode, selector, langs)
  }

  /**
   * 这次下载要追加到文件名的清晰度标签（不含方括号）。
   *
   * 只带分辨率会让「144P」与「144P 60fps」算出同一个文件名，yt-dlp 配合
   * `--continue` 直接判定「已存在」并报成功——用户看到下载完成，目录里却只有一份。
   * 规则见 `lib/filename.ts` 的 `qualityTag`。
   */
  get currentQualityTag(): string {
    const video = this.video
    const pick = this.currentPick()
    if (!video || !pick) return ''
    if (this.mode === 'audio') {
      return audioQualityTag({ kbps: pick.kbps, formatId: pick.formatId }, video.audios.map((a) => ({ kbps: a.kbps })))
    }
    return qualityTag(
      { height: pick.height, fps: pick.fps, formatId: pick.formatId },
      video.formats,
    )
  }

  /** 是否可下载（界面的按钮 enable 条件） */
  get canDownload(): boolean {
    if (!this.video) return false
    if (this.mode === 'subtitle') return this.subtitles.length + this.autoSubtitles.length > 0
    return this.currentPick() !== null
  }

  /**
   * 加入下载队列。
   *
   * 旧版这里 `createTask` + `pump()` 造进度。现在：建任务 → 调后端 → 订阅事件。
   */
  async addDownload(): Promise<void> {
    const video = this.video
    const pick = this.currentPick()
    if (!video || !pick) return

    // 这一清晰度确实已下过：提示并停在当前页，**不跳走**。
    //
    // 早先这里会自动跳到历史页，用户想换清晰度还得再点回来；
    // 现在留在原地，用户直接改选清晰度就能继续下一次。
    if (this.alreadyDownloaded) {
      this.toast(t('result.alreadyToast'), 'info')
      return
    }

    // 避免同一变体在队列/下载中时重复触发第二次下载。
    // 首选变体键：同一条视频的分享链接每次不同，按 URL 比会漏拦。
    const variantKey = this.currentVariantKey
    const active = (x: TaskItem) =>
      x.status === 'queued' || x.status === 'downloading' || x.status === 'merging'
    const duplicate = this.tasks.find((x) =>
      variantKey && x.variantKey
        ? x.variantKey === variantKey && active(x)
        : x.url === video.url && x.formatId === pick.formatId && x.mode === this.mode && active(x),
    )
    if (duplicate) {
      this.railOpen = true
      return
    }

    const task: TaskItem = {
      id: uid(),
      videoId: videoIdentity(video),
      variantKey,
      title: video.title,
      thumbnail: video.thumbnail,
      url: video.url,
      mode: this.mode,
      quality: pick.quality,
      ext: pick.ext,
      // 文件名标签固化在任务上：暂停/续传/重启后重新拉起时，
      // 解析面板可能已经换了选择，重新算会得到另一个文件名，续传就断了。
      qualityTag: this.currentQualityTag,
      // 把选择**固化到任务上**：暂停后「继续」要用它，而不是读解析面板。
      // 详见 TaskItem.formatId 的注释（读面板会把续传变成「按当前格式重下」）。
      formatId: pick.formatId,
      hasAudio: pick.hasAudio,
      audioTrack: this.currentTrackSnapshot(),
      // 直链要固化在任务上：它是几十分钟后过期的 CDN 地址，
      // 续传时若回去读解析面板，可能已经指向别的视频了
      directUrl: video.directUrl,
      cacheFile: video.cacheFile,
      subtitles: [...this.subtitles],
      autoSubtitles: [...this.autoSubtitles],
      totalBytes: pick.totalBytes,
      bytesDone: 0,
      progress: 0,
      speedBps: 0,
      etaSec: 0,
      status: 'queued',
      createdAt: Date.now(),
      startedAt: 0,
      speedHistory: [],
      filePath: '',
    }
    this.tasks = [task, ...this.tasks]
    if (pick.height) this.taskHeights.set(task.id, pick.height)
    this.persistTasks(true)
    this.railOpen = true

    await this.pumpQueue()
  }

  /** 仅统计真正占用并发槽位的活跃任务（暂停不占槽） */
  private get runningTaskCount(): number {
    return this.tasks.filter((task) => task.status === 'downloading' || task.status === 'merging').length
  }

  /** 按并发上限拉起排队中的任务（先进先出，防重入） */
  private async pumpQueue(): Promise<void> {
    if (this.pumping) {
      this.pumpPending = true
      return
    }
    this.pumping = true
    try {
      do {
        this.pumpPending = false
        while (this.runningTaskCount < this.maxConcurrentTasks) {
          const next = this.queuedTasks[0]
          if (!next) break
          const height = this.taskHeights.get(next.id)
          this.taskHeights.delete(next.id)
          await this.launch(next, height)
        }
      } while (this.pumpPending)
    } finally {
      this.pumping = false
    }
  }

  /** 真正发起一次下载（也用于重试） */
  private async launch(task: TaskItem, height?: number): Promise<void> {
    // 走 `snapshotForRun`：有任务就用任务的快照，只在首次发起时读界面选择。
    // 这条规则被 7 条用例钉住（见 lib/snapshot.test.ts）。
    const snap = snapshotForRun(task, null)
    if (!snap) return
    // 先占位再调后端：防止连续 pumpQueue 重复拉起同一个 queued 任务
    this.patchTask(task.id, {
      status: 'downloading',
      startedAt: Date.now(),
      statusMessage: t('queue.preparing'),
    })
    const res = await startDownload({
      taskId: task.id,
      url: task.url,
      // 用**任务上**的 formatId，而不是解析面板当前选中的
      formatId: snap.formatId,
      mode: task.mode,
      // 全部从任务上读：任务是一次下载的**完整快照**，
      // 界面上的「当前选中」随时会被用户改掉，不能作为续传依据。
      hasAudio: snap.hasAudio,
      subtitles: snap.subtitles,
      autoSubtitles: snap.autoSubtitles,
      audioTrack: snap.audioTrack,
      directUrl: task.directUrl,
      // 解析缓存：让 yt-dlp 用 --load-info-json 跳过二次提取（YouTube 上省 15~25 秒）
      infoJson: task.cacheFile ?? '',
      title: task.title,
      outputDir: this.settings.downloadDir,
      // 有分辨率才让它进文件名。
      //
      // 纯音频/直链这类没有高度的格式，`%(height)s` 会渲染成 `NA`，
      // 产物名就成了 `标题 [NAp].mp4`。这里提前删掉那个占位符，
      // 比让 yt-dlp 事后回退到 format_id（`[mp4]`）更干净。
      filenameTemplate: applyQualityDisambiguation(
        this.settings.filenameTemplate,
        task.qualityTag ?? qualityTag({ height }),
      ),
    })

    if (!res.ok) {
      this.patchTask(task.id, {
        status: 'error',
        statusMessage: undefined,
        error: res.message || t('error.downloadFailed'),
      })
      // 缺依赖时弹「一键下载」——这是用户能自己解决的事
      if (res.missingKind) {
        // 带上具体 kind：ffmpeg / yt-dlp 是必需依赖，Deno 是可选依赖，
        // 后者不在 missingRequiredDeps 里，不显式指定对话框就是空的。
        this.openDepsPrompt(res.missingKind)
        void this.checkDeps(true)
      }
      void this.pumpQueue()
      return
    }

    this.patchTask(task.id, { statusMessage: undefined })
  }

  private async restoreTasks(): Promise<void> {
    try {
      const raw = await loadPendingTasks()
      if (!raw) return
      const parsed = JSON.parse(raw)
      if (!Array.isArray(parsed)) return
      const restored: TaskItem[] = []
      for (const item of parsed) {
        if (!item || typeof item !== 'object' || typeof item.id !== 'string' || typeof item.url !== 'string') continue
        // 重启后原下载进程已退出，进行中/排队中的任务恢复为「已暂停」，用户点击继续即可用原 task.id 断点续传
        const status =
          item.status === 'downloading' || item.status === 'merging' || item.status === 'queued'
            ? 'paused'
            : item.status
        restored.push({
          ...item,
          status,
          speedBps: 0,
          etaSec: 0,
          statusMessage: undefined,
          speedHistory: [],
        })
      }
      if (restored.length > 0 && this.tasks.length === 0) {
        this.tasks = restored
      }
    } catch {
      // ignore corrupted storage
    }
  }

  /**
   * 把任务列表写进 `pending-tasks.json`（用于重启后恢复）。
   *
   * ## 为什么必须先瘦身
   *
   * 缩略图在界面里是 **data URL**（B 站有防盗链，主进程代抓后返回 base64），
   * 一条 8K 视频的封面就有 **350 KB**。把它原样写进恢复文件后：
   *   - 文件涨到 700 KB 以上；
   *   - 下载中每次进度更新都要 `JSON.stringify` 整份再通过 RPC 落盘，
   *     实测每 1.5 秒一次——主线程被大字符串拖住，界面卡、速度显示不动。
   *
   * 恢复只需要「这条任务是什么、下到哪了」，封面可以没有（列表会显示占位）。
   * 所以持久化时去掉 data URL，只保留普通 http(s) 地址。
   */
  private persistTasks(force = false): void {
    const now = Date.now()
    if (!force && now - this.lastTaskPersistAt < 1500) return
    this.lastTaskPersistAt = now
    const unfinished = this.tasks.filter((t) => t.status !== 'completed' && t.status !== 'error')
    const finished = this.tasks.filter((t) => t.status === 'completed' || t.status === 'error').slice(0, 3)
    const slim = [...unfinished, ...finished].map((task) => ({
      ...task,
      // data URL 不进恢复文件：它是体积的全部来源，且恢复后可以重新解析拿到
      thumbnail: /^https?:\/\//i.test(task.thumbnail) ? task.thumbnail : '',
      speedHistory: task.speedHistory.slice(-8),
    }))
    void savePendingTasks(JSON.stringify(slim))
  }

  private patchTask(id: string, patch: Partial<TaskItem>): void {
    this.tasks = this.tasks.map((x) => (x.id === id ? { ...x, ...patch } : x))
    this.persistTasks(patch.status !== undefined)
  }

  /**
   * 后端进度事件。
   *
   * 数值用后端的 `speedBps` / `totalBytes` / `bytesDone`，**不要自己算**：
   * 早先用「总大小 × 百分比 ÷ 从开始到现在的秒数」估速度，暂停后续传会把
   * 起点重置成现在，于是速度先显示成天文数字再掉到 0；总大小未知的流
   * （HLS/DASH）则永远算出 0，界面一直停在「0.00 B/s」。
   * `totalSize` / `speed` / `eta` 三个字符串只作为兜底，不参与计算。
   */
  private onBackendProgress(p: {
    taskId: string
    status: string
    percent?: number
    totalBytes?: number
    bytesDone?: number
    speedBps?: number
    etaSec?: number
    streamIndex?: number
    streamCount?: number
    streamPercent?: number
    filePath?: string
    error?: string
    message?: string
  }): void {
    const task = this.tasks.find((x) => x.id === p.taskId)
    if (!task) return

    // 已完成/已暂停/已出错的任务忽略所有后续进度事件，防止迟到的 merging/downloading 事件把任务重新拉回传输队列
    if (task.status === 'completed' || task.status === 'paused' || task.status === 'error') return

    switch (p.status) {
      case 'downloading': {
        // 后端给的是**整体**百分比（多流已折算）。不要再 cap 到 0.99：
        // 那正是「视频下完 → 音频开始时卡在 99%」的来源。
        const percent = Math.max(0, Math.min(100, p.percent ?? 0))
        const reportedTotal = p.totalBytes && p.totalBytes > 0 ? p.totalBytes : 0
        const totalBytes = reportedTotal || task.totalBytes
        const reportedDone = p.bytesDone && p.bytesDone > 0 ? p.bytesDone : 0

        // 换流（视频 → 音频）时 yt-dlp 的百分比会从头开始，但整体百分比是连续的；
        // 速度/ETA 必须清零，否则界面停在上一条流的「211 KB/s · 剩余 00:05」。
        const streamChanged = (p.streamIndex ?? 0) !== (task.streamIndex ?? 0)
        const progress = reportedTotal > 0 ? Math.min(1, percent / 100) : task.progress
        const bytesDone = Math.max(
          task.bytesDone,
          reportedDone,
          reportedTotal > 0 ? reportedTotal * progress : 0,
        )

        // 后端用**负值**表示「这一帧不知道」（yt-dlp 输出 NA），0 表示「真的停了」。
        // 两者必须分开：NA 帧沿用上一帧，真停了就显示 0，不能一直挂着旧速度。
        // 换流时一律以新流为准（上一条流的速度对新流毫无意义）。
        const speed = streamChanged
          ? Math.max(0, p.speedBps ?? 0)
          : p.speedBps === undefined || p.speedBps < 0
            ? task.speedBps
            : p.speedBps
        const etaSec = streamChanged
          ? Math.max(0, Math.round(p.etaSec ?? 0))
          : p.etaSec === undefined || p.etaSec < 0
            ? task.etaSec
            : Math.round(p.etaSec)

        this.patchTask(task.id, {
          progress,
          totalBytes,
          reportedTotal,
          bytesDone,
          streamIndex: p.streamIndex ?? task.streamIndex,
          streamCount: p.streamCount ?? task.streamCount,
          speedBps: speed,
          etaSec,
          speedHistory: [...task.speedHistory, speed].slice(-24),
          filePath: p.filePath || task.filePath,
        })
        break
      }
      case 'merging':
        // 合并阶段进度停在 99%（文件还没生成，不能显示 100%），速度归零
        this.patchTask(task.id, { status: 'merging', progress: 0.99, speedBps: 0, etaSec: 0, statusMessage: p.message })
        break
      case 'completed':
        this.patchTask(task.id, { status: 'completed', progress: 1, speedBps: 0, etaSec: 0, filePath: p.filePath || task.filePath })
        this.recordHistory({ ...task, filePath: p.filePath || task.filePath })
        this.toast(t('toast.completed', { title: task.title.slice(0, 28) }), 'success')
        void this.pumpQueue()
        break
      case 'paused':
        this.patchTask(task.id, { status: 'paused', speedBps: 0 })
        void this.pumpQueue()
        break
      case 'error':
        this.patchTask(task.id, { status: 'error', error: stripMarker(p.error || '') || t('error.downloadFailed') })
        void this.pumpQueue()
        break
    }
  }

  /** 写一条历史（后端落盘 + 本地刷新） */
  private recordHistory(task: TaskItem): void {
    const item: HistoryItem = {
      id: task.id,
      // 身份与变体键必须落盘：重启后没有它们，「下过 1080P 就再也下不了」
      // 与「同一条视频反复出现在历史里」两个回归会一起回来。
      videoId: task.videoId,
      variantKey: task.variantKey,
      title: task.title,
      thumbnail: task.thumbnail,
      url: task.url,
      filePath: task.filePath,
      quality: task.quality,
      ext: task.ext,
      mode: task.mode,
      sizeBytes: task.totalBytes,
      createdAt: Date.now(),
      fileExists: true,
    }
    this.historyRevision++
    this.history = [item, ...this.history.filter((h) => h.filePath !== item.filePath)]

    void historyAdd({
      filePath: item.filePath,
      title: item.title,
      thumbnail: item.thumbnail,
      url: item.url,
      format: item.ext,
      quality: item.quality,
      mode: item.mode,
      sizeBytes: item.sizeBytes,
      videoId: item.videoId,
      variantKey: item.variantKey,
      createdAt: new Date(item.createdAt).toISOString(),
    })
  }

  /**
   * 危险操作的确认弹窗状态。
   *
   * 为什么不再用「按钮变红再点一次」：那套在行内太容易被误触（第一次点的就是
   * 删除按钮），而且确认态还挂在列表里，鼠标移开就消失。改成弹窗后，
   * 取消 / 点背景 / 按 Esc 都能退出。
   */
  confirm: { title: string; message: string; confirmLabel: string; action: () => void } | null = $state(null)

  askConfirm(opts: { title: string; message: string; confirmLabel: string; action: () => void }): void {
    this.confirm = opts
    this.dialog = 'confirm'
  }

  closeConfirm(): void {
    this.confirm = null
    if (this.dialog === 'confirm') this.dialog = 'none'
  }

  async togglePause(id: string): Promise<void> {
    const task = this.tasks.find((x) => x.id === id)
    if (!task) return

    if (task.status === 'downloading' || task.status === 'merging') {
      // 先改本地状态再等后端：后端要 SIGTERM → 宽限期 → SIGKILL，界面不该
      // 在这期间毫无反应（「点了暂停像没点」）。真失败时下面的补丁会纠正。
      this.patchTask(id, { status: 'paused', speedBps: 0 })
      const ok = await pauseDownload(task.id)
      if (!ok) {
        this.patchTask(id, { status: task.status, speedBps: task.speedBps })
      } else {
        void this.pumpQueue()
      }
      return
    }

    if (task.status === 'paused') {
      // 继续 = 回到 queued 排队，由 pumpQueue 按并发槽位拉起（暂停不占槽）
      this.patchTask(id, { status: 'queued', statusMessage: undefined })
      await this.pumpQueue()
    }
  }

  async cancelTask(id: string): Promise<void> {
    const task = this.tasks.find((x) => x.id === id)
    if (!task) return
    if (task.status === 'downloading' || task.status === 'merging') {
      await pauseDownload(id)
    }
    this.taskHeights.delete(id)
    this.tasks = this.tasks.filter((x) => x.id !== id)
    this.persistTasks(true)
    void this.pumpQueue()
  }

  async retryTask(id: string): Promise<void> {
    const task = this.tasks.find((x) => x.id === id)
    if (!task) return
    // 重试同样用任务自己的格式：失败的那个任务与「当前选中的格式」
    // 完全可能是两回事（用户已经往下操作了）。
    this.patchTask(id, { status: 'queued', progress: 0, bytesDone: 0, speedBps: 0, etaSec: 0, error: undefined, speedHistory: [] })
    await this.pumpQueue()
  }

  clearCompleted(): void {
    this.tasks = this.tasks.filter((x) => x.status !== 'completed')
    this.persistTasks(true)
  }

  /**
   * 打开下载目录（状态栏的文件夹按钮、设置页目录旁的按钮都走这里）。
   *
   * 设置里没指定目录时退到系统「下载」目录（后端给的默认值），
   * **不要**退到托管目录——那里放的是 yt-dlp/ffmpeg，不是用户的视频。
   */
  async openDownloadDir(): Promise<void> {
    let dir = this.settings.downloadDir
    if (!dir) dir = await defaultDownloadDir()
    if (!dir) {
      this.toast(t('error.openFolderFailed'), 'error')
      return
    }
    const res = await openPath(dir)
    if (!res.ok) this.toast(res.message || t('error.openFolderFailed'), 'error')
  }

  /**
   * 选一个目录（设置页「默认下载目录」旁边的按钮）。
   *
   * 与 `openDownloadDir()` 分开：那是**打开**，这是**选择**。
   * 早先两者混用，用户点「换目录」却弹出了 Finder。
   */
  async chooseDownloadDir(): Promise<void> {
    const dir = await pickDirectory(t('settings.pickDownloadDir'))
    if (!dir) return // 用户取消：什么都不做，不要弹提示
    this.update({ downloadDir: dir })
    void this.refreshStorage()
  }

  /** 选 Cookie 文件（同样与 openCookieDir 分开） */
  async chooseCookieFile(): Promise<void> {
    const file = await pickFile(t('settings.cookieFile'), ['txt'])
    if (!file) return
    this.update({ cookieFile: file })
    void this.refreshCookieStatus()
  }

  /** 刷新 Cookie 状态 */
  async refreshCookieStatus(): Promise<void> {
    this.cookieStatus = await getCookieStatus()
  }

  /** 打开 Cookie 文件所在的目录 */
  async openCookieDir(): Promise<void> {
    const file = this.settings.cookieFile.trim()
    if (!file) {
      this.toast(t('settings.cookieFileMissing'), 'info')
      return
    }
    // 用「在文件管理器中显示」而不是「打开目录」：直接跳到该文件上，
    // 比让用户在目录里自己找更省事
    const res = await showInFolder(file)
    if (!res.ok) this.toast(res.message || t('error.openFolderFailed'), 'error')
  }

  /** 打开依赖托管目录（设置页「运行依赖」里的入口） */
  async openDepsDir(): Promise<void> {
    const dir = await managedDir()
    if (!dir) {
      this.toast(t('settings.depsNotInstalledYet'), 'info')
      return
    }
    const res = await openPath(dir)
    if (!res.ok) this.toast(res.message || t('error.openFolderFailed'), 'error')
  }

  // ============================================================
  // 历史
  // ============================================================

  async loadHistory(): Promise<void> {
    const revision = this.historyRevision
    const rows = await historyList()
    if (rows && revision === this.historyRevision) this.applyHistorySnapshot(rows)
  }

  private applyHistorySnapshot(rows: Array<Record<string, unknown>>): void {
    this.historyRevision++
    const previous = new Map(this.history.map((item) => [item.filePath, item]))
    this.history = rows.map((r) => {
      const filePath = String(r.filePath ?? '')
      const old = previous.get(filePath)
      return {
        id: String(r.id ?? ''),
        videoId: typeof r.videoId === 'string' && r.videoId ? r.videoId : old?.videoId,
        variantKey:
          typeof r.variantKey === 'string' && r.variantKey ? r.variantKey : old?.variantKey,
        title: String(r.title ?? ''),
        thumbnail: String(r.thumbnail ?? ''),
        url: String(r.url ?? ''),
        filePath,
        quality: String(r.quality ?? ''),
        ext: String(r.format ?? 'mp4'),
        // 落盘字段缺省时才回退内存值：重启后 `old` 是空的，
        // 旧实现因此把所有历史的模式判成 video、大小判成 0。
        mode: (typeof r.mode === 'string' && r.mode ? r.mode : old?.mode ?? 'video') as Mode,
        sizeBytes: Number(r.sizeBytes ?? r.size ?? old?.sizeBytes ?? 0),
        createdAt: Date.parse(String(r.createdAt ?? '')) || Date.now(),
        fileExists: Boolean(r.fileExists),
      }
    })
  }

  async removeHistory(id: string): Promise<void> {
    if (!(await historyDelete(id))) return
    this.history = this.history.filter((h) => h.id !== id)
  }

  async clearHistory(): Promise<void> {
    if (!(await historyClear())) return
    this.history = []
  }

  /** 从历史重新解析（点历史条目 → 回到下载页） */
  async reparse(item: HistoryItem): Promise<void> {
    this.setTab('download')
    this.url = item.url
    await this.parse()
  }

  async openHistoryFolder(item: HistoryItem): Promise<void> {
    const res = await showInFolder(item.filePath)
    if (!res.ok) this.toast(res.message || t('error.openFolderFailed'), 'error')
  }

  // ============================================================
  // 磁盘
  // ============================================================

  async refreshStorage(): Promise<void> {
    const res = await diskSpace(this.settings.downloadDir)
    if (!res) return
    this.storageFree = res.free
    this.storageTotal = res.total
  }

  // ============================================================
  // 设置
  // ============================================================

  /** 合并写入：只传改了的字段，其余保持不变 */
  private async persistSettings(patch: Partial<AppSettings>): Promise<void> {
    const backendPatch = toBackendPatch(patch)
    if (Object.keys(backendPatch).length === 0) return
    const res = await saveSettings(backendPatch)
    if (!res.ok) this.toast(res.message || t('error.saveFailed'), 'error')
  }

  /**
   * 改设置。**两种调用形式都支持**，因为它们各自更顺手：
   *
   *   updateSetting('maxConnections', 16)          // 单字段，组件里最常见
   *   updateSetting({ theme: 'dark', radius: 'round' }) // 一次改多个
   *
   * ## 为什么必须显式实现两种，而不是只留 patch 形式
   *
   * 组件里写的是 `updateSetting('maxConnections', value)` 这种**两参数**形式。
   * 只声明 `(patch)` 时，运行时会调用 `{...settings, ...'maxConnections'}`——
   * 把字符串按字符下标展开成 `{0:'m',1:'a',...}`，**设置一个字段都没改**，
   * 而且不报错。表现就是「滑块拖了、界面数值变了、重启又回去」。
   *
   * 这不是假设：`.svelte` 里的类型错误 `tsc` 检查不到（它不解析 .svelte），
   * 于是这个错签名的调用一直存在，直到接入 svelte-check 才暴露。
   */
  updateSetting<K extends keyof AppSettings>(key: K, value: AppSettings[K]): void
  updateSetting(patch: Partial<AppSettings>): void
  updateSetting(keyOrPatch: keyof AppSettings | Partial<AppSettings>, value?: unknown): void {
    if (typeof keyOrPatch === 'string') {
      this.update({ [keyOrPatch]: value } as Partial<AppSettings>)
      return
    }
    this.update(keyOrPatch)
  }

  /** 写入并落盘。字段级的副作用（主题/圆角/语言）在这里统一触发 */
  update(patch: Partial<AppSettings>): void {
    this.settings = { ...this.settings, ...patch }
    if (patch.theme) this.applyTheme(patch.theme)
    if (patch.radius) this.applyRadius(patch.radius)
    if (patch.language) this.applyLanguage(patch.language)
    void this.persistSettings(patch)
  }

  async resetAllSettings(): Promise<void> {
    const res = await backendResetSettings()
    if (!res.ok) {
      this.toast(res.message || t('error.saveFailed'), 'error')
      return
    }
    this.settings = { ...DEFAULT_SETTINGS, ...loadLocalPrefs() }
    this.applyTheme(this.settings.theme)
    this.applyRadius(this.settings.radius)
    this.applyLanguage(this.settings.language)
  }

  /**
   * 测试代理连通性。
   *
   * 真的发一次请求（后端 `TestProxy` → `netx.Probe`），不是正则校验。
   *
   * 早先这里只跑正则，于是「Clash 没开」「端口填错」「填了 socks5」
   * 全都显示「代理可用」。随后所有下载都超时，而用户以为代理没问题——
   * **假阳性比不检查更糟**。
   */
  async testProxy(): Promise<void> {
    this.proxyTesting = true
    try {
      const proxy = this.settings.proxy.trim()
      const res = await backendTestProxy(proxy)
      if (!res) {
        // 浏览器预览：如实说明没有后端，不说「可用」
        this.proxyOk = false
        this.toast(t('toast.proxyNoBackend'), 'info')
        return
      }

      this.proxyOk = res.ok
      if (res.ok) {
        // 延迟对用户有实际意义（判断代理是否慢到影响下载）
        this.toast(
          proxy
            ? t('toast.proxyOkLatency', { ms: res.latencyMs ?? 0 })
            : t('toast.directOkLatency', { ms: res.latencyMs ?? 0 }),
          'success',
        )
      } else {
        this.toast(res.error || t('toast.proxyBad'), 'error')
      }
    } finally {
      this.proxyTesting = false
    }
  }

  // ============================================================
  // 依赖
  // ============================================================

  /** 首屏静默探测：失败不弹错（缺依赖时解析会给出可行动提示） */
  /** 过滤后的插件列表（纯逻辑在 lib/plugin-filter.ts，可单测） */
  get filteredPlugins(): PluginEntry[] {
    return filterPlugins(this.plugins.entries, this.pluginSearch, this.pluginFilter)
  }

  /** 各筛选项下的数量 */
  get pluginCounts() {
    return countPlugins(this.plugins.entries)
  }

  /** 详情弹窗里的插件；按 id 从最新列表取，安装/更新后状态自动刷新 */
  get pluginDetail(): PluginEntry | null {
    if (!this.pluginDetailId) return null
    return this.plugins.entries.find((p) => p.id === this.pluginDetailId) ?? null
  }

  openPluginDetail(p: PluginEntry): void {
    this.pluginDetailId = p.id
    this.dialog = 'plugin'
  }

  closePluginDetail(): void {
    if (this.dialog === 'plugin') this.dialog = 'none'
    this.pluginDetailId = ''
  }

  /** 安装或更新一个插件。`update` 只影响提示文案。 */
  async installOrUpdatePlugin(id: string, update = false): Promise<void> {
    if (this.pluginBusy[id]) return
    this.pluginBusy = { ...this.pluginBusy, [id]: update ? t('plugins.updating') : t('plugins.installing') }
    const off = await onPluginProgress((raw) => {
      const p = raw as { id?: string; stage?: string; message?: string }
      if (p?.id !== id) return
      if (p.stage === 'error') return
      const text =
        p.stage === 'done' ? t('plugins.updated')
        : p.stage === 'installing' ? t('plugins.installing')
        : (p.message || t('plugins.installing'))
      this.pluginBusy = { ...this.pluginBusy, [id]: text }
    })
    let installed = false
    try {
      const res = update ? await updatePlugin(id) : await installPlugin(id)
      if (!res.ok) {
        this.toast(res.error || t('plugins.failed'), 'error')
        return
      }
      this.toast(update ? t('plugins.updated') : t('plugins.installedToast'), 'success')
      installed = true
    } finally {
      off()
      const next = { ...this.pluginBusy }
      delete next[id]
      this.pluginBusy = next
    }
    // 刷新列表要重新拉索引并校验风险声明，可能持续数秒。先把这张卡的「安装中」
    // 清掉——插件已经装好了，继续显示安装中会让人以为还没完成。
    if (installed) await this.loadPlugins(true)
  }

  /**
   * 拉取插件列表。
   *
   * `force` 为 true 时重新扫描插件目录（用户刚装/卸完、或点了「重新扫描」）。
   * 首次进入设置页时惰性加载：绝大多数用户不装插件，不该在启动时就发请求。
   */
  async loadPlugins(force = false): Promise<void> {
    if (this.pluginsLoading) {
      // 装完插件要重扫，而首次加载可能还没结束。直接丢掉这次请求会让列表
      // 停在安装前的状态，表现为「装好了但按钮还是安装」。
      if (force) this.pluginsReloadPending = true
      return
    }
    if (!force && this.pluginsLoaded) return
    this.pluginsLoading = true
    try {
      this.plugins = force ? await reloadPlugins() : await listPlugins()
      this.pluginsLoaded = true
    } finally {
      this.pluginsLoading = false
      if (this.pluginsReloadPending) {
        this.pluginsReloadPending = false
        void this.loadPlugins(true)
      }
    }
  }

  /** 打开插件目录（手动安装用）。目录可能还不存在，失败时如实提示。 */
  async openPluginDir(): Promise<void> {
    if (!this.plugins.dir) {
      this.toast(t('error.openFolderFailed'), 'error')
      return
    }
    const res = await openPath(this.plugins.dir)
    if (!res.ok) this.toast(res.message || t('error.openFolderFailed'), 'error')
  }

  /** 用系统浏览器打开一个外链（插件仓库地址等）。 */
  async openExternalUrl(url: string): Promise<void> {
    if (!/^https?:\/\//i.test(url)) return
    await openExternal(url)
  }

  /**
   * 卸载插件：**先确认**，且不删它的数据目录（那是用户的数据）。
   *
   * 用 askConfirm 的回调式接口（与删除历史记录一致）：确认框是全局的一个，
   * 不返回 Promise——真删的动作放在 action 里。
   */
  uninstallPlugin(id: string): void {
    this.askConfirm({
      title: t('plugins.uninstall'),
      message: t('plugins.uninstallConfirm'),
      confirmLabel: t('plugins.uninstall'),
      action: () => {
        void (async () => {
          const res = await uninstallPlugin(id)
          if (!res.ok) {
            this.toast(res.error || t('error.saveFailed'), 'error')
            return
          }
          this.toast(t('plugins.uninstalledToast'), 'success')
          await this.loadPlugins(true)
        })()
      },
    })
  }

  checkDeps(interactive = false): Promise<void> {
    if (this.depsCheckTask) return this.depsCheckTask
    this.depsChecking = true
    this.depsCheckTask = this.runDepsCheck(interactive)
    return this.depsCheckTask
  }

  private async runDepsCheck(interactive: boolean): Promise<void> {
    try {
      do {
        this.depsRefreshPending = false
        const list = await detectDeps()
        if (list) this.deps = toDepItems(list, this.deps)
      } while (this.depsRefreshPending)
      if (interactive) {
        const missing = this.deps.filter((d) => !d.found && !d.optional)
        this.toast(
          missing.length ? t('toast.depsMissing', { count: missing.length }) : t('toast.depsReady'),
          missing.length ? 'error' : 'success',
        )
      }
    } finally {
      this.depsCheckTask = null
      this.depsChecking = false
    }
  }

  private refreshDepsAfterInstall(): Promise<void> {
    // 若当前探测早于另一个下载完成，探测结束后再补一次，不能丢掉较晚的更新。
    this.depsRefreshPending = true
    return this.checkDeps()
  }

  /**
   * 安装（或更新）一个依赖。
   *
   * `kind` 是**后端 kind**：`yt-dlp` / `ffmpeg` / `ffprobe` / `aria2`。
   * 二进制名（`aria2c`）不属于种类，调用方一律用 `dep.id` 而不是 `dep.name`。
   */
  async installDep(kind: string): Promise<void> {
    if (this.depsPromptBusy || this.deps.find((d) => d.id === kind)?.busy) return
    // 让这一行立刻进入「下载中」：接口是异步的，用户点了按钮要马上有反应
    this.deps = this.deps.map((d) => (d.id === kind ? { ...d, busy: true, progress: 0 } : d))

    try {
      const res = await installDeps({ only: [kind], mirror: this.settings.depMirror })
      if (!res.ok) {
        this.toast(res.message || t('toast.depInstallFailed'), 'error')
        return
      }
      // 装完重新探测：界面必须立刻看到新状态（版本号、来源都可能变）
      await this.refreshDepsAfterInstall()
      this.toast(t('toast.depInstalled'), 'success')
    } finally {
      this.deps = this.deps.map((d) => (d.id === kind ? { ...d, busy: false, progress: 0 } : d))
    }
  }

  async downloadPromptDeps(): Promise<void> {
    if (this.depsPromptBusy || this.deps.some((dep) => dep.busy)) return
    this.depsPromptBusy = true
    this.depsPromptProgress = 0
    try {
      const only = this.depsPromptKind ? [this.depsPromptKind] : undefined
      const res = await installDeps({ only, mirror: this.settings.depMirror })
      // 有依赖失败时，其余已完成的安装也要更新到界面。
      await this.refreshDepsAfterInstall()
      if (!res.ok) {
        this.toast(res.message || t('toast.depInstallFailed'), 'error')
        return
      }
      this.closeDepsPrompt()
    } finally {
      this.deps = this.deps.map((dep) =>
        this.depsBatchProgress.has(dep.id) ? { ...dep, busy: false, progress: 0 } : dep,
      )
      this.depsBatchProgress.clear()
      this.depsPromptBusy = false
    }
  }

  async openDepDir(): Promise<void> {
    const dir = await managedDir()
    const res = await openPath(dir)
    if (!res.ok) this.toast(res.message || t('error.openFolderFailed'), 'error')
  }

  /** 依赖诊断（「诊断」按钮用） */
  async depDiagnostics(): Promise<Record<string, unknown> | null> {
    return depsSummary()
  }

  // ============================================================
  // 更新
  // ============================================================

  async checkUpdate(silent = false): Promise<void> {
    if (this.updateInfo.status === 'checking' || this.updateInfo.status === 'downloading' ||
      this.updateInfo.status === 'downloaded') return
    this.updateInfo = { status: 'checking', progress: 0 }

    const res = await backendCheckUpdate(this.settings.updateSource)
    if (!res) {
      this.updateInfo = { status: 'error', progress: 0, summary: t('update.offline') }
      if (!silent) this.toast(t('update.offline'), 'error')
      return
    }

    // 全链路失败（Go 的 release 为 null）。**必须排在 hasUpdate 判断之前**：
    // 后端刻意不抛错，全挂时 hasUpdate 也是 false；先判 hasUpdate 会把
    // 「离线 / 被墙 / 全部限流」显示成「已是最新版本」，用户永远不知道
    // 检查没做成。summary 里是「哪个源、什么原因」，留给诊断用。
    if (res.failed) {
      const message = t(res.incomplete ? 'update.cannotConfirm' : 'update.offline')
      this.updateInfo = {
        status: 'error',
        progress: 0,
        summary: res.incomplete ? message : res.summary || message,
        architecture: res.architecture,
      }
      if (!silent) this.toast(message, 'error')
      return
    }

    if (!res.hasUpdate) {
      this.updateInfo = {
        status: 'latest',
        progress: 0,
        version: res.currentVersion,
        architecture: res.architecture,
        // 即使「已是最新」也保留迁移判定：用户可能停在旧版本，
        // 而最新版已经提供了新架构的包
        migration: res.migration,
      }
      if (!silent) this.toast(t('toast.upToDate'), 'info')
      return
    }

    this.updateInfo = {
      status: 'available',
      progress: 0,
      version: res.version,
      planId: res.planId,
      manualOnly: res.manualOnly,
      notes: res.notes,
      summary: res.summary,
      // 发布时间来自 Release 的 releaseDate：更新弹窗里要显示「这版是哪天的」，
      // 早先模板读 `date`、快照里却没有这个字段，于是永远渲染成空串。
      date: res.date,
      architecture: res.architecture,
      migration: res.migration,
    }
    this.dialog = 'update'
  }

  openUpdateDialog(): void {
    if (this.updateInfo.status === 'idle') {
      void this.checkUpdate()
      return
    }
    this.dialog = 'update'
  }

  /**
   * 打开安装包下载页（迁移路径）。
   *
   * 只打开 Releases 页、不自动下载安装：迁移是单向门（装上新架构后
   * 没有 electron-updater 可用，回不到 Electron 版），所以这一步必须
   * 由用户自己确认。
   */
  async openMigrationDownload(): Promise<void> {
    const v = this.updateInfo.migration?.version || this.updateInfo.version
    await openExternal(v ? `${REPO_RELEASES}/tag/v${v}` : REPO_RELEASES)
    this.toast(t('update.migrationManual'), 'info')
  }

  /**
   * 安装已下载的更新并重启。
   *
   * 真机上替换动作发生在**本进程退出之后**（各平台实现见
   * `internal/update/install_*.go`），所以这里返回后应用会自己退出重启。
   */
  async installUpdate(): Promise<void> {
    const res = await requestUpdateInstall()
    if (!res.ok) {
      // 装不上时退回「打开下载页」—— 用户至少还能手动装
      await openExternal(REPO_RELEASES)
      this.toast(res.message || t('update.manualDownload'), 'error')
      return
    }
    this.dialog = 'none'
    this.toast(t('update.installing'), 'info')
  }

  /**
   * 下载更新包（异步，进度走 `update:progress`）。
   *
   * 早先这里只是「打开 Releases 页面」—— 那是**没实现**，不是设计。
   * 现在真的下载并校验；校验不过会删掉已下载的文件并报错。
   */
  async downloadUpdate(): Promise<void> {
    const { version, planId, manualOnly, status } = this.updateInfo
    if (status === 'downloading' || status === 'downloaded') return
    if (!version || !planId || manualOnly) {
      await openExternal(version ? `${REPO_RELEASES}/tag/v${version}` : REPO_RELEASES)
      return
    }

    this.updateInfo = { ...this.updateInfo, status: 'downloading', progress: 0 }
    const res = await requestUpdateDownload(version, planId)

    if (!res.ok) {
      this.updateInfo = { ...this.updateInfo, status: 'error', summary: res.message }
      // 自动下载失败时退回手动：用户至少还能自己下
      await openExternal(`${REPO_RELEASES}/tag/v${version}`)
      this.toast(res.message || t('update.manualDownload'), 'error')
    }
  }

  // ============================================================
  // 派生（纯计算，不碰后端）
  // ============================================================

  /** 字节数 → 展示字符串（派生 getter 用）。与 lib/format.ts 的规则一致。 */
  private formatSize(bytes: number): string {
    if (!bytes || bytes <= 0) return '—'
    return this.formatBytes(bytes)
  }

  /** 供组件直接调用的字节格式化 */
  formatBytes(bytes: number): string {
    if (!bytes || bytes <= 0) return '—'
    return formatBytesUtil(bytes)
  }

  get selectedFormat() {
    return this.video?.formats.find((f) => f.id === this.selectedFormatId) ?? null
  }

  get selectedAudio() {
    return this.video?.audios.find((a) => a.id === this.selectedAudioId) ?? null
  }

  get selectedTrack() {
    return this.video?.tracks.find((track) => track.id === this.selectedTrackId) ?? null
  }

  get selectionSummary(): string {
    if (this.mode === 'video' && this.selectedFormat) {
      const f = this.selectedFormat
      return t('format.summaryVideo', { quality: f.label, ext: f.ext, size: this.formatSize(f.sizeBytes) })
    }
    if (this.mode === 'audio' && this.selectedAudio) {
      const a = this.selectedAudio
      return t('format.summaryAudio', { quality: a.label, ext: a.ext, size: this.formatSize(a.sizeBytes) })
    }
    return t('format.summarySubtitle', { count: this.subtitles.length + this.autoSubtitles.length })
  }

  get selectionHint(): string {
    if (this.mode === 'video') return t('format.selectHint')
    if (this.mode === 'audio') return t('format.selectAudioHint')
    return t('format.selectSubtitleHint')
  }

  get selectionBytes(): number {
    if (this.mode === 'video') return this.selectedFormat?.sizeBytes ?? 0
    if (this.mode === 'audio') return this.selectedAudio?.sizeBytes ?? 0
    return this.subtitles.length * 64 * 1024
  }

  get activeTasks(): TaskItem[] {
    return this.tasks.filter(
      (task) => task.status === 'downloading' || task.status === 'merging' || task.status === 'paused',
    )
  }

  get queuedTasks(): TaskItem[] {
    return this.tasks.filter((task) => task.status === 'queued').sort((a, b) => a.createdAt - b.createdAt)
  }

  get finishedTasks(): TaskItem[] {
    return this.tasks.filter((task) => task.status === 'completed' || task.status === 'error').slice(0, 3)
  }

  get totalSpeed(): number {
    return this.tasks
      .filter((task) => task.status === 'downloading')
      .reduce((sum, task) => sum + task.speedBps, 0)
  }

  get hasTasks(): boolean {
    return this.tasks.length > 0
  }

  get filteredHistory(): HistoryItem[] {
    const query = this.historySearch.trim().toLowerCase()
    return this.history.filter((item) => {
      if (this.historyFilter === 'done' && !item.fileExists) return false
      if (this.historyFilter === 'missing' && item.fileExists) return false
      if (!query) return true
      return (
        item.title.toLowerCase().includes(query) || item.filePath.toLowerCase().includes(query)
      )
    })
  }

  get groupedHistory(): { key: 'today' | 'yesterday' | 'earlier'; items: HistoryItem[] }[] {
    const groups: { key: 'today' | 'yesterday' | 'earlier'; items: HistoryItem[] }[] = []
    const now = Date.now()
    for (const item of this.filteredHistory) {
      const key = dayGroup(item.createdAt, now)
      const existing = groups.find((group) => group.key === key)
      if (existing) existing.items.push(item)
      else groups.push({ key, items: [item] })
    }
    return groups
  }

  /** 必需依赖是否都就绪（可选依赖缺失不影响） */
  get depsReady(): boolean {
    return this.deps.filter((dep) => !dep.optional).every((dep) => dep.found && !dep.stale)
  }

  get missingRequiredDeps(): DepItem[] {
    return this.deps.filter((dep) => !dep.optional && !dep.found)
  }

  /** 本次「下载运行依赖」对话框要装哪些依赖 */
  get depsPromptTargets(): DepItem[] {
    if (!this.depsPromptKind) return this.missingRequiredDeps
    const kind = this.depsPromptKind
    const one = this.deps.find((dep) => dep.id === kind)
    // 列表还没探测到这一项时也要能显示名字，否则对话框文案是空的
    return one ? [one] : [{ id: kind, name: kind, found: false, optional: false, required: false, busy: false, progress: 0 } as DepItem]
  }

  get storageUsedPercent(): number {
    return Math.round(((this.storageTotal - this.storageFree) / this.storageTotal) * 100)
  }

  get freeStorageLabel(): string {
    return this.formatBytes(this.storageFree)
  }

  /** 打开「作者的话」 */
  openAnnouncement(): void {
    this.announcementRead = true
    this.dialog = 'announcement'
    void this.refreshAnnouncement()
  }

  /**
   * 从远端刷新赞助商名单（镜像链降级，见 `lib/sponsors.ts`）。
   *
   * 失败不弹错、不清空：名单只是内容，取不到就继续显示上一次那份。
   */
  async loadSponsors(): Promise<void> {
    if (this.sponsorsLoading) return
    this.sponsorsLoading = true
    try {
      const list = await fetchSponsors()
      if (list) this.sponsors = list
    } catch {
      // 保留旧名单
    } finally {
      this.sponsorsLoading = false
    }
  }

  /**
   * 从远端刷新公告（三级镜像降级）。
   *
   * 失败不弹错：公告只是内容，取不到就用本地那份，不该打断用户。
   */
  async refreshAnnouncement(): Promise<void> {
    if (this.announcementSource === 'loading') return
    this.announcementSource = 'loading'
    try {
      // 用**返回值里的 source**，不再靠「内容长度猜」。
      // 猜的写法在「远端内容比本地短」时会错判成本地（作者删改过内容时就会）。
      const result = await fetchAnnouncement(getLocale())
      this.announcement = result.doc
      this.announcementSource = result.source
    } catch {
      this.announcement = loadLocalAnnouncement(getLocale())
      this.announcementSource = 'local'
    }
  }

  // ============================================================
  // Toast
  // ============================================================

  toast(text: string, kind: ToastItem['kind'] = 'info', duration = 3200): void {
    const item: ToastItem = { id: ++this.toastSeq, text, kind, at: Date.now() }
    this.toasts = [...this.toasts, item]
    window.setTimeout(() => this.dismissToast(item.id), duration)
  }

  dismissToast(id: number): void {
    this.toasts = this.toasts.filter((x) => x.id !== id)
  }
}

/** Releases 页（更新按钮的回退目标） */
const REPO_RELEASES = 'https://github.com/Downvid/downvid/releases'

export const app = new AppStore()

/** 供组件用的派生工具：把连接数归到档位 */
export { CONNECTION_STOPS, nearestConnectionStop, detectPlatform, hostOf, platformName, errorMarker }
