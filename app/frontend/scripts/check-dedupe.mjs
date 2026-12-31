/**
 * 「同视频同格式不可重复下载」的**真实点击**验证。
 *
 * ## 为什么必须点，而不是只测纯函数
 *
 * `lib/identity.ts` 与 `lib/dedupe.ts` 已经有单测，但它们只证明「判据本身对」。
 * 真正会坏的是接线：解析结果里的 `id` 没带过来、历史没落 `variantKey`、
 * 换清晰度后派生值没重算——这些都不会让类型检查或单测变红，只有把
 * 「输入链接 → 点解析 → 点 720P → 点下载」真的走一遍才看得见。
 *
 * 这里用真实的浏览器事件驱动（fill + click），后端全部是 mock：
 * 不发网络请求、不碰真实下载目录。
 *
 * 运行前提：开发服务器已在 5173（`pnpm --dir app/frontend dev`）。
 */
import assert from 'node:assert/strict'
import puppeteer from 'puppeteer-core'

const BASE = process.argv[2] || process.env.DEDUPE_QA_URL || 'http://localhost:5173'
const CHROME =
  process.env.CHROME_PATH || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'

const URL_A = 'https://www.bilibili.com/video/BV1xx'
const SHARE_URL = 'https://b23.tv/short-share' // 同一条视频的另一种分享形态
const VIDEO_ID = 'bilibili:BV1xx'
const KEY_1080 = `${VIDEO_ID}|video|f1080`

const browser = await puppeteer.launch({
  executablePath: CHROME,
  headless: 'new',
  args: ['--mute-audio', '--disable-background-networking'],
})

