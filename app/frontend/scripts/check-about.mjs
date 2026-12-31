/** 用本地开发页 + 模拟 Tauri IPC 校验「关于」页，不发真实更新请求。 */
import assert from 'node:assert/strict'
import puppeteer from 'puppeteer-core'

const origin = new URL(process.env.ABOUT_QA_URL ?? 'http://localhost:5173').origin
const browser = await puppeteer.launch({
  executablePath: process.env.CHROME_PATH ?? '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
  headless: true,
  args: ['--mute-audio', '--disable-background-networking'],
})
try {
  const page = await browser.newPage()
  const errors = []
  const sponsorRequests = []
  page.on('pageerror', (error) => errors.push(error.message))
  await page.setRequestInterception(true)
  page.on('request', (request) => {
    const url = new URL(request.url())
    if (url.origin === origin || url.protocol === 'data:') return void request.continue()
    if (url.pathname.endsWith('/sponsors.json')) {
      sponsorRequests.push(url.href)
      return void request.respond({
        status: 200,
        contentType: 'application/json',
        headers: { 'Access-Control-Allow-Origin': '*' },
        body: JSON.stringify([{ name: 'QA Sponsor', url: 'https://example.test/' }]),
      })
    }
    void request.abort()
  })
  await page.evaluateOnNewDocument(() => {
    window.qa = { updates: 0, changes: 0, urls: [] }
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
          case 'get_settings': return { autoCheckUpdate: false, language: 'zh-CN' }
          case 'get_default_download_dir': return '/tmp/downloads'
          case 'get_disk_space': return { free: 1e10, total: 1e11 }
          case 'history_get': return []
          case 'detect_dependencies': return []
          case 'check_update':
            window.qa.updates++
            return { hasUpdate: false, currentVersion: '1.13.1' }
          case 'open_external':
            window.qa.urls.push(args.url)
            return { ok: true }
          case 'is_installing_deps': return false
          case 'plugin:event|listen': return nextEvent++
          case 'plugin:event|unlisten': return undefined
          default: return undefined
        }
      },
    }
  })
  await page.setViewport({ width: 1200, height: 900 })
  await page.goto(origin, { waitUntil: 'domcontentloaded' })
  await page.waitForSelector('.nav-item:last-child')
  await page.click('.nav-item:last-child')
  await page.waitForSelector('.about-view .identity-version')
  await page.waitForFunction(() => document.querySelector('.about-view .identity-version')?.textContent === 'v1.13.1')

  async function checkLayout(width, height, rail) {
    await page.setViewport({ width, height })
    // 只模拟右侧栏占用宽度，避免为了布局测试创建真实下载任务。
    await page.$eval('.workarea', (el, enabled) => el.classList.toggle('with-rail', enabled), rail)
    await page.evaluate(async () => {
      await document.fonts.ready
      await Promise.all(document.getAnimations().map((animation) => animation.finished.catch(() => {})))
    })
    const result = await page.evaluate(() => {
      const scroll = document.querySelector('.main-scroll')
      const bounds = scroll.getBoundingClientRect()
      const controls = [...document.querySelectorAll('.about-view button')]
      return {
        overflow: scroll.scrollHeight - scroll.clientHeight,
        hidden: controls.filter((el) => {
          const r = el.getBoundingClientRect()
          const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)
          return !(r.width && r.height && r.top >= bounds.top && r.bottom <= bounds.bottom &&
            r.left >= bounds.left && r.right <= bounds.right && el.contains(top))
        }).map((el) => el.textContent.trim()),
        contributors: document.querySelectorAll('.contributor-chip').length,
        links: document.querySelectorAll('.link-card').length,
      }
    })
    assert.deepEqual(result, { overflow: 0, hidden: [], contributors: 9, links: 5 },
      `${width}×${height}${rail ? ' 有传输栏' : ''} 的关于页必须一屏显示`)
  }

  await checkLayout(1200, 900, false)
  await checkLayout(880, 560, false)
  await checkLayout(880, 560, true)
  await page.click('.topbar .seg button:last-child')
  await page.waitForFunction(() => document.querySelector('#about-contributors')?.textContent === 'Contributors')
  await checkLayout(880, 560, true)
  if (process.env.ABOUT_QA_SCREENSHOT) await page.screenshot({ path: process.env.ABOUT_QA_SCREENSHOT })

  assert.equal(await page.$('.version-select, .changelog'), null, '关于页不再渲染内嵌日志')
  assert.equal(await page.evaluate(() => window.qa.changes), 0, '关于页不得读取内嵌日志')
  await page.click('.about-view .update-btn')
  await page.waitForFunction(() => window.qa.updates > 0)
  await page.click('.link-card:first-child')
  await page.waitForFunction(() => window.qa.urls.some((url) => url.endsWith('/issues/new')))
  assert.equal(sponsorRequests.length, 0, '主页面不应预请求赞助名单')

  await page.click('.about-view .page-foot button')
  await page.waitForSelector('dialog[open] .support-qr img')
  await page.waitForFunction(() => document.querySelector('dialog[open] .sponsor-name')?.textContent === 'QA Sponsor')
  await page.keyboard.press('Escape')
  await page.waitForFunction(() => !document.querySelector('dialog[open]'))
  assert.deepEqual(errors, [])
  console.log('关于页校验通过：中英文桌面最小尺寸一屏显示，检查更新与支持入口可用。')
} finally {
  await browser.close()
}
