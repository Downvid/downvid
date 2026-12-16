/**
 * 更新日志解析与双语选择（前端自解析）。
 *
 * 数据来源是构建时同步进前端的 Markdown（见 `scripts/sync-changelog.mjs`）：
 *   - `zh-CN.md`：中文正文（与根 `CHANGELOG.md` 版本段落一致）
 *   - `en-US.md`：英文正文（新版本翻译；旧版本可缺，按版本回退中文）
 *
 * 语言跟界面的 i18n locale 走：`UpdateDialog` 在 `$derived` 里调用
 * `loadLocalChangelog(getLocale())`，切换语言立即重算。
 *
 * 这里刻意不调用后端：Go/Wails 与 Rust/Tauri 两套外壳都能用同一份逻辑，
 * 也避免了「更新日志解析规则在 Go 与 Rust 各写一遍」的维护成本。
 */
import zhSource from '../changelog/zh-CN.md?raw'
import enSource from '../changelog/en-US.md?raw'
import type { Locale } from './i18n.svelte'

export interface ChangelogSection {
  title: string
  items: string[]
}

export interface ChangelogEntry {
  /** 版本号；Unreleased 段为空串 */
  version: string
  /** 发布日期；Unreleased 段为空 */
  date: string
  unreleased?: boolean
  sections: ChangelogSection[]
  /** 完整 Markdown 正文（含小标题，不含版本标题行） */
  body: string
}

const VERSION_HEADING = /^##\s+\[([^\]]+)\](?:\s*-\s*(\d{4}-\d{2}-\d{2}))?\s*$/
const SECTION_HEADING = /^###\s+(.+?)\s*$/

function parseSections(body: string): ChangelogSection[] {
  if (!body.trim()) return []
  const sections: ChangelogSection[] = []
  let current: ChangelogSection | null = null

  for (const line of body.split('\n')) {
    const heading = SECTION_HEADING.exec(line)
    if (heading) {
      if (current) sections.push(current)
      current = { title: heading[1].trim(), items: [] }
      continue
    }
    if (!current) {
      // 小标题之前的内容（比如一段引言）：放进一个无名分组
      current = { title: '', items: [] }
    }
    if (line.startsWith('- ')) {
      current.items.push(line.slice(2).trim())
      continue
    }
    // 续行（多行条目 / 空行）：接到上一条后面
    if (current.items.length > 0 && line.trim() !== '') {
      current.items[current.items.length - 1] += '\n' + line.trim()
    }
  }
  if (current) sections.push(current)
  return sections
}

/** 解析完整 CHANGELOG；返回顺序与文件一致（最新在前）。 */
export function parseChangelog(raw: string): ChangelogEntry[] {
  const lines = raw.replace(/\r\n/g, '\n').split('\n')
  const entries: ChangelogEntry[] = []
  let current: { version: string; date: string; unreleased: boolean; bodyLines: string[] } | null =
    null

  const flush = (): void => {
    if (!current) return
    const body = current.bodyLines.join('\n').trim()
    const entry: ChangelogEntry = {
      version: current.version,
      date: current.date,
      sections: parseSections(body),
      body,
    }
    if (current.unreleased) entry.unreleased = true
    entries.push(entry)
    current = null
  }

  for (const line of lines) {
    const heading = VERSION_HEADING.exec(line)
    if (heading) {
      flush()
      const version = heading[1]
      const unreleased = version.toLowerCase() === 'unreleased'
      current = {
        version: unreleased ? '' : version,
        date: heading[2] ?? '',
        unreleased,
        bodyLines: [],
      }
      continue
    }
    if (current) current.bodyLines.push(line)
  }
  flush()
  return entries
}

function normalizeVersion(version: string): string {
  return version.trim().replace(/^v/i, '').trim()
}

function versionKey(entry: ChangelogEntry): string {
  return entry.unreleased ? '__unreleased__' : normalizeVersion(entry.version)
}

/**
 * 把主语言与回退语言合并：主语言有同版本就用主语言，没有就回退。
 * 版本顺序以回退语言（中文，最完整）为准；同一版本只保留首次出现。
 */
export function mergeChangelog(
  primary: ChangelogEntry[],
  fallback: ChangelogEntry[],
): ChangelogEntry[] {
  const translated = new Map<string, ChangelogEntry>()
  for (const entry of primary) {
    const key = versionKey(entry)
    if (!translated.has(key)) translated.set(key, entry)
  }

  const out: ChangelogEntry[] = []
  const seen = new Set<string>()
  for (const entry of fallback) {
    const key = versionKey(entry)
    if (seen.has(key)) continue
    seen.add(key)
    out.push(translated.get(key) ?? entry)
  }
  for (const entry of primary) {
    const key = versionKey(entry)
    if (seen.has(key)) continue
    seen.add(key)
    out.push(entry)
  }
  return out
}

/** 按界面语言取内嵌更新日志；英文缺翻译的版本自动回退中文。 */
export function loadLocalChangelog(locale: Locale): ChangelogEntry[] {
  const zh = parseChangelog(zhSource)
  if (locale === 'zh-CN') return zh
  return mergeChangelog(parseChangelog(enSource), zh)
}

/** 按版本号查找条目（忽略大小写与 `v` 前缀，不命中 Unreleased）。 */
export function findChangelogEntry(
  entries: ChangelogEntry[],
  version: string,
): ChangelogEntry | undefined {
  const want = normalizeVersion(version)
  if (!want) return undefined
  return entries.find(
    (entry) => !entry.unreleased && normalizeVersion(entry.version) === want,
  )
}

interface NumericVersion {
  nums: number[]
  pre: string
}

function parseNumericVersion(version: string): NumericVersion | null {
  const clean = normalizeVersion(version)
  if (!clean) return null
  const dash = clean.indexOf('-')
  const main = dash === -1 ? clean : clean.slice(0, dash)
  const pre = dash === -1 ? '' : clean.slice(dash + 1)
  const parts = main.split('.')
  const nums: number[] = []
  for (const part of parts) {
    if (!/^\d+$/.test(part)) return null
    nums.push(Number(part))
  }
  return { nums, pre }
}

/** 数值段 + 预发布比较，返回 -1 / 0 / 1；与 Go 侧 `CompareVersions` 对齐。 */
export function compareVersions(a: string, b: string): number {
  const pa = parseNumericVersion(a)
  const pb = parseNumericVersion(b)
  if (!pa || !pb) return a < b ? -1 : a > b ? 1 : 0

  const len = Math.max(pa.nums.length, pb.nums.length)
  for (let index = 0; index < len; index++) {
    const x = pa.nums[index] ?? 0
    const y = pb.nums[index] ?? 0
    if (x !== y) return x < y ? -1 : 1
  }
  if (!pa.pre && !pb.pre) return 0
  if (!pa.pre) return 1
  if (!pb.pre) return -1
  return pa.pre < pb.pre ? -1 : pa.pre > pb.pre ? 1 : 0
}

/** 历史版本列表：跳过 Unreleased 与非数字版本，按版本从新到旧排序。 */
export function changelogHistory(entries: ChangelogEntry[]): ChangelogEntry[] {
  return entries
    .filter((entry) => !entry.unreleased && entry.version !== '' && parseNumericVersion(entry.version))
    .slice()
    .sort((a, b) => compareVersions(b.version, a.version))
}
