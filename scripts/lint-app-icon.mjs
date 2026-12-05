#!/usr/bin/env node
/**
 * 校验 `app/build/appicon.png` 还是**我们的**图标。
 *
 * ## 为什么值得一条 lint
 *
 * Wails 的行为是：`build/` 下缺哪个文件，就用**内置默认**补上并写回磁盘
 * （`pkg/buildassets/buildassets.go` 的 `ReadFile`）。默认 appicon 是一张
 * 泛用的 Wails 图标，和 DownVid 没有关系。
 *
 * 实际事故：`app/build/appicon.png` 被误删，下一次 `wails dev` 启动时
 * 被静默换成了 Wails 默认图。构建、测试、类型检查全绿——只有打出来的
 * 安装包和程序坞里变成别人的图标，而且旧图标已经从工作区消失，
 * 不查 git 根本发现不了。
 *
 * 因此这里钉住「appicon.png 与登记过的哈希一致」。图标是**有意**更换时：
 *   1. 换掉 `app/build/appicon.png`
 *   2. 跑 `node scripts/lint-app-icon.mjs --update`
 *
 * 用法：
 *   node scripts/lint-app-icon.mjs            # 校验
 *   node scripts/lint-app-icon.mjs --update   # 换图标后重新登记
 */

import crypto from 'node:crypto'
import fs from 'node:fs'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const ICON = path.join(ROOT, 'app/build/appicon.png')
const RECORD = path.join(ROOT, 'scripts/data/appicon.sha256')

/** 读 PNG 的 IHDR：宽高在第 16..24 字节（大端）。 */
function pngSize(buffer) {
  if (buffer.length < 24 || buffer.toString('ascii', 1, 4) !== 'PNG') return null
  return { width: buffer.readUInt32BE(16), height: buffer.readUInt32BE(20) }
}

function digest(buffer) {
  return crypto.createHash('sha256').update(buffer).digest('hex')
}

function readRecorded() {
  try {
    return fs
      .readFileSync(RECORD, 'utf8')
      .split('\n')
      .map((line) => line.trim())
      .filter((line) => line && !line.startsWith('#'))
      .map((line) => line.split(/\s+/)[0])
      .find((hash) => /^[0-9a-f]{64}$/.test(hash))
  } catch {
    return undefined
  }
}

const icon = fs.existsSync(ICON) ? fs.readFileSync(ICON) : null
if (!icon) {
  console.error(
    '✗ 找不到 app/build/appicon.png\n' +
      '  Wails 会在下次构建时用内置默认图标补上——那会让安装包变成 Wails 的图标。\n' +
      '  请先从 git 恢复：git checkout -- app/build/appicon.png',
  )
  process.exit(1)
}

const size = pngSize(icon)
if (!size) {
  console.error('✗ app/build/appicon.png 不是合法的 PNG')
  process.exit(1)
}
// Wails 会把 appicon 转成各平台的图标尺寸；小于 1024 会被放大后发糊。
if (size.width < 1024 || size.height < 1024) {
  console.error(`✗ appicon.png 尺寸过小：${size.width}×${size.height}，至少需要 1024×1024`)
  process.exit(1)
}
if (size.width !== size.height) {
  console.error(`✗ appicon.png 必须是正方形，当前 ${size.width}×${size.height}`)
  process.exit(1)
}

const actual = digest(icon)
const recorded = readRecorded()

if (process.argv.includes('--update')) {
  fs.mkdirSync(path.dirname(RECORD), { recursive: true })
  fs.writeFileSync(
    RECORD,
    [
      '# app/build/appicon.png 的 SHA-256（由 scripts/lint-app-icon.mjs --update 写入）',
      '# 图标是 Wails 的默认图时会与脚本里的默认哈希一致——那说明文件被误删后自动补回了。',
      actual,
      '',
    ].join('\n'),
  )
  console.log(`已登记 appicon.png：${actual.slice(0, 12)}…（${size.width}×${size.height}）`)
  process.exit(0)
}

// Wails 内置默认图标的哈希。文件一旦与它相同，说明我们那张被删掉、
// Wails 用默认图补了回来——这是最难自己发现的一种「构建正常但产物错了」。
const WAILS_DEFAULT_SHA256 = '28332a3b130d1970d208e40b7ab2c84f9ead10199f8c058e08e07fe21fe7ea49'
if (actual === WAILS_DEFAULT_SHA256) {
  console.error(
    '✗ app/build/appicon.png 是 Wails 的默认图标，不是 DownVid 的。\n' +
      '  原因通常是这个文件被删过，Wails 构建时用内置默认图补了回来。\n' +
      '  恢复：git checkout -- app/build/appicon.png',
  )
  process.exit(1)
}

if (!recorded) {
  console.error(
    '✗ 没有登记 appicon.png 的哈希（scripts/data/appicon.sha256）。\n' +
      '  首次使用或刚换过图标：node scripts/lint-app-icon.mjs --update',
  )
  process.exit(1)
}

if (recorded !== actual) {
  console.error(
    `✗ appicon.png 与登记的哈希不一致\n  登记：${recorded.slice(0, 12)}…\n  实际：${actual.slice(0, 12)}…\n` +
      '  如果是**有意**换了图标：node scripts/lint-app-icon.mjs --update\n' +
      '  否则：git checkout -- app/build/appicon.png',
  )
  process.exit(1)
}

console.log(`应用图标校验通过：${size.width}×${size.height}，${actual.slice(0, 12)}…`)
