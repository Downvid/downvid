#!/usr/bin/env node
/**
 * 产品官网（website/）静态校验。
 *
 * 官网是**无构建的多文件静态站**（website/index.html + styles.css + app.js），
 * 改完直接推 main 就会由 deploy-website 工作流发布——中间没有任何构建或校验步骤，
 * 写错只会静默地出现在线上。这个脚本把这些「静默失败」变成 CI 里的一次红叉：
 *
 *   1. 无构建约定：只允许本地 styles.css / app.js，不出现第三方脚本 / 样式表
 *      （字体 CDN 除外），否则「无构建、无依赖」的前提就不成立了。注意 img 标签
 *      不算依赖：shields.io 徽章与 raw.githubusercontent 的图片是刻意的例外
 *   2. 引用的仓库资源必须真实存在：og:image、favicon、截图都是 raw.githubusercontent
 *      的绝对地址，文件被改名/删除时线上是裂图，本地毫无提示
 *   3. 中英词条必须**双向**成对：`data-i18n` 占位 ↔ I18N.en 词条。
 *      缺英文 → 该处永远显示中文；多了没人用的词条 → 只是垃圾，一并报出来
 *   4. 配色必须与应用（app/frontend/src/app.css 的 @theme）一致：官网主色是手抄的，
 *      改了应用主题不改官网就会出现「官网和应用不像一家人」
 *   5. 仓库坐标：raw 链接必须指向 shared/app.ts 里的 owner/repo
 *      （换仓库时官网是最后被想起来的那处）
 *   6. 页面脚本里的仓库坐标（下载按钮靠它拼 github.com / api.github.com 地址）
 *      同样必须与 shared/app.ts 一致
 *   7. 下载产物名模板必须与 release.yml 的 build-tauri 产物对得上，且不得是
 *      会被存量客户端静默自动安装的形态（mac .zip / windows -installer.exe /
 *      linux .AppImage，2.0 换框架版 manual-only）：
 *      官网按名字在 Release 产物列表里挑安装包，改了产物名而没改官网不会报错，
 *      只会「所有平台都挑不到」然后静默退回 Releases 页面
 *   8. shields.io 徽章（下载量 / 星标）里的仓库坐标同样必须与 shared/app.ts 一致：
 *      写错了不会报错，徽章只会显示 no data，看起来像项目没人用
 *
 * 用法：node scripts/lint-website.mjs
 */

import fs from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const SITE_DIR = path.join(ROOT, 'website')
const INDEX = path.join(SITE_DIR, 'index.html')
const STYLES = path.join(SITE_DIR, 'styles.css')
const SCRIPT = path.join(SITE_DIR, 'app.js')

const problems = []
const notes = []

for (const [file, label] of [
  [INDEX, 'website/index.html'],
  [STYLES, 'website/styles.css'],
  [SCRIPT, 'website/app.js'],
]) {
  if (!fs.existsSync(file)) {
    console.error('缺少 ' + label)
    process.exit(1)
  }
}

const html = fs.readFileSync(INDEX, 'utf8')
const css = fs.readFileSync(STYLES, 'utf8')
const js = fs.readFileSync(SCRIPT, 'utf8')
const all = [html, css, js].join('\n')
const rel = (p) => path.relative(ROOT, p)

// 刷新版本号的脚本：它的 VERSION_RE 是「版本号占位」的唯一判据，第 7c 项直接复用
const syncScript = fs.readFileSync(path.join(ROOT, 'scripts/sync-website-version.mjs'), 'utf8')

// ===== 0. 仓库坐标（先读，后面几项都要用） =====
const sharedApp = fs.readFileSync(path.join(ROOT, 'shared/app.ts'), 'utf8')
const owner = sharedApp.match(/owner:\s*'([^']+)'/)?.[1]
const repo = sharedApp.match(/repo:\s*'([^']+)'/)?.[1]
if (!owner || !repo) problems.push('shared/app.ts 未能解析出 owner/repo')

