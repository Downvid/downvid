#!/usr/bin/env node
/**
 * 产物名规则对拍：Rust 与发布脚本必须给出同一答案。
 *
 * 现在同一套规则有两份实现：
 *
 *   scripts/lib/update-manifest.mjs   生成清单时用（权威）
 *   crates/downvid-core               Rust 客户端用
 *
 * v1 客户端把旧规则（wmlAssetRules）编译在体内、已发布改不了；那份 Go 实现已随
 * 2.0 清理删除，不再在仓库里，所以这里只对拍 JS 与 Rust 两份。产物名仍须兼容 v1。
 *
 * 两份实现对同一个产物名给出不同答案时，表现是「检查到更新但下不下来」或
 * 「有两个可安装包、选错了一个」。这类错不会在编译期暴露，也不会在只测自己
 * 那一份的单元测试里暴露 —— 只有对拍能发现。
 *
 * 用法：node scripts/crosscheck-update-rules.mjs
 */

import { execFileSync } from 'node:child_process'
import path from 'node:path'

import { classifyAsset } from './lib/update-manifest.mjs'

const ROOT = path.resolve(import.meta.dirname, '..')

// 覆盖：两套命名、三个平台、可安装与仅发现两种形态、以及几个必须被拒绝的名字。
const NAMES = [
  'DownVid-Wails-mac-universal-1.14.1.zip',
  'DownVid-Wails-mac-universal-1.14.1.dmg',
  'DownVid-Wails-windows-x64-1.14.1-installer.exe',
  'DownVid-Wails-windows-x64-1.14.1.zip',
  'DownVid-Wails-linux-x64-1.14.1.tar.gz',
  'DownVid-Wails-linux-x64-1.14.1.deb',
  'DownVid-Wails-linux-x64-1.14.1.AppImage',
  'DownVid-Wails-linux-x64-1.14.1.rpm',
  'DownVid-Wails-linux-arm64-1.14.1.AppImage',
  'DownVid-Wails-linux-arm64-1.14.1.rpm',
  'DownVid-mac-universal-2.0.0.zip',
  'DownVid-mac-universal-2.0.0.dmg',
  'DownVid-mac-arm64-2.0.0.zip',
  'DownVid-windows-x64-2.0.0-installer.exe',
  'DownVid-windows-x64-2.0.0.zip',
  'DownVid-linux-x64-2.0.0.AppImage',
  'DownVid-linux-x64-2.0.0.tar.gz',
  'DownVid-linux-x64-2.0.0.deb',
  'DownVid-linux-arm64-2.0.0.tar.gz',
  'DownVid-linux-arm64-2.0.0.AppImage',
  'DownVid-linux-arm64-2.0.0.rpm',
  'DownVid-Setup-1.7.3.exe',
  'DownVid-Portable-1.7.3.exe',
  'checksums.txt',
  'DownVid-mac-universal-2.0.0',
  'DownVid-mac-universal-x.zip',
]

/** 按 JS 的规则算出期望值；与 classifyAsset + 各平台的安装形态一致。 */
function expected(name) {
  const meta = classifyAsset(name)
  if (!meta) return '- - - -'
  const kind = (platform) => {
    const ext = meta.format
    const installer = name.toLowerCase().includes('-installer.exe')
    if (platform === 'darwin') return ext === 'zip' ? 'Zip' : '-'
    if (platform === 'windows') return ext === 'exe' && installer ? 'Nsis' : '-'
    if (platform === 'linux') return ext === 'raw' && name.toLowerCase().endsWith('.appimage')
      ? 'AppImage'
      : '-'
    return '-'
  }
  const format = meta.format === '' ? '-' : meta.format
  return `${meta.os} ${meta.arch} ${format} ${kind('darwin')}/${kind('windows')}/${kind('linux')}`
}

function rustOutput() {
  const out = execFileSync(
    'cargo',
    ['run', '-q', '-p', 'downvid-core', '--example', 'classify'],
    { cwd: ROOT, input: NAMES.join('\n'), encoding: 'utf8' },
  )
  const rows = new Map()
  for (const line of out.split('\n')) {
    if (!line.trim()) continue
    const [name, ...rest] = line.split('\t')
    rows.set(name, rest.join(' '))
  }
  return rows
}

const rows = rustOutput()
const problems = []
for (const name of NAMES) {
  const want = expected(name)
  const got = rows.get(name)
  if (got === undefined) {
    problems.push(`${name}：Rust 没有输出（脚本的输出格式可能被改了）`)
    continue
  }
  if (got !== want) {
    problems.push(`${name}\n    期望 ${want}\n    Rust ${got}`)
  }
}

if (problems.length > 0) {
  console.error('产物名规则对拍失败：')
  for (const p of problems) console.error(`  ✗ ${p}`)
  console.error(
    '\nRust 与 scripts/lib/update-manifest.mjs 必须给出同一答案；' +
      '改规则时两边一起改（v1 客户端的 Go 实现已随 2.0 清理删除，不在仓库中）。',
  )
  process.exit(1)
}

console.log(`产物名规则对拍通过：${NAMES.length} 个名字，Rust 与发布脚本一致。`)
