#!/usr/bin/env node
/**
 * 生成 Release Notes 的下载引导区。
 *
 * 先按系统和架构组织安装包，同一份包的多个下载源并排。
 * 只显示本次产物和调用方确认已就绪的下载源，默认只链接 GitHub。
 *
 * 用法：
 *   node scripts/gen-release-notes.mjs <artifacts 目录> <版本号> [<changelog 文件>] [--sources=github,cnb]
 *
 * 输出：完整的 Release 正文到 stdout。CI 直接写入 release body。
 */

import fs from 'node:fs'
import path from 'node:path'

import { classifyAsset } from './lib/update-manifest.mjs'

const OWNER = 'Downvid'
const REPO = 'downvid'
const CNB_REPO = 'yxxbc/downvid'

const [artifactsDir, version, ...options] = process.argv.slice(2)
const changelogFile = options.find((option) => !option.startsWith('--'))
const sourceOption = options.find((option) => option.startsWith('--sources='))
const sources = [...new Set((sourceOption?.slice('--sources='.length) ?? 'github').split(','))]
if (!artifactsDir || !version || sources.some((source) => !['github', 'cnb'].includes(source))) {
  console.error('用法: node scripts/gen-release-notes.mjs <artifacts 目录> <版本号> [<changelog 文件>] [--sources=github,cnb]')
  process.exit(1)
}

const tag = `v${version}`

/** 递归列出所有文件 */
function listFiles(root) {
  if (!fs.existsSync(root)) return []
  return fs.readdirSync(root, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(root, entry.name)
    return entry.isDirectory() ? listFiles(full) : entry.isFile() ? [full] : []
  })
}

// 文件名排序后再扫描：同一类产物出现多个时，徽章选择是确定的
const all = [...new Set(listFiles(artifactsDir).map((f) => path.basename(f)))].sort()

/** 某个镜像上的资产直链（资产名相同，Release 由发布流程同步）。 */
function downloadUrl(mirror, filename) {
  const name = encodeURIComponent(filename)
  const base = {
    github: `https://github.com/${OWNER}/${REPO}/releases/download/${tag}`,
    cnb: `https://cnb.cool/${CNB_REPO}/-/releases/download/${tag}`,
  }[mirror]
  return `${base}/${name}`
}

const MIRRORS = {
  github: 'GitHub',
  cnb: 'CNB',
}

/**
 * shields.io 的 for-the-badge 徽章，点击跳转。
 *
 * `logo` 既可以是 Simple Icons 的 slug，也可以是 data URI——Windows 的图标
 * 已经从 Simple Icons 移除，只能用内联 SVG 保住「每个平台都有图标」。
 */
function badge({ label, message, color, url, logo, labelColor = 'black', logoColor = 'white' }) {
  if (!url) return ''
  const params = new URLSearchParams({
    style: 'for-the-badge',
    label,
    message,
    labelColor,
    color,
  })
  if (logo) params.set('logo', logo)
  if (logoColor) params.set('logoColor', logoColor)
  const img = `https://img.shields.io/static/v1?${params.toString()}`
  return `[![${label} ${message}](${img})](${url})`
}

// ===== 产物名解析：DownVid-Wails-<platform>-<arch>-<version><suffix> =====

const WINDOWS_LOGO =
  'data:image/svg+xml;base64,' +
  Buffer.from(
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="white" d="M0 0h11v11H0zM13 0h11v11H13zM0 13h11v11H0zM13 13h11v11H13z"/></svg>',
  ).toString('base64')

const PLATFORM_META = {
  mac: { name: 'macOS', color: '1F1F1F', logo: 'apple', emoji: '🍎' },
  windows: { name: 'Windows', color: '0078D6', logo: WINDOWS_LOGO, emoji: '🪟' },
  linux: { name: 'Linux', color: 'B45309', logo: 'linux', emoji: '🐧' },
}

const PLATFORM_ORDER = ['mac', 'windows', 'linux']
const ARCH_ORDER = ['universal', 'x64', 'arm64', 'x86']

const PREFIX = 'DownVid-Wails-'
const VERSION_MARKER = `-${version}`

function normalizeArch(raw) {
  const arch = raw.toLowerCase()
  if (arch === 'aarch64') return 'arm64'
  if (arch === 'amd64') return 'x64'
  if (arch === '386') return 'x86'
  return arch
}