try {
  const page = await browser.newPage()
  const errors = []
  page.on('pageerror', (e) => errors.push(String(e)))
  page.on('console', (m) => {
    // 外部字体/赞助名单被拦截是预期行为（离线 CI），不算页面错误
    if (m.type() === 'error' && !m.text().includes('Failed to load resource')) {
      errors.push(m.text())
    }
  })

  await page.setRequestInterception(true)
  page.on('request', (request) => {
    const url = new URL(request.url())
    if (url.origin === new URL(BASE).origin || url.protocol === 'data:') return void request.continue()
    void request.abort()
  })

  const now = Date.now()
  const existing = {
    id: 'h-1080',
    videoId: VIDEO_ID,
    variantKey: KEY_1080,
    title: '猫咪视频',
    thumbnail: '',
    url: URL_A,
    filePath: '/tmp/downloads/猫咪视频 [1080p].mp4',
    format: 'mp4',
    quality: '1080P',
    mode: 'video',
    sizeBytes: 12_345_678,
    createdAt: new Date(now - 3600_000).toISOString(),
    fileExists: true,
  }

  await page.evaluateOnNewDocument(
    (rows) => {
      window.qa = { starts: [], toasts: [] }
      const callbacks = new Map()
      let nextCallback = 1
      let nextEvent = 1
      // 注入 Tauri IPC 桥：backend.ts 走 createTauriBindings → invoke(cmd, args)
      window.__TAURI_INTERNALS__ = {
        transformCallback: (fn) => {
          const id = nextCallback++
          callbacks.set(id, fn)
          return id
        },
        invoke: async (cmd, args = {}) => {
          switch (cmd) {
            case 'get_version': return '1.13.1'
            case 'get_build_date': return '2026.12.05'
            case 'get_platform': return 'darwin'
            case 'get_settings': return {
              autoCheckUpdate: false,
              language: 'zh-CN',
              downloadDir: '/tmp/downloads',
            }
            case 'get_default_download_dir': return '/tmp/downloads'
            case 'get_disk_space': return { free: 1e10, total: 1e11 }
            case 'history_get': return rows
            case 'detect_dependencies': return []
            case 'check_update': return { hasUpdate: false, currentVersion: '1.13.1' }
            case 'is_installing_deps': return false
            case 'get_cookie_status': return { cookieReady: false }
            // 同一条视频的两种 URL：短链解析后仍应指向同一个 ID
            case 'parse': return {
              id: 'BV1xx',
              title: '猫咪视频',
              description: '',
              thumbnail: '',
              duration: 60,
              uploader: 'up',
              webpageUrl: 'https://www.bilibili.com/video/BV1xx',
              formats: [
                {
                  formatId: 'f1080',
                  quality: '1080P',
                  ext: 'mp4',
                  filesize: 12_345_678,
                  width: 1920,
                  height: 1080,
                  fps: 30,
                  hasAudio: true,
                },
                {
                  formatId: 'f720',
                  quality: '720P',
                  ext: 'mp4',
                  filesize: 5_000_000,
                  width: 1280,
                  height: 720,
                  fps: 30,
                  hasAudio: true,
                },
              ],
              audioFormats: [],
              audioTracks: [],
              subtitles: [],
              automaticCaptions: [],
              isYoutube: false,
              parseNotice: '',
            }
            case 'start_download':
              window.qa.starts.push(args.request)
              return { ok: true }
            case 'plugin:event|listen': return nextEvent++
            case 'plugin:event|unlisten': return undefined
            default: return undefined
          }
        },
      }
    },
    [existing],
  )

  await page.setViewport({ width: 1280, height: 900 })
  await page.goto(BASE, { waitUntil: 'domcontentloaded' })
  await page.waitForSelector('.capture-input')

  // 用**分享短链**解析：判重必须靠 videoId，不能靠 URL 字符串
  await page.click('.capture-input')
  await page.type('.capture-input', SHARE_URL)
  await page.keyboard.press('Enter')
  await page.waitForSelector('.result-foot', { timeout: 10_000 })

  const readFoot = () =>
    page.evaluate(() => ({
      text: document.querySelector('.result-foot')?.textContent ?? '',
      disabled: document.querySelector('.result-foot .download-btn')?.disabled ?? null,
      selected: document.querySelector('.format-card[aria-checked="true"] .format-quality')?.textContent,
    }))

  // 1) 默认选中 1080P：历史里有同变体记录（URL 不同也应命中）
  const first = await readFoot()
  assert.equal(first.selected, '1080P', '默认应选中第一个格式')
  assert.match(first.text, /已下载/, '同变体已存在时必须提示「已下载」')

  // 2) 点 720P：换个清晰度必须放行
  await page.evaluate(() => {
    const card = [...document.querySelectorAll('.format-card')].find((el) =>
      el.textContent?.includes('720P'),
    )
    card?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })
  const second = await readFoot()
  assert.equal(second.selected, '720P', '点击后应切到 720P')
  assert.equal(second.disabled, false, '换清晰度后下载按钮必须可用')
  assert.doesNotMatch(second.text, /已下载/, '换清晰度后不应再提示已下载')

  // 3) 真点一次下载：后端确实收到请求
  await page.click('.result-foot .download-btn')
  await page.waitForFunction(() => window.qa.starts.length === 1, { timeout: 5000 })
  const sent = await page.evaluate(() => window.qa.starts[0])
  assert.equal(sent.formatId, 'f720', '应下载 720P 对应的 formatId')
  assert.equal(sent.downloadMode, 'video')

  // 4) 切回 1080P 再点：不应产生第二次下载请求
  await page.evaluate(() => {
    const card = [...document.querySelectorAll('.format-card')].find((el) =>
      el.textContent?.includes('1080P'),
    )
    card?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
  })
  await page.click('.result-foot .download-btn')
  await new Promise((r) => setTimeout(r, 400))
  const starts = await page.evaluate(() => window.qa.starts.length)
  assert.equal(starts, 1, '已下载的变体不得再次发起下载')

  assert.deepEqual(errors, [], `页面不应报错：${errors.join(' | ')}`)
  console.log('判重点击校验通过：同视频不同分享链接可识别、换清晰度放行、同变体不重复下载。')
} finally {
  await browser.close()
}
