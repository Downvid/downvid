import { describe, it, expect } from 'vitest'
import {
  changelogHistory,
  compareVersions,
  findChangelogEntry,
  loadLocalChangelog,
  mergeChangelog,
  parseChangelog,
} from './changelog'

const fixture = `# Changelog

文件头不属于任何版本。

## [Unreleased]

### 文档

- 新增架构治理文档
- 第二件事

## [1.4.0] - 2026-10-16

### 修复

- 修掉一个 bug
  它跨了两行
- 另一条

### 性能

- 解析从 11.1 秒降到 2.1 秒

## [1.3.9] - 2026-10-14

### 修复

- 旧版本的一条修复

## [1.3.10] - 2026-10-15

### 修复

- 版本号要按数字比，不能按字符串比
`

describe('parseChangelog', () => {
  it('按 ## [版本] 切分并忽略文件头', () => {
    const entries = parseChangelog(fixture)
    expect(entries).toHaveLength(4)
    expect(entries[0].unreleased).toBe(true)
    expect(entries[0].version).toBe('')
    expect(entries[1].version).toBe('1.4.0')
    expect(entries[1].date).toBe('2026-10-16')
    for (const entry of entries) expect(entry.body).not.toContain('# Changelog')
  })

  it('解析 ### 小标题、跨行条目并保留正文', () => {
    const v140 = parseChangelog(fixture)[1]
    expect(v140.sections.map((s) => s.title)).toEqual(['修复', '性能'])
    expect(v140.sections[0].items).toHaveLength(2)
    expect(v140.sections[0].items[0]).toContain('跨了两行')
    expect(v140.body).toContain('### 修复')
  })

  it('没有版本段落时返回空数组', () => {
    expect(parseChangelog('# Changelog\n\n没有版本')).toEqual([])
  })
})

describe('版本查找与排序', () => {
  it('Find 忽略 v 前缀、大小写与 Unreleased', () => {
    const entries = parseChangelog(fixture)
    for (const query of ['1.4.0', 'v1.4.0', ' v1.4.0 ']) {
      expect(findChangelogEntry(entries, query)?.version).toBe('1.4.0')
    }
    expect(findChangelogEntry(entries, '9.9.9')).toBeUndefined()
    expect(findChangelogEntry(entries, 'Unreleased')).toBeUndefined()
  })

  it('版本号按数字比较，预发布低于正式版', () => {
    expect(compareVersions('1.4.0', '1.4.0')).toBe(0)
    expect(compareVersions('1.4.0', '1.3.9')).toBe(1)
    expect(compareVersions('1.3.10', '1.3.9')).toBe(1)
    expect(compareVersions('1.10.0', '1.9.0')).toBe(1)
    expect(compareVersions('1.4.0-rc1', '1.4.0')).toBe(-1)
    expect(compareVersions('v1.4.0', '1.4.0')).toBe(0)
  })

  it('历史列表从新到旧且不含 Unreleased', () => {
    const history = changelogHistory(parseChangelog(fixture))
    expect(history.map((e) => e.version)).toEqual(['1.4.0', '1.3.10', '1.3.9'])
  })
})

describe('双语合并', () => {
  const zh = parseChangelog(`## [1.4.0] - 2026-01-02

### 修复

- 中文条目

## [1.3.0] - 2026-01-01

### 修复

- 未翻译条目
`)
  const en = parseChangelog(`## [1.4.0] - 2026-01-02

### Fixed

- English item
`)

  it('英文有同版本时用英文，缺失版本回退中文', () => {
    const merged = mergeChangelog(en, zh)
    expect(merged.map((e) => e.version)).toEqual(['1.4.0', '1.3.0'])
    expect(merged[0].sections[0].title).toBe('Fixed')
    expect(merged[0].sections[0].items).toEqual(['English item'])
    expect(merged[1].sections[0].items).toEqual(['未翻译条目'])
  })

  it('重复版本只保留首次出现（兼容历史遗留的重复 Unreleased）', () => {
    const duplicate = parseChangelog(`## [Unreleased]

- 第一次

## [Unreleased]

- 第二次
`)
    const merged = mergeChangelog(en, duplicate)
    expect(merged.filter((e) => e.unreleased)).toHaveLength(1)
    expect(merged[0].sections[0].items).toEqual(['第一次'])
  })

  it('内嵌文件按 locale 选择并可回退旧版本', () => {
    const zhEntries = loadLocalChangelog('zh-CN')
    const enEntries = loadLocalChangelog('en-US')
    expect(zhEntries.length).toBeGreaterThan(0)

    const zhLatest = findChangelogEntry(zhEntries, '1.15.0')
    const enLatest = findChangelogEntry(enEntries, '1.15.0')
    expect(zhLatest?.sections.find((s) => s.title === '修复')).toBeDefined()
    const fixed = enLatest?.sections.find((s) => s.title === 'Fixed')
    expect(fixed).toBeDefined()
    const changed = enLatest?.sections.find((s) => s.title === 'Changed')
    expect(changed?.items.join('\n')).toContain('GitHub API')

    // 旧版本暂无英文翻译时应回退中文
    const oldZh = findChangelogEntry(zhEntries, '1.13.0')
    const oldEn = findChangelogEntry(enEntries, '1.13.0')
    expect(oldZh).toBeDefined()
    expect(oldEn).toEqual(oldZh)
  })
})
