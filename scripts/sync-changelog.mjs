#!/usr/bin/env node
/**
 * 同步双语 CHANGELOG：仓库根源文件 → 内嵌副本。
 *
 * 来源（唯一真源）：
 *   CHANGELOG.md      中文（GitHub 首页 / Release Notes / Go 内嵌副本）
 *   CHANGELOG.en.md   英文（前端双语界面）
 *
 * 生成物：
 *   app/internal/changelog/CHANGELOG.md       Go 侧 `//go:embed`（只能包含包目录内文件）
 *   app/frontend/src/changelog/zh-CN.md       前端内嵌（raw import）
 *   app/frontend/src/changelog/en-US.md       前端内嵌（raw import）
 *
 * ## 为什么要有这个脚本
 *
 * 拷贝出来的副本会**静默过期**：改了根部的 CHANGELOG、忘了同步，
 * 应用里的「更新日志」还停在旧内容，而构建与测试都不会报错。
 *
 * ## 双语约定
 *
 * 新版本条目应同时写进两份文件；英文文件可以暂缺尚未翻译的旧版本，
 * 前端会按版本回退到中文（见 `app/frontend/src/lib/changelog.ts`）。
 * 但英文里出现的版本必须在中文文件里存在，日期也必须一致——
 * 版本号对不上通常是把 `1.15.0` 写成了别的值，界面会静默匹配不到。
 *
 * 用法：
 *   node scripts/sync-changelog.mjs           # 同步
 *   node scripts/sync-changelog.mjs --check   # 只校验（CI 用）
 */

import fs from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')

const LANGS = [
  {
    label: '中文',
    source: 'CHANGELOG.md',
    copies: ['app/internal/changelog/CHANGELOG.md', 'app/frontend/src/changelog/zh-CN.md'],
  },
  {
    label: 'English',
    source: 'CHANGELOG.en.md',
    copies: ['app/frontend/src/changelog/en-US.md'],
  },
]

const read = (p) => fs.readFileSync(p, 'utf8').replace(/\r\n/g, '\n')
const checkOnly = process.argv.includes('--check')

// 只比「版本段落」：文件头与空行差异不该让 CI 变红。
//
// 这个函数存在的理由：解析只认 `## [版本]` 段落，文件头、空行数量、
// 行尾空格对它毫无影响。逐字节比较会让「在根文件里调了一下空行」这种
// 无害改动把 CI 弄红，而真正在意的东西（版本内容）反而淹没在噪音里。
function versionBody(text) {
  const lines = text.split('\n')
  const start = lines.findIndex((l) => /^## \[/.test(l))
  return start === -1 ? '' : lines.slice(start).join('\n').trimEnd()
}

/** 提取版本标题与日期：Map<版本键, 日期>（Unreleased 键统一成 unreleased）。 */
function versionHeadings(text) {
  const out = new Map()
  for (const match of text.matchAll(/^## \[([^\]]+)\](?:\s*-\s*(\d{4}-\d{2}-\d{2}))?\s*$/gm)) {
    const raw = match[1].trim()
    const key = raw.toLowerCase() === 'unreleased' ? 'unreleased' : raw.replace(/^v/i, '')
    if (!out.has(key)) out.set(key, match[2] ?? '')
  }
  return out
}

const problems = []
const pending = []
let zhHeadings = null

for (const lang of LANGS) {
  const sourcePath = path.join(ROOT, lang.source)
  if (!fs.existsSync(sourcePath)) {
    problems.push(`缺少来源文件 ${lang.source}`)
    continue
  }
  const source = read(sourcePath)
  const headings = versionHeadings(source)
  if (!headings.size) problems.push(`${lang.source} 里没有任何 ## [版本] 段落`)

  if (lang.source === 'CHANGELOG.md') {
    zhHeadings = headings
  } else if (zhHeadings) {
    // 英文文件允许只翻译部分旧版本，但出现的版本必须在中文里有且日期一致
    for (const [version, date] of headings) {
      if (!zhHeadings.has(version)) {
        problems.push(`${lang.source} 的版本 ${version} 在 CHANGELOG.md 里不存在`)
      } else if (zhHeadings.get(version) && date && zhHeadings.get(version) !== date) {
        problems.push(
          `${lang.source} 的 ${version} 日期为 ${date}，与 CHANGELOG.md 的 ${zhHeadings.get(version)} 不一致`,
        )
      }
    }
  }

  for (const rel of lang.copies) {
    const destPath = path.join(ROOT, rel)
    if (!fs.existsSync(destPath)) {
      pending.push({ lang, sourcePath, destPath, rel, missing: true })
      continue
    }
    if (versionBody(source) !== versionBody(read(destPath))) {
      pending.push({ lang, sourcePath, destPath, rel, missing: false })
    }
  }
}

if (checkOnly) {
  for (const item of pending) {
    problems.push(
      item.missing
        ? `${item.rel} 不存在（应用里的更新日志会读不到内容）\n  修法：node scripts/sync-changelog.mjs`
        : `${item.rel} 与根部的 ${item.lang.source} 不一致（应用里的更新日志会停留在旧内容）\n  修法：node scripts/sync-changelog.mjs`,
    )
  }
  if (problems.length) {
    console.error('CHANGELOG 校验未通过：')
    for (const problem of problems) console.error('  ✗ ' + problem)
    process.exit(1)
  }
  console.log('CHANGELOG 副本一致（中英文版本段落逐字相同，英文版本日期与中文一致）')
  process.exit(0)
}

if (problems.length) {
  console.error('CHANGELOG 同步失败：')
  for (const problem of problems) console.error('  - ' + problem)
  process.exit(1)
}

for (const item of pending) {
  fs.mkdirSync(path.dirname(item.destPath), { recursive: true })
  fs.copyFileSync(item.sourcePath, item.destPath)
  console.log(`已同步 ${item.lang.source} → ${item.rel}`)
}
if (pending.length === 0) console.log('CHANGELOG 已是最新，无需改动。')
