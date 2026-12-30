import { describe, it, expect } from 'vitest'
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

/**
 * Release 正文的模板契约。
 *
 * 正文只保留四块：更新内容、Change Logo、每个产物一枚徽章、按架构的下载表。
 * 其它内容（平台说明、依赖说明、交流群、镜像入口）一律不要——镜像由应用内
 * 提供，页面上的重复说明只会变成噪音。
 */
const SCRIPT = path.resolve(import.meta.dirname, '../scripts/gen-release-notes.mjs')

// 2.0 换框架后的产物形态：名字不带 Wails 前缀，只出现在手动下载的格式
const ARTIFACTS = [
  'DownVid-mac-universal-1.9.0.dmg',
  'DownVid-windows-x64-1.9.0.zip',
  'DownVid-linux-x64-1.9.0.deb',
  'DownVid-linux-x64-1.9.0.tar.gz',
]

const BASE = {
  github: 'https://github.com/Downvid/downvid/releases/download/v1.9.0',
}

function render(artifacts: string[], ...args: string[]) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-notes-'))
  try {
    for (const name of artifacts) fs.writeFileSync(path.join(dir, name), 'x')
    return execFileSync(process.execPath, [SCRIPT, dir, '1.9.0', ...args], { encoding: 'utf8' })
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
}

/** 正文里的徽章数量（每个产物一个；同一行可能有多个，按出现次数算） */
const badgeCount = (body: string) => (body.match(/img\.shields\.io/g) ?? []).length

describe('gen-release-notes 模板', () => {
  it('只有更新内容、Change Logo、徽章与下载表', () => {
    const body = render(ARTIFACTS)
    const headings = body.match(/^## .+$/gm) ?? []
    expect(headings).toEqual(['## 📝 更新内容 / What\'s Changed', '## 🎨 Change Logo'])

    // 徽章：4 个产物正好 4 枚，且排在下载表之前
    expect(badgeCount(body)).toBe(4)
    expect(body.indexOf('img.shields.io')).toBeLessThan(body.indexOf('| 系统 / OS |'))

    // 下载表按「系统 / 架构 / 下载」三列，每个产物在表里出现一次
    expect(body).toContain('| 系统 / OS | 架构 / Architecture | 下载 / Download |')
    for (const name of ARTIFACTS) {
      expect(body.split(name).length - 1, name).toBe(2) // 徽章 + 表格
    }
  })

  it('不再包含平台说明、依赖说明、交流群与页脚', () => {
    const body = render(ARTIFACTS)
    for (const noise of [
      'Platform Notes',
      '运行依赖',
      '自动更新',
      '交流群',
      'qq.com',
      'Troubleshooting',
      '完整历史见',
      '直接下载 / Direct Downloads',
      'No package in this release',
    ]) {
      expect(body, noise).not.toContain(noise)
    }
  })

  it('正文只链接 GitHub', () => {
    const body = render(ARTIFACTS)
    expect(body).toContain(BASE.github)
    expect(body).not.toContain('cnb.cool')
  })

  it('缺产物时表格只列实际存在的包，不捏造下载项', () => {
    const body = render([
      'DownVid-mac-universal-1.9.0.dmg',
      'DownVid-windows-x64-1.9.0.zip',
      'DownVid-linux-x64-1.9.0.deb.sha256',
      'DownVid-windows-x64-1.8.9.zip',
    ])
    expect(badgeCount(body)).toBe(2)
    expect(body).not.toContain('.sha256')
    expect(body).not.toContain('1.8.9')
    // macOS 只有 DMG 时，ZIP 不应出现
    const macRow = body.split('\n').find((line) => line.startsWith('| 🍎')) ?? ''
    expect(macRow).toContain('[DMG]')
    expect(macRow).not.toContain('[ZIP]')
  })

  it('不带 Wails 前缀的新名能解析；新旧并存时优先新名', () => {
    const body = render([
      'DownVid-mac-universal-1.9.0.dmg',
      'DownVid-Wails-mac-universal-1.9.0.dmg',
    ])
    expect(badgeCount(body)).toBe(1)
    expect(body.split('DownVid-mac-universal-1.9.0.dmg').length - 1).toBe(2)
    expect(body).not.toContain('DownVid-Wails-')
  })

  it('完全没有产物时不输出下载表体（不给空表）', () => {
    const body = render([])
    expect(badgeCount(body)).toBe(0)
    expect(body).not.toContain('/releases/download/')
    expect(body).not.toMatch(/\| 🍎/)
  })

  it('同时提供中英 CHANGELOG 时输出双语段，中文在前', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-cl-'))
    const zh = path.join(dir, 'CHANGELOG.md')
    const en = path.join(dir, 'CHANGELOG.en.md')
    fs.writeFileSync(zh, '## [1.9.0] - 2026-01-01\n\n- 中文条目\n')
    fs.writeFileSync(en, '## [1.9.0] - 2026-01-01\n\n- English item\n')
    try {
      const body = render(ARTIFACTS, zh, en)
      const headings = body.match(/^## .+$/gm) ?? []
      expect(headings).toEqual([
        "## 📝 更新内容 / What's Changed",
        '## 📝 Release Notes (English)',
        '## 🎨 Change Logo',
      ])
      expect(body).toContain('中文条目')
      expect(body).toContain('English item')
      expect(body.indexOf('中文条目')).toBeLessThan(body.indexOf('English item'))
    } finally {
      fs.rmSync(dir, { recursive: true, force: true })
    }
  })

  it('更新内容取自 CHANGELOG 对应版本', () => {
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-cl-'))
    const changelog = path.join(dir, 'CHANGELOG.md')
    fs.writeFileSync(
      changelog,
      ['# Changelog', '', '## [1.9.0] - 2026-01-01', '', '- 修好了某个东西', '', '## [1.8.0]', '- 旧版本'].join('\n'),
    )
    try {
      const body = execFileSync(
        process.execPath,
        [SCRIPT, fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-arts-')), '1.9.0', changelog],
        { encoding: 'utf8' },
      )
      expect(body).toContain('修好了某个东西')
      expect(body).not.toContain('旧版本')
    } finally {
      fs.rmSync(dir, { recursive: true, force: true })
    }
  })
})
