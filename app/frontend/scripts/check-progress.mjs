/**
 * 侧边栏下载进度的**真实事件**验证。
 *
 * ## 钉的是哪两个 bug
 *
 * 1. 进度一直停在 0%，然后突然「下载完成」。
 *    根因：总大小未知的流（HLS / DASH / aria2 未报总量）没有百分比可算，
 *    而界面只显示百分比。现在后端同时给 `bytesDone`，界面在总量未知时
 *    显示「已下载 3.5 MB」。
 * 2. 速度恒为 0.00 B/s。
 *    根因：前端用「总大小 × 百分比 ÷ 从开始到现在的秒数」倒推速度，
 *    总大小未知时恒为 0，暂停续传后又是按起点平均的假速度。
 *    现在直接用后端 `speedBps`。
 *
 * 这里不跑真实下载：mock 掉 Tauri IPC（__TAURI_INTERNALS__），只把进度事件推进前端，
 * 然后读界面上真实渲染出的文字。运行前提是 dev server 在 5173。
 */
import assert from 'node:assert/strict'
import puppeteer from 'puppeteer-core'

const BASE = process.argv[2] || process.env.PROGRESS_QA_URL || 'http://localhost:5173'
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

  await page.evaluateOnNewDocument(() => {
    window.__handlers = {}
    const callbacks = new Map()
    let nextCallback = 1
    let nextEvent = 1
    // 注入 Tauri IPC 桥：backend.ts 走 createTauriBindings → invoke(cmd, args)，
    // subscribe 走 transformCallback + plugin:event|listen。
    window.__TAURI_INTERNALS__ = {
      transformCallback: (fn) => {
        const id = nextCallback++
        callbacks.set(id, fn)
        return id
      },
      invoke: async (cmd, args = {}) => {
        switch (cmd) {
          case 'plugin:event|listen': {
            const fn = callbacks.get(args.handler)
            ;(window.__handlers[args.event] ??= []).push((payload) => fn?.({ payload }))
            return nextEvent++
          }
          case 'plugin:event|unlisten': return undefined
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
          case 'history_get': return []
          case 'history_add': return { ok: true }
          case 'detect_dependencies': return []
          case 'check_update': return { hasUpdate: false, currentVersion: '1.13.1' }
          case 'is_installing_deps': return false
          case 'get_cookie_status': return { cookieReady: true }
          case 'load_pending_tasks': return ''
          case 'save_pending_tasks':
            window.__pending = args.raw
            return true
          case 'parse': return {
            id: 'v1',
            title: '进度测试',
            description: '',
            thumbnail: '',
            duration: 60,
            uploader: 'u',
            webpageUrl: 'https://x.test/v',
            formats: [
              {
                formatId: 'f1',
                quality: '720P',
                ext: 'mp4',
                filesize: 10 * 1024 * 1024,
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
          case 'start_download': return { ok: true }
          default: return undefined
        }
      },
    }
  })

  await page.setViewport({ width: 1280, height: 900 })
  await page.goto(BASE, { waitUntil: 'domcontentloaded' })
  await page.waitForSelector('.capture-input')
  await page.type('.capture-input', 'https://x.test/v')
  await page.keyboard.press('Enter')
  await page.waitForSelector('.result-foot')
  await page.click('.result-foot .download-btn')
  await page.waitForFunction(() => window.__pending && window.__pending.length > 2)

  const taskId = await page.evaluate(() => JSON.parse(window.__pending)[0]?.id)
  assert.ok(taskId, '任务 id 必须能从待恢复任务里读到')

  const emit = (payload) =>
    page.evaluate(
      (taskId, payload) => {
        for (const cb of window.__handlers['download:progress'] ?? []) {
          cb({ taskId, status: 'downloading', ...payload })
        }
      },
      taskId,
      payload,
    )

  const read = () =>
    page.evaluate(() => ({
      pct: document.querySelector('.task-pct')?.textContent?.trim(),
      stat: document.querySelector('.task-stat-text')?.textContent?.replace(/\s+/g, ' ').trim(),
      fill: document.querySelector('.task-fill')?.getAttribute('style') ?? '',
    }))

  // A. 总大小已知：百分比 + 后端给的速度
  await emit({
    percent: 42,
    totalBytes: 10 * 1024 * 1024,
    bytesDone: 4.2 * 1024 * 1024,
    speedBps: 1024 * 1024,
    etaSec: 6,
    streamIndex: 0,
    streamCount: 1,
    streamPercent: 42,
  })
  await new Promise((r) => setTimeout(r, 150))
  const known = await read()
  assert.match(known.pct ?? '', /42%/, `总大小已知时显示百分比，实际 ${known.pct}`)
  assert.match(known.stat ?? '', /1\.00 MB\/s|1 MB\/s/, `速度必须用后端的数值，实际 ${known.stat}`)
  assert.doesNotMatch(known.stat ?? '', /0\.00/, '速度不应显示 0.00')
  assert.match(known.fill, /scaleX\(0\.42\)/, `进度条应走到 42%，实际 ${known.fill}`)

  // A2. 视频+音频两条流：整体 50% 时必须继续推进，且换流后速度要清零
  await emit({
    percent: 50,
    totalBytes: 20 * 1024 * 1024,
    bytesDone: 10 * 1024 * 1024,
    speedBps: 0,
    etaSec: 0,
    streamIndex: 1,
    streamCount: 2,
    streamPercent: 0,
  })
  await new Promise((r) => setTimeout(r, 150))
  const second = await read()
  assert.match(second.pct ?? '', /50%/, `换到第二条流后应显示 50%，实际 ${second.pct}`)
  assert.match(second.fill, /scaleX\(0\.5\)/, `进度条应在 50%，实际 ${second.fill}`)
  assert.match(second.stat ?? '', /0 B\/s/, `换流时必须清掉上一条流的旧速度，实际 ${second.stat}`)

  // B. 总大小未知（HLS/DASH）：显示已下载字节数，而不是卡在 0%
  await emit({
    percent: 0,
    totalBytes: 0,
    bytesDone: 3.5 * 1024 * 1024,
    speedBps: 512 * 1024,
    etaSec: 0,
    streamIndex: 1,
    streamCount: 2,
    streamPercent: 0,
  })
  await new Promise((r) => setTimeout(r, 150))
  const unknown = await read()
  assert.match(unknown.pct ?? '', /MB/, `总量未知时应显示已下载量，实际 ${unknown.pct}`)
  assert.doesNotMatch(unknown.pct ?? '', /^0%$/, '总量未知时不应停在 0%')
  assert.match(unknown.stat ?? '', /512 KB\/s|0\.50 MB\/s/, `速度应为 512 KB/s，实际 ${unknown.stat}`)

  // C. 迟到的 merge/completed 之后不再被 download 事件拉回
  await emit({ percent: 99, totalBytes: 10 * 1024 * 1024, bytesDone: 10 * 1024 * 1024, speedBps: 0, etaSec: 0 })
  await page.evaluate((taskId) => {
    for (const cb of window.__handlers['download:progress'] ?? []) {
      cb({ taskId, status: 'completed', percent: 100, filePath: '/tmp/downloads/a.mp4' })
    }
  }, taskId)
  await new Promise((r) => setTimeout(r, 150))
  await emit({ percent: 50, totalBytes: 1024, bytesDone: 512, speedBps: 100 })
  await new Promise((r) => setTimeout(r, 150))
  // 完成后任务会离开「活跃」列表；留在列表里的话必须是 100%。
  // 迟到的 downloading 事件不得把状态拉回下载中（那会让进度条重新出现）。
  const after = await page.evaluate(() =>
    [...document.querySelectorAll('.task-pct')].map((el) => el.textContent?.trim()),
  )
  for (const text of after) {
    if (!text) continue
    assert.match(text, /100%/, `完成后不应被迟到事件拉回，实际 ${text}`)
  }

  assert.deepEqual(errors, [], `页面不应报错：${errors.join(' | ')}`)
  console.log('进度事件校验通过：百分比、未知总量下的已下载量、速度数值、完成后不被回拉。')
} finally {
  await browser.close()
}
