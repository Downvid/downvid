/**
 * 同分辨率多格式的**文件名消歧**验证。
 *
 * 真实故障：解析结果里同时有 `144P` 与 `144P 60fps`，两个不同的 format。
 * 旧实现只把分辨率写进文件名，两次下载算出同一个文件名；yt-dlp 带
 * `--continue`，看到文件已存在就报成功退出——界面显示「下载完成」，
 * 下载目录里却只有第一份。
 *
 * 这里点两遍下载，读后端**实际收到的** `filenameTemplate`，断言两者不同，
 * 且分别带上了帧率。
 */
import assert from 'node:assert/strict'
import puppeteer from 'puppeteer-core'

const BASE = process.argv[2] || process.env.QUALITY_QA_URL || 'http://localhost:5173'
const CHROME =
  process.env.CHROME_PATH || '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome'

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

  const fmt = (id, quality, fps, height) => ({
    formatId: id,
    quality,
    ext: 'mp4',
    filesize: 1_000_000,
    width: 256,
    height,
    fps,
    hasAudio: true,
  })

  await page.evaluateOnNewDocument((format30, format60) => {
    window.qa = { starts: [] }
    window.runtime = {
      EventsOnMultiple: () => () => {},
      EventsOff() {},
      EventsOffAll() {},
      EventsEmit() {},
      ClipboardGetText: async () => '',
      BrowserOpenURL() {},
      WindowMaximise() {},
      WindowMinimise() {},
      Quit() {},
      LogPrint() {},
      LogTrace() {},
      LogDebug() {},
      LogInfo() {},
      LogWarning() {},
      LogError() {},
      LogFatal() {},
    }
    window.go = {
      main: {
        App: {
          GetVersion: async () => '1.13.1',
          GetBuildDate: async () => '2026.12.05',
          GetPlatform: async () => 'darwin',
          GetSettings: async () => ({
            autoCheckUpdate: false,
            language: 'zh-CN',
            downloadDir: '/tmp/downloads',
            filenameTemplate: '%(title)s.%(ext)s',
          }),
          GetDefaultDownloadDir: async () => '/tmp/downloads',
          GetDiskSpace: async () => ({ free: 1e10, total: 1e11 }),
          HistoryGet: async () => [],
          HistoryAdd: async () => true,
          ChangelogList: async () => [],
          ChangelogCurrent: async () => null,
          ChangelogHistory: async () => [],
          CheckUpdate: async () => ({ hasUpdate: false, version: '1.13.1' }),
          IsInstallingDeps: async () => false,
          CookieStatus: async () => ({ cookieReady: true }),
          LoadPendingTasks: async () => '',
          SavePendingTasks: async () => true,
          Parse: async () => ({
            id: 'BV144',
            title: '144P 测试',
            description: '',
            thumbnail: '',
            duration: 30,
            uploader: 'u',
            webpageUrl: 'https://x.test/v',
            formats: [format30, format60],
            audioFormats: [],
            audioTracks: [],
            subtitles: [],
            automaticCaptions: [],
            isYoutube: false,
            parseNotice: '',
          }),
          StartDownload: async (req) => {
            window.qa.starts.push(req)
            return { ok: true }
          },
        },
      },
    }
  }, fmt('f30', '144P', 30, 144), fmt('f60', '144P 60fps', 60, 144))

  await page.setViewport({ width: 1280, height: 900 })
  await page.goto(BASE, { waitUntil: 'domcontentloaded' })
  await page.waitForSelector('.capture-input')
  await page.type('.capture-input', 'https://x.test/v')
  await page.keyboard.press('Enter')
  await page.waitForSelector('.result-foot')

  const pick = async (label) => {
    await page.evaluate((label) => {
      const card = [...document.querySelectorAll('.format-card')].find((el) =>
        el.textContent?.includes(label),
      )
      card?.dispatchEvent(new MouseEvent('click', { bubbles: true }))
    }, label)
    await new Promise((r) => setTimeout(r, 100))
  }
  const download = async () => {
    await page.click('.result-foot .download-btn')
    await new Promise((r) => setTimeout(r, 300))
  }

  await pick('144P 60fps')
  await download()
  await pick('144P')
  await download()

  const starts = await page.evaluate(() => window.qa.starts)
  assert.equal(starts.length, 2, `两个不同 format 都应发起下载，实际 ${starts.length}`)
  const [a, b] = starts

  assert.equal(a.formatId, 'f60', '第一次应下载 60fps 那档')
  assert.equal(b.formatId, 'f30', '第二次应下载 30fps 那档')
  assert.notEqual(
    a.filenameTemplate,
    b.filenameTemplate,
    `同分辨率的两个 format 必须算出不同文件名，实际都是 ${a.filenameTemplate}`,
  )
  assert.match(a.filenameTemplate ?? '', /144p60/, `60fps 的文件名应带 144p60，实际 ${a.filenameTemplate}`)
  assert.match(b.filenameTemplate ?? '', /144p30/, `30fps 的文件名应带 144p30，实际 ${b.filenameTemplate}`)

  assert.deepEqual(errors, [], `页面不应报错：${errors.join(' | ')}`)
  console.log('同分辨率文件名校验通过：144P / 144P 60fps 生成不同文件名，不会互相覆盖。')
} finally {
  await browser.close()
}
