#!/usr/bin/env node
/**
 * 同步「作者的话」公告：仓库根 `announcements/` → 前端内嵌副本。
 *
 * ## 为什么必须是单向同步
 *
 * 公告有两份，用途不同但内容**必须一致**：
 *
 *   announcements/author.<lang>.md            远端读取（GitHub raw / jsDelivr / 反代）
 *   app/frontend/src/announcements/...        打包进产物的离线兜底
 *
 * 应用启动时**优先用远端**，拿不到才退回内嵌那份。于是只要两份不一致，
 * 用户看到的就是远端那份——内嵌的新内容永远不生效，除非用户恰好断网。
 *
 * 这正是发生过的事：作者在 `src/announcements/` 里写了新公告（12-05），
 * 而根部还停在 11-11 的旧版本。线上所有用户看到的都是「插件功能即将开放」，
 * 新那份只有离线时才会出现。两份文件都合法、渲染也正常，**没有任何报错**。
 *
 * 所以：根目录是唯一来源，内嵌那份是生成物。
 *
 * 用法：
 *   node scripts/sync-announcements.mjs           # 覆盖内嵌副本
 *   node scripts/sync-announcements.mjs --check   # 只校验（CI 用）
 */

import fs from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const SOURCE_DIR = path.join(ROOT, 'announcements')
const TARGET_DIR = path.join(ROOT, 'app/frontend/src/announcements')
const LANGS = ['zh', 'en']

/** 解析 frontmatter，只取同步时需要校验的字段。 */
function frontmatter(text) {
  const match = /^---\n([\s\S]*?)\n---/.exec(text)
  if (!match) return null
  const fields = {}
  for (const line of match[1].split('\n')) {
    const at = line.indexOf(':')
    if (at < 0) continue
    fields[line.slice(0, at).trim()] = line.slice(at + 1).trim()
  }
  return fields
}

const problems = []
const pending = []

for (const lang of LANGS) {
  const name = `author.${lang}.md`
  const source = path.join(SOURCE_DIR, name)
  const target = path.join(TARGET_DIR, name)

  if (!fs.existsSync(source)) {
    problems.push(`缺少来源文件 announcements/${name}`)
    continue
  }
  const text = fs.readFileSync(source, 'utf8')

  // frontmatter 是界面显示的标题与日期；缺了会退化成 "Announcement" 与空日期
  const meta = frontmatter(text)
  for (const field of ['title', 'date', 'signature']) {
    if (!meta?.[field]) problems.push(`announcements/${name} 的 frontmatter 缺少 ${field}`)
  }
  if (meta?.date && !/^\d{4}-\d{2}-\d{2}$/.test(meta.date)) {
    problems.push(`announcements/${name} 的 date 不是 YYYY-MM-DD：${meta.date}`)
  }
  // 正文不能只有 frontmatter，否则「作者的话」弹窗是空的
  if (text.replace(/^---[\s\S]*?---/, '').trim().length < 20) {
    problems.push(`announcements/${name} 正文过短`)
  }

  const current = fs.existsSync(target) ? fs.readFileSync(target, 'utf8') : null
  if (current !== text) pending.push({ name, source, target })
}

if (process.argv.includes('--check')) {
  for (const { name, source, target } of pending) {
    problems.push(
      `app/frontend/src/announcements/${name} 与 announcements/${name} 不一致` +
        `（远端优先，内嵌的旧内容永远不会显示）\n  修法：node scripts/sync-announcements.mjs` +
        `\n  来源：${path.relative(ROOT, source)}\n  目标：${path.relative(ROOT, target)}`,
    )
  }
  if (problems.length) {
    console.error('公告校验未通过：')
    for (const problem of problems) console.error('  - ' + problem)
    process.exit(1)
  }
  console.log('公告校验通过：根目录与内嵌副本一致，frontmatter 完整。')
  process.exit(0)
}

if (problems.length) {
  console.error('公告同步失败：')
  for (const problem of problems) console.error('  - ' + problem)
  process.exit(1)
}

fs.mkdirSync(TARGET_DIR, { recursive: true })
for (const { name, source, target } of pending) {
  fs.copyFileSync(source, target)
  console.log(`已同步 ${name}`)
}
if (pending.length === 0) console.log('公告已是最新，无需改动。')
