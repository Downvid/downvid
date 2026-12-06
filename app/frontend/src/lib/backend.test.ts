import { describe, it, expect, vi } from 'vitest'
import { toVideoInfo, errorMarker, stripMarker, parseErrorKindOf, toUpdateCheckResult, runUpdateCheck, type BackendVideoInfo } from './backend'

/**
 * 后端适配层：把 Go 的 `parse.VideoInfo` 转成前端 store 的形状。
 *
 * 这一层的 bug **不会报错**——字段名对不上时前端只是显示空白
 * （`formats` 为空 → 格式选择器一片空），所以必须有测试钉住。
 */

function sampleInfo(): BackendVideoInfo {
  return {
    id: 'jNQXAC9IVRw',
    title: 'Me at the zoo',
    description: '',
    thumbnail: 'https://i.ytimg.com/vi/jNQXAC9IVRw/hqdefault.jpg',
    duration: 19,
    uploader: 'jawed',
    webpageUrl: 'https://www.youtube.com/watch?v=jNQXAC9IVRw',
    isYoutube: true,
    parseNotice: '',
    cacheFile: '/data/parse-cache/downvid-jNQXAC9IVRw.json',
    formats: [
      { formatId: '18', quality: '240P', ext: 'mp4', filesize: 785000, width: 320, height: 240, fps: 15, hasAudio: true },
      { formatId: '160', quality: '144P', ext: 'mp4', filesize: 220000, width: 192, height: 144, fps: 15, hasAudio: false },
    ],
    audioFormats: [
      { formatId: '140', quality: '128kbps', ext: 'm4a', filesize: 300000, abr: 128, acodec: 'mp4a.40.2' },
    ],
    audioTracks: [{ id: 'en', name: 'English', language: 'en', formatId: '140' }],
    subtitles: [{ language: 'en', name: 'English', url: 'https://x/en.vtt' }],
  }
}

describe('toVideoInfo', () => {
  it('格式列表按后端顺序保留，首个标为推荐', () => {
    const v = toVideoInfo(sampleInfo(), 'https://www.youtube.com/watch?v=jNQXAC9IVRw')
    expect(v.formats).toHaveLength(2)
    expect(v.formats[0].id).toBe('18')
    // 后端已按「兼容性优先」排序，前端不再排——两处各排一次必然漂移
    expect(v.formats[0].recommended).toBe(true)
    expect(v.formats[1].recommended).toBe(false)
  })

  it('平台信息从 URL 推断（后端不该给展示文案）', () => {
    const v = toVideoInfo(sampleInfo(), 'https://www.youtube.com/watch?v=x')
    expect(v.platformId).toBe('youtube')
    expect(v.host).toBe('youtube.com')

    const b = toVideoInfo({ ...sampleInfo(), webpageUrl: 'https://www.bilibili.com/video/BV1' }, '')
    expect(b.platformId).toBe('bilibili')
  })

  it('未知站点归到 other，显示名是「其他」但 host 仍给真实域名', () => {
    const v = toVideoInfo({ ...sampleInfo(), webpageUrl: 'https://example.com/v' }, '')
    expect(v.platformId).toBe('other')
    // 显示名走 i18n（「其他」），不是裸 hostname：
    // 英文界面要能显示 "Other"，而不是永远露出 example.com
    expect(v.platformName).toBe('其他')
    expect(v.host).toBe('example.com')
  })

  it('缺字段时给安全默认值，不产出 undefined', () => {
    const minimal: BackendVideoInfo = {
      id: '', title: '', description: '', thumbnail: '', duration: 0,
      uploader: '', webpageUrl: '', isYoutube: false, parseNotice: '',
      formats: [],
    }
    const v = toVideoInfo(minimal, 'https://x/v')
    expect(v.title).toBe('未知标题')
    expect(v.formats).toEqual([])
    expect(v.audios).toEqual([])
    expect(v.tracks).toEqual([])
    expect(v.subtitles).toEqual([])
    // url 回退到入参，不能是空串（历史记录要靠它去重）
    expect(v.url).toBe('https://x/v')
  })

  it('音频格式的 kbps 从 abr 取整', () => {
    const info = sampleInfo()
    info.audioFormats = [{ formatId: '140', quality: 'x', ext: 'm4a', filesize: 1, abr: 127.8, acodec: '' }]
    const v = toVideoInfo(info, 'https://www.youtube.com/watch?v=x')
    expect(v.audios[0].kbps).toBe(128)
  })

  it('YouTube 标记 needsCookies（决定要不要显示 Cookie 提示）', () => {
    const yt = toVideoInfo(sampleInfo(), 'https://www.youtube.com/watch?v=x')
    expect(yt.needsCookies).toBe(true)

    const bb = toVideoInfo({ ...sampleInfo(), isYoutube: false }, 'https://www.bilibili.com/video/BV1')
    expect(bb.needsCookies).toBe(false)
  })

  it('字幕转成前端的 SubtitleOption（id/lang/name/ext）', () => {
    const v = toVideoInfo(sampleInfo(), 'https://www.youtube.com/watch?v=x')
    expect(v.subtitles[0]).toMatchObject({ id: 'en', lang: 'en', name: 'English', ext: 'srt' })
  })
})