// ===== 1. 无构建 / 多文件约定 =====
// `updates/` 是唯一的目录例外：wmlUpdate 的 static manifest 必须和官网
// 一起发布（客户端从自有域名读 GitHub 清单）。
// 它不参与页面构建，但必须被 Pages 原样托管，所以不能挪出 website/。
const ALLOWED_FILES = ['index.html', 'styles.css', 'app.js', 'README.md']
const ALLOWED_DIRS = ['updates']
for (const entry of fs.readdirSync(SITE_DIR, { withFileTypes: true })) {
  if (entry.isDirectory() && ALLOWED_DIRS.includes(entry.name)) continue
  if (!ALLOWED_FILES.includes(entry.name)) {
    problems.push(`website/ 下出现了 ${entry.name}——官网只允许 index.html / styles.css / app.js / updates/，多出来的文件不会被构建流程处理`)
  }
}
// 更新清单被删/损坏时，对应的 static 更新源会失效，而且页面本身看不出异常。
const MANIFESTS = [['manifest.github.json', 'GitHub']]
for (const [file, label] of MANIFESTS) {
  const manifestPath = path.join(SITE_DIR, 'updates', file)
  if (!fs.existsSync(manifestPath)) {
    problems.push(`website/updates/${file} 不存在：${label} 更新源会失效`)
    continue
  }
  try {
    const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'))
    if (manifest.app_id !== 'com.downvid.downvid') {
      problems.push(`website/updates/${file} 的 app_id 是 ${manifest.app_id}，应与 wmlUpdate 的配置一致`)
    }
    if (!Array.isArray(manifest.assets) || manifest.assets.length === 0) {
      problems.push(`website/updates/${file} 没有 assets`)
    }
  } catch (err) {
    problems.push(`website/updates/${file} 不是合法 JSON：${err.message}`)
  }
}
for (const m of html.matchAll(/<script\b[^>]*\bsrc=["']([^"']+)["']/g)) {
  if (m[1] !== 'app.js') problems.push(`index.html 引用了 ${m[1]}；官网只允许本地 app.js 脚本`)
}
// 字体 CDN 是刻意的例外（官网自己声明并预连接）；本地 styles.css 是唯一允许的站点样式表
const ALLOWED_STYLE_HOSTS = ['fonts.googleapis.com', 'fonts.gstatic.com']
for (const m of html.matchAll(/<link\b[^>]*\brel=["']stylesheet["'][^>]*\bhref=["']([^"']+)["']/g)) {
  const href = m[1]
  if (href === 'styles.css') continue
  if (!/^https?:\/\//.test(href) || !ALLOWED_STYLE_HOSTS.some((h) => href.includes(h))) {
    problems.push(`index.html 引用了外部样式表 ${href}；官网只允许本地 styles.css 与字体 CDN`)
  }
}
if (!html.includes('<link rel="stylesheet" href="styles.css">')) problems.push('index.html 没有引用 styles.css')
if (!html.includes('<script src="app.js"></script>')) problems.push('index.html 没有引用 app.js')
if (/<style\b[^>]*>/.test(html)) problems.push('index.html 不应再内联 <style>（样式已拆到 styles.css）')
if (/<script\b(?![^>]*\bsrc=)[^>]*>/.test(html)) problems.push('index.html 不应再内联 <script>（脚本已拆到 app.js）')

// ===== 2. 引用的仓库资源必须存在 =====
const rawPrefix = owner && repo ? `https://raw.githubusercontent.com/${owner}/${repo}/main/` : null
const assetRefs = new Set()
for (const m of all.matchAll(/https:\/\/raw\.githubusercontent\.com\/([^/\s"'<>]+)\/([^/\s"'<>]+)\/([^/\s"'<>]+)\/([^\s"'<>)]+)/g)) {
  const [, refOwner, refRepo, ref, asset] = m
  assetRefs.add(asset)
  if (rawPrefix && `${refOwner}/${refRepo}/${ref}/` !== `${owner}/${repo}/main/`) {
    problems.push(`官网引用的 raw 地址指向 ${refOwner}/${refRepo}@${ref}，与仓库坐标 ${owner}/${repo}@main 不一致`)
  }
}
for (const asset of assetRefs) {
  if (!fs.existsSync(path.join(ROOT, asset))) {
    problems.push(`官网引用了不存在的文件：${asset}（线上会裂图）`)
  }
}

// ===== 3. 中英词条双向成对 =====
const used = new Set()
const placeholderKeys = new Set()
for (const m of html.matchAll(/data-i18n=["']([^"']+)["']/g)) {
  used.add(m[1])
  placeholderKeys.add(m[1])
}
// 脚本里拼装的文案（t('...') 与产物表里的 key: '...'）也算「用到」
for (const m of html.matchAll(/data-i18n-placeholder=["']([^"']+)["']/g)) {
  used.add(m[1])
  placeholderKeys.add(m[1])
}
// 邮件主题这类「只用于属性、不在文本里渲染」的词条：中文默认值就写在属性上
for (const m of html.matchAll(/data-i18n-subject=["']([^"']+)["']/g)) {
  used.add(m[1])
  placeholderKeys.add(m[1])
}
for (const m of js.matchAll(/\bt\(\s*'([^']+)'\s*\)/g)) used.add(m[1])
for (const m of js.matchAll(/\bkey:\s*'([^']+)'/g)) used.add(m[1])

const enBlock = js.match(/en:\s*\{(.*?)\n\s*\},/s)?.[1]
if (!enBlock) {
  problems.push('未能从 app.js 解析出 I18N.en 词条表（结构改了？）')
} else {
  const en = new Set()
  for (const m of enBlock.matchAll(/'([a-z0-9.]+)':/g)) {
    if (en.has(m[1])) problems.push(`I18N.en 里重复定义了 '${m[1]}'`)
    en.add(m[1])
  }
  for (const key of used) {
    if (!en.has(key)) problems.push(`'${key}' 没有对应的英文词条，切到英文会显示中文或 key 本身`)
  }
  for (const key of en) {
    if (!used.has(key)) problems.push(`I18N.en 的 '${key}' 在页面里没有被任何地方使用`)
  }
  notes.push(`中英词条 ${used.size} 组，双向一致`)
}

// ===== 3b. I18N.zh：脚本拼装的文案必须写全 =====
//
// 中文默认值可以写在 HTML 的 data-i18n 原文里（占位符那份），但下载区的文案是
// 脚本拼出来的，HTML 里没有落点——只能在 I18N.zh 里写。漏了会显示成 key 本身。
const zhBlock = js.match(/zh:\s*\{(.*?)\n\s*\},/s)?.[1]
if (!zhBlock) {
  problems.push('未能从 app.js 解析出 I18N.zh 词条表（结构改了？）')
} else {
  const zh = new Set()
  for (const m of zhBlock.matchAll(/'([a-z0-9.]+)':/g)) {
    if (zh.has(m[1])) problems.push('I18N.zh 里重复定义了 ' + m[1])
    zh.add(m[1])
  }
  for (const key of used) {
    if (!zh.has(key) && !placeholderKeys.has(key)) {
      problems.push(key + ' 没有中文词条（脚本拼装的文案必须在 I18N.zh 里）')
    }
  }
  for (const key of zh) {
    if (!used.has(key)) problems.push('I18N.zh 的 ' + key + ' 在页面里没有被任何地方使用')
  }
}

// ===== 4. shields.io 徽章（下载量 / 星标） =====
//
// 下载量 / 星标用 README 同款 shields.io 徽章，数字实时、不再维护静态值。
// 徽章 URL 里的仓库坐标写错**不会报错**：它只会静默显示 no data，
// 看起来就像项目没人用。所以这里要求它与 shared/app.ts 一致。
const badgeUrls = [...html.matchAll(/https:\/\/img\.shields\.io\/[^\s"'<>]+/g)].map((m) => m[0])
if (!badgeUrls.some((u) => /\/github\/downloads\//.test(u))) {
  problems.push('index.html 里找不到 shields.io 下载量徽章（img.shields.io/github/downloads/…）')
}
for (const url of badgeUrls) {
  const ref = url.match(/\/github\/(?:downloads|stars|v\/release|issues|forks|watchers|contributors)\/([^/?]+)\/([^/?]+)/)
  if (ref && (ref[1] !== owner || ref[2] !== repo)) {
    problems.push(
      'shields.io 徽章指向 ' + ref[1] + '/' + ref[2] +
        '，与 shared/app.ts 的 ' + owner + '/' + repo + ' 不一致（徽章会静默显示 no data）',
    )
  }
}
if (badgeUrls.length) notes.push('shields.io 徽章 ' + badgeUrls.length + ' 个，仓库坐标与 shared/app.ts 一致')

// ===== 5. 配色与应用主题一致 =====
// 配色取自应用（app/frontend/src/app.css 的 @theme），抄错不会报错，只会"不像同一个产品"
const THEME_PAIRS = [
  ['--primary', '--color-primary'],
  ['--primary-dim', '--color-primary-dim'],
  ['--accent', '--color-primary-fixed'],
  ['--on-primary', '--color-on-primary'],
  ['--surface', '--color-surface'],
  ['--surface-container', '--color-surface-container'],
  ['--surface-container-high', '--color-surface-container-high'],
  ['--surface-container-highest', '--color-surface-container-highest'],
  ['--on-surface', '--color-on-surface'],
  ['--on-surface-variant', '--color-on-surface-variant'],
  // hero 里的应用界面复刻又抄了一批 token，同样必须与应用一致
  ['--surface-lowest', '--color-surface-container-lowest'],
  ['--surface-low', '--color-surface-container-low'],
  ['--surface-variant', '--color-surface-variant'],
  ['--surface-dim', '--color-surface-dim'],
  ['--primary-fixed', '--color-primary-fixed'],
  ['--on-primary-fixed', '--color-on-primary-fixed'],
  ['--secondary-container', '--color-secondary-container'],
  ['--on-secondary-container', '--color-on-secondary-container'],
  ['--inverse-on-surface', '--color-inverse-on-surface'],
  ['--tertiary', '--color-tertiary'],
  ['--error', '--color-error'],
  ['--outline', '--color-outline'],
]
const styleCss = fs.readFileSync(path.join(ROOT, 'app/frontend/src/app.css'), 'utf8')
const siteRoot = css.match(/:root\s*\{(.*?)\}/s)?.[1] ?? ''
for (const [siteVar, appVar] of THEME_PAIRS) {
  const siteValue = siteRoot.match(new RegExp(`${siteVar}\\s*:\\s*([^;]+);`))?.[1]?.trim().toLowerCase()
  const appValue = styleCss.match(new RegExp(`${appVar}\\s*:\\s*([^;]+);`))?.[1]?.trim().toLowerCase()
  if (!siteValue) {
    problems.push(`index.html 的 :root 缺少 ${siteVar}`)
    continue
  }
  if (!appValue) {
    problems.push(`app/frontend/src/app.css 的 @theme 缺少 ${appVar}（官网在引用它）`)
    continue
  }
  if (siteValue !== appValue) {
    problems.push(`配色不一致：官网 ${siteVar}=${siteValue}，应用 ${appVar}=${appValue}`)
  }
}

// ===== 6. 页面脚本里的仓库坐标 =====
//
// 下载按钮是**运行时**拼 github.com / api.github.com 地址的，第 2 项那种
// raw 链接检查覆盖不到；换仓库时漏改这里 = 按钮指向别人的仓库。
const pageRepo = js.match(/const REPO = \{\s*owner:\s*'([^']+)',\s*repo:\s*'([^']+)'\s*\}/)
if (!pageRepo) {
  problems.push('index.html 里找不到 const REPO = { owner, repo }（下载按钮靠它拼地址）')
} else if (pageRepo[1] !== owner || pageRepo[2] !== repo) {
  problems.push(
    'index.html 的仓库坐标是 ' + pageRepo[1] + '/' + pageRepo[2] +
      '，与 shared/app.ts 的 ' + owner + '/' + repo + ' 不一致',
  )
} else {
  notes.push('下载按钮的仓库坐标 ' + owner + '/' + repo + ' 与 shared/app.ts 一致')
}

// ===== 7. 下载产物名与 release.yml 的 build-tauri 产物对得上 =====
//
// 官网按名字在 Release 产物列表里挑安装包（如 DownVid-mac-universal-{version}.dmg）。
// 改了发布流程的产物名却没改这里，官网不会报错——
// 只是所有平台都挑不到产物，然后静默退回 Releases 页面。
//
// 2.0 是换框架的兼容迁移版（manual-only）：产物名不带 Wails 前缀，且不能
// 出现会被存量客户端自动安装的形态（mac .zip / windows -installer.exe /
// linux .AppImage）——否则官网会把用户引到一个不能自动更新的包。
const releaseYml = fs.readFileSync(path.join(ROOT, '.github/workflows/release.yml'), 'utf8')
const tauriJob = releaseYml.slice(releaseYml.indexOf('build-tauri:'))
const suffixes = [...tauriJob.matchAll(/suffix:\s*([a-z0-9-]+)/g)].map((m) => m[1])
const pageTemplates = [...new Set([...js.matchAll(/'([^']*DownVid-[^']*\{version\}[^']*)'/g)].map((m) => m[1]))]
if (tauriJob.length === 0 || releaseYml.indexOf('build-tauri:') === -1) {
  problems.push('release.yml 里找不到 build-tauri job（发布 job 改名了？）')
} else if (suffixes.length === 0) {
  problems.push('未能从 release.yml 的 build-tauri 解析出产物后缀（矩阵结构改了？）')
} else if (pageTemplates.length === 0) {
  problems.push('app.js 里找不到形如 DownVid-xxx-{version}.yyy 的产物名模板（下载区结构改了？）')
} else {
  for (const template of pageTemplates) {
    const sample = template.split('{version}').join('1.2.3')
    if (!sample.startsWith('DownVid-') || sample.startsWith('DownVid-Wails-')) {
      problems.push('官网的产物名模板 ' + template + ' 在 2.0 应是不带 Wails 前缀的 DownVid-<platform>-<arch>-<version>.<ext>')
      continue
    }
    if (!suffixes.some((suffix) => sample.startsWith(`DownVid-${suffix}-`))) {
      problems.push(
        '官网的产物名模板 ' + template +
          ' 与 release.yml 的 build-tauri 产物名对不上（改名后官网会静默挑不到产物）',
      )
    }
    // manual-only：这三种形态会被已发布客户端静默自动安装（见 docs/release.md「换框架」）
    if (
      /^DownVid-mac-[a-z0-9]+-.*\.zip$/.test(sample) ||
      /^DownVid-windows-[a-z0-9]+-.*-installer\.exe$/.test(sample) ||
      /^DownVid-linux-[a-z0-9]+-.*\.AppImage$/i.test(sample)
    ) {
      problems.push('官网的产物名模板 ' + template + ' 是会被存量客户端自动安装的形态，2.0 换框架版必须 manual-only')
    }
  }
  if (tauriJob.includes('DownVid-Wails-')) {
    problems.push('release.yml 的 build-tauri 仍引用旧名 DownVid-Wails-…（2.0 产物名不带框架前缀）')
  }
  notes.push('下载产物名模板 ' + pageTemplates.length + ' 条与 release.yml 的 build-tauri 一致（manual-only 形态）')
}

// ===== 7b. 平台图标 =====
//
// 脚本按 data-os 从 #osIcons 里克隆图标（主按钮与下载菜单共用）。键名写错不会报错，
// 只会静默地没有图标——所以这里让图标表与脚本里的 PLATFORMS 双向对上。
const iconHost = html.match(/<div id="osIcons"[^>]*>([\s\S]*?)<\/div>/)?.[1] ?? ''
const iconKeys = [...iconHost.matchAll(/<svg data-os="([a-z]+)"/g)].map((m) => m[1])
const scriptPlatforms = [...js.matchAll(/\{ os: '([a-z]+)', key: 'plat\.[a-z]+' \}/g)].map((m) => m[1])
if (iconKeys.length === 0) {
  problems.push('index.html 的 #osIcons 里找不到平台图标（或容器/属性被改名）')
} else if (scriptPlatforms.length === 0) {
  problems.push('index.html 的脚本里找不到 PLATFORMS 表（下载按钮靠它选平台）')
} else {
  for (const os of scriptPlatforms) {
    if (!iconKeys.includes(os)) problems.push('PLATFORMS 里的 ' + os + ' 在 #osIcons 里没有对应图标（按钮会没有图标且不报错）')
  }
  for (const os of iconKeys) {
    if (!scriptPlatforms.includes(os)) problems.push('#osIcons 里的 ' + os + ' 在脚本的 PLATFORMS 里没有被用到')
  }
  notes.push('平台图标 ' + iconKeys.join(' / ') + ' 与脚本 PLATFORMS 一致')
}

// ===== 7c. 版本号占位必须存在 =====
// 官网无构建，版本号占位在 index.html 中、只能是硬编码的：脚本拉到 releases/latest 时
// 会覆盖成真实 tag，但**离线 / 被限流 / 禁用 sessionStorage** 时会退回那个写死的值。
// 因此它必须每次发布后由 scripts/sync-website-version.mjs 刷新，而刷新脚本靠
// `data-version` 定位。标记被删掉不会报错——只会让版本号安静地停在某个旧值上，
// 所以这里要求它与脚本的匹配规则**用的是同一个正则**。
{
  // 取的是字面量**里面**那段（不含首尾的 /），否则 new RegExp 会把斜杠也当模式的一部分
  const versionSource = syncScript.match(/const VERSION_RE = \/(.+)\/\s*$/m)?.[1]
  const versionRe = versionSource ? new RegExp(versionSource) : /(?!)/
  const versionMarkup = html.match(versionRe)
  if (!versionMarkup) {
    problems.push(
      'index.html 里找不到版本号占位（形如 `<p class="dv-about-version" id="dvAboutVersion" data-version>v1.3.4</p>`）。\n' +
        '    scripts/sync-website-version.mjs 靠 data-version 定位，删掉它版本号就再也不会随发布更新了',
    )
  } else if (!/^v\d/.test(versionMarkup[2].trim())) {
    problems.push(`index.html 的版本号占位里不是 v<数字> 形态：${versionMarkup[2].trim()}`)
  } else {
    notes.push(`版本号占位 ${versionMarkup[2].trim()}（发布后由 sync-website-version.mjs 刷新）`)
  }
}

// ===== 7d. 联系邮箱必须与 shared/app.ts 一致 =====
//
// 商务合作 / 赞助的邮箱同时出现在官网、关于页与 README 里。写错**不会报错**——
// 页面照常渲染，只是信件寄不到，要等对方放弃才知道。所以这里把它与
// shared/app.ts 的 CONTACT_EMAIL 比对（那是唯一来源）。
{
  const contactEmail = sharedApp.match(/CONTACT_EMAIL\s*=\s*'([^']+)'/)?.[1]
  if (!contactEmail) {
    problems.push('shared/app.ts 未能解析出 CONTACT_EMAIL（改名了？）')
  } else {
    const mails = [...html.matchAll(/mailto:([^\s"?]+)/g)].map((m) => m[1])
    const contactMails = [...new Set(mails.filter((m) => m.includes('@')))]
    if (contactMails.length === 0) {
      problems.push('index.html 里找不到任何 mailto 联系入口（赞助 / 商务合作的入口被删了？）')
    }
    for (const mail of contactMails) {
      if (mail !== contactEmail) {
        problems.push(`index.html 的 mailto 指向 ${mail}，与 shared/app.ts 的 CONTACT_EMAIL（${contactEmail}）不一致`)
      }
    }
    // 邮件主题必须编码：裸的主题会把空格与方括号截断，收件人看到的是残缺标题
    for (const m of html.matchAll(/mailto:[^\s"?]+\?subject=([^\s"']*)/g)) {
      if (/[\[\] ]/.test(m[1])) {
        problems.push(`index.html 的 mailto 主题未编码：${m[1]}`)
      }
    }
    if (contactMails.length) notes.push(`联系邮箱 ${contactMails.length} 处，与 shared/app.ts 一致`)
  }
}

// ===== 8. 输出 =====
if (problems.length) {
  console.error('官网校验未通过：\n')
  for (const p of problems) console.error(`  ✗ ${p}`)
  console.error('')
  process.exit(1)
}

for (const n of notes) console.log(`  · ${n}`)
console.log(`✓ 官网校验通过（${rel(INDEX)} + styles.css + app.js，引用资源 ${assetRefs.size} 个）`)