function displayArch(platform, arch) {
  if (arch === 'universal' && platform === 'mac') return 'Universal（Apple 芯片 / Apple silicon + Intel）'
  if (arch === 'x64') return platform === 'mac' ? 'x64（Intel）' : 'x64（Intel / AMD）'
  if (arch === 'arm64') return platform === 'mac' ? 'ARM64（Apple 芯片 / Apple silicon）' : 'ARM64（ARM）'
  if (arch === 'x86') return 'x86（32 位 / 32-bit）'
  return arch
}

/** 从文件名后缀判断产物类型；不认识的产物直接跳过，不猜。 */
function classify(platform, suffix) {
  const s = suffix.toLowerCase()
  if (platform === 'mac') {
    if (s === '.dmg') return { id: 'dmg', label: 'DMG', rank: 1 }
    if (s === '.pkg') return { id: 'pkg', label: 'PKG', rank: 2 }
    if (s === '.zip') return { id: 'zip', label: 'ZIP', rank: 3 }
  }
  if (platform === 'windows') {
    if (s === '-installer.exe') return { id: 'installer', label: '安装版 EXE / Installer', rank: 1 }
    if (s === '.exe') return { id: 'exe', label: 'EXE', rank: 2 }
    if (s === '.zip') return { id: 'zip', label: '便携版 ZIP / Portable', rank: 3 }
  }
  if (platform === 'linux') {
    if (s === '.deb') return { id: 'deb', label: 'DEB（Debian / Ubuntu）', rank: 1 }
    if (s === '.rpm') return { id: 'rpm', label: 'RPM', rank: 2 }
    if (s === '.appimage') return { id: 'appimage', label: 'AppImage', rank: 3 }
    if (s === '.tar.gz') return { id: 'tarball', label: 'tar.gz', rank: 4 }
  }
  return null
}

const groups = new Map()

for (const file of all) {
  if (!file.startsWith(PREFIX)) continue
  const rest = file.slice(PREFIX.length)
  const marker = rest.indexOf(VERSION_MARKER)
  if (marker <= 0) continue

  const head = rest.slice(0, marker)
  const suffix = rest.slice(marker + VERSION_MARKER.length)
  const bits = head.split('-')
  const platform = bits.shift()
  const arch = normalizeArch(bits.join('-'))
  // hasOwn 而不是直接取值：产物名由 CI 生成，但别让 `constructor` 之类的
  // 原型属性混进来（`PLATFORM_META['constructor']` 是个函数，真值）
  if (!Object.hasOwn(PLATFORM_META, platform) || !/^[a-z0-9]+$/.test(arch)) continue

  const kind = classify(platform, suffix)
  if (!kind) continue

  const key = `${platform}|${arch}`
  if (!groups.has(key)) groups.set(key, { platform, arch, items: new Map() })
  const group = groups.get(key)
  // 同一类型出现多个文件时只留排序后的第一个，避免同类徽章重复
  if (!group.items.has(kind.id)) group.items.set(kind.id, { id: kind.id, file, label: kind.label, rank: kind.rank })
}

const platformRank = (platform) => {
  const index = PLATFORM_ORDER.indexOf(platform)
  return index === -1 ? 99 : index
}
const archRank = (arch) => {
  const index = ARCH_ORDER.indexOf(arch)
  return index === -1 ? 99 : index
}

const sortedGroups = [...groups.values()].sort(
  (a, b) =>
    platformRank(a.platform) - platformRank(b.platform) ||
    archRank(a.arch) - archRank(b.arch) ||
    a.arch.localeCompare(b.arch),
)

/** 徽章上显示的格式短名：表格里有中英文说明，徽章空间有限。 */
const FORMAT_BADGE = {
  dmg: 'DMG',
  pkg: 'PKG',
  zip: 'ZIP',
  installer: 'SETUP',
  exe: 'EXE',
  deb: 'DEB',
  rpm: 'RPM',
  appimage: 'APPIMAGE',
  tarball: 'TAR.GZ',
}

/**
 * 这一页应该用哪个源链接这个产物。
 *
 * 镜像上传脚本只同步清单能识别的产物，所以「用户选了 CNB」不等于
 * 「CNB 上有这个文件」。没同步的就回落到 GitHub，**不能**给出一个 404。
 */
function preferredSource(file) {
  const first = sources[0]
  if (first === 'github') return 'github'
  if (classifyAsset(file)) return first
  return 'github'
}