describe('errorMarker', () => {
  it('识别依赖缺失标记', () => {
    const m = errorMarker('[[deps-missing:yt-dlp]]未找到可用的 yt-dlp')
    expect(m.kind).toBe('deps')
    expect(m.code).toBe('yt-dlp')
  })

  it('识别解析错误标记', () => {
    const m = errorMarker('[[parse-error:network]]网络请求失败')
    expect(m.kind).toBe('parse')
    expect(m.code).toBe('network')
  })

  it('把「版本过旧」与「没装」分开（两者下一步不同）', () => {
    const m = errorMarker('[[deps-stale:yt-dlp]]版本过旧（当前 2026.10.21）')
    expect(m.kind).toBe('deps-stale')
    expect(m.code).toBe('yt-dlp')
  })

  it('没有标记时返回空（普通错误）', () => {
    expect(errorMarker('something broke').kind).toBe('')
  })

  it('依赖标记优先于解析标记（两者同时出现时用更具体的）', () => {
    const m = errorMarker('[[deps-missing:ffmpeg]][[parse-error:unknown]]x')
    expect(m.kind).toBe('deps')
  })

  it('识别 platform-blocked（抖音/快手要求签名或验证）', () => {
    const m = errorMarker('[[parse-error:platform-blocked]]抖音：该平台要求请求签名或人机验证')
    expect(m.kind).toBe('parse')
    expect(m.code).toBe('platform-blocked')
  })
})

describe('stripMarker', () => {
  it('去掉标记只留说明', () => {
    expect(stripMarker('[[parse-error:network]]网络请求失败')).toBe('网络请求失败')
    expect(stripMarker('[[deps-missing:yt-dlp]]未找到 yt-dlp')).toBe('未找到 yt-dlp')
    expect(stripMarker('[[deps-stale:yt-dlp]]版本过旧，请更新')).toBe('版本过旧，请更新')
  })

  it('没有标记时原样返回', () => {
    expect(stripMarker('普通错误')).toBe('普通错误')
  })
})

describe('toUpdateCheckResult', () => {
  // Go 的 LookupLatestRelease 全挂时**不抛错**，只返回 release:null +
  // hasUpdate:false。如果前端只看 hasUpdate，离线就会显示成「已是最新」。
  it('release 为 null 时标记为失败', () => {
    const r = toUpdateCheckResult({
      release: null,
      hasUpdate: false,
      summary: 'GitHub API 无法连接；jsDelivr 无法连接',
    })
    expect(r.failed).toBe(true)
    expect(r.hasUpdate).toBe(false)
    // 失败原因要保留，诊断时能看出是哪个源
    expect(r.summary).toContain('GitHub API 无法连接')
  })

  it('字段缺失（undefined）也按失败处理，而不是当成最新', () => {
    expect(toUpdateCheckResult({ hasUpdate: false }).failed).toBe(true)
  })

  it('拿到版本信息时不算失败（即使没有更新可装）', () => {
    const r = toUpdateCheckResult({
      release: { version: '1.7.1', releaseNotes: 'notes', releaseDate: '2026-10-26' },
      hasUpdate: false,
    })
    expect(r.failed).toBe(false)
    expect(r.version).toBe('1.7.1')
    expect(r.notes).toBe('notes')
    expect(r.date).toBe('2026-10-26')
  })
})

describe('parseUrl 的标记组合', () => {
  it('依赖标记与解析标记同时出现时，两者都要保留', async () => {
    // 缺 Deno 既是「依赖缺失」（该给下载按钮）又是「runtime-unavailable」
    // （关系到提示方向）。早先解析类别只在 marker.kind==='parse' 时才取，
    // 组合标记下会被丢掉，界面于是既没按钮、提示方向也错了。
    const raw = '[[deps-missing:deno]][[parse-error:runtime-unavailable]]YouTube 解析需要 JS 运行时'
    expect(errorMarker(raw)).toEqual({ kind: 'deps', code: 'deno' })
    expect(parseErrorKindOf(raw)).toBe('runtime-unavailable')
    expect(stripMarker(raw)).toBe('YouTube 解析需要 JS 运行时')
  })

  it('没有解析标记时返回 undefined（不是空串，避免误判成已知类别）', () => {
    expect(parseErrorKindOf('[[deps-missing:yt-dlp]]未找到 yt-dlp')).toBeUndefined()
    expect(parseErrorKindOf('普通错误')).toBeUndefined()
  })
})

describe('runUpdateCheck', () => {
  it('桥超时后允许重试，迟到的成功不会替换新结果', async () => {
    vi.useFakeTimers()
    try {
      let finishOld!: (raw: Record<string, unknown>) => void
      const first = runUpdateCheck(() => new Promise((resolve) => { finishOld = resolve }), 50)
      await vi.advanceTimersByTimeAsync(50)
      await expect(first).resolves.toBeNull()

      const retry = await runUpdateCheck(async () => ({
        release: { version: '1.14.1' },
        hasUpdate: true,
        planId: '2',
      }))
      finishOld({ release: { version: '1.12.0' }, hasUpdate: false })
      await expect(first).resolves.toBeNull()
      expect(retry).toMatchObject({ failed: false, hasUpdate: true, version: '1.14.1', planId: '2' })
      expect(vi.getTimerCount()).toBe(0)
    } finally {
      vi.useRealTimers()
    }
  })

  it('桥拒绝、更新源未查全都不是已是最新', async () => {
    await expect(runUpdateCheck(async () => { throw new Error('bridge disconnected') })).resolves.toBeNull()
    await expect(runUpdateCheck(async () => ({
      release: null,
      hasUpdate: false,
      attempts: [{ source: 'auto', ok: false, failure: 'source_incomplete' }],
    }))).resolves.toMatchObject({ failed: true, incomplete: true })
  })

  it('手动安装的版本没有下载计划', async () => {
    await expect(runUpdateCheck(async () => ({
      release: { version: '1.14.1' },
      hasUpdate: true,
      manualOnly: true,
    }))).resolves.toMatchObject({ failed: false, hasUpdate: true, manualOnly: true, planId: undefined })
  })
})