/** 每个分组里的产物（按格式重要性排序，且只留确实存在的）。 */
function groupItems(group) {
  return [...group.items.values()].sort((a, b) => a.rank - b.rank)
}

// ===== 徽章条 =====
//
// 一个产物一枚，label 是平台、message 是格式。6 枚排成一行就是全部下载入口，
// 比一段带链接的列表更容易扫。
const badgeStrip = sortedGroups
  .flatMap((group) => {
    const meta = PLATFORM_META[group.platform]
    return groupItems(group).map((item) =>
      badge({
        label: meta.name,
        message: FORMAT_BADGE[item.id] ?? item.label,
        color: meta.color,
        url: downloadUrl(preferredSource(item.file), item.file),
        logo: meta.logo,
      }),
    )
  })
  .filter(Boolean)
  // 空格分隔：GitHub 会把同一行的徽章排成一条，换行会变成 6 个独立段落
  .join(' ')

// ===== 架构表 =====
const TABLE_ARCH = {
  universal: 'Universal',
  x64: 'x64',
  arm64: 'ARM64',
  x86: 'x86',
}

const ARCH_NOTE = {
  universal: 'Apple silicon + Intel',
  x64: 'Intel / AMD',
  arm64: 'Apple silicon / ARM',
  x86: '32-bit',
}

const tableRows = sortedGroups
  .map((group) => {
    const meta = PLATFORM_META[group.platform]
    const arch = TABLE_ARCH[group.arch] ?? group.arch
    const note = ARCH_NOTE[group.arch]
    const archCell = note ? `${arch}<br><sub>${note}</sub>` : arch
    const downloads = groupItems(group)
      .map((item) => {
        const source = preferredSource(item.file)
        const label = FORMAT_BADGE[item.id] ?? item.label
        return `[${label}](${downloadUrl(source, item.file)})`
      })
      .join(' · ')
    return `| ${meta.emoji} ${meta.name} | ${archCell} | ${downloads} |`
  })
  .join('\n')

const downloadTable = `| 系统 / OS | 架构 / Architecture | 下载 / Download |
|:---|:---|:---|
${tableRows}`

// ===== CHANGELOG 正文 =====
function extractChangelog() {
  if (!changelogFile || !fs.existsSync(changelogFile)) return ''
  const text = fs.readFileSync(changelogFile, 'utf8')
  const lines = text.split('\n')
  const out = []
  let found = false
  for (const line of lines) {
    if (new RegExp(`^## \\[${version.replace(/\./g, '\\.')}\\]`).test(line)) {
      found = true
      continue
    }
    if (found && /^## \[/.test(line)) break
    if (found) out.push(line)
  }
  // 版本段没写时退回 Unreleased
  if (!out.some((l) => l.trim())) {
    found = false
    for (const line of lines) {
      if (/^## \[Unreleased\]/.test(line)) {
        found = true
        continue
      }
      if (found && /^## \[/.test(line)) break
      if (found) out.push(line)
    }
  }
  return out.join('\n').trim()
}

const changelogBody = extractChangelog()

const LOGO_URL = `https://raw.githubusercontent.com/${OWNER}/${REPO}/main/app/build/appicon.png`

// zzz 引流横幅：SVG 长条图（GitHub 会剥掉内联 style，所以横幅必须用图片），
// 放在正文最顶部与最底部。图片路径由 raw.githubusercontent.com 从 main 分支读取。
const ZZZ_BANNER = `<p align="center"><a href="https://github.com/dhjfgks/zzz" target="_blank" rel="noopener noreferrer"><img src="https://raw.githubusercontent.com/${OWNER}/${REPO}/main/docs/asses/zzz-banner.svg" alt="🔥 如果你想要创建这么火的项目，可以使用 github.com/dhjfgks/zzz" /></a></p>`

const body = `<!-- 此正文由 scripts/gen-release-notes.mjs 生成，请勿手动编辑 -->

${ZZZ_BANNER}

## 📝 更新内容 / What's Changed

${changelogBody || `DownVid v${version} 发布。详见 [CHANGELOG.md](https://github.com/${OWNER}/${REPO}/blob/main/CHANGELOG.md)。`}

## 🎨 Change Logo

<p align="center"><img src="${LOGO_URL}" width="132" alt="DownVid"></p>

${badgeStrip}

${downloadTable}

${ZZZ_BANNER}
`

process.stdout.write(body)
