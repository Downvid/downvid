import { describe, it, expect } from 'vitest'
import { createTauriBindings, formatReleaseDate } from './backend'

describe('createTauriBindings', () => {
  it('把解析参数交给 Rust 的 parse 命令', async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = []
    const b = createTauriBindings(async <T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
      calls.push({ cmd, args })
      return {} as T
    })
    await b.Parse('https://example.com/v', 'http://127.0.0.1:7890')
    expect(calls[0]).toEqual({
      cmd: 'parse',
      args: { url: 'https://example.com/v', proxy: 'http://127.0.0.1:7890' },
    })
  })

  it('设置补丁按 JSON 字符串传给 update_settings', async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = []
    const b = createTauriBindings(async <T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
      calls.push({ cmd, args })
      return { ok: true } as T
    })
    await b.UpdateSettings('{"downloadDir":"/tmp"}')
    expect(calls[0]).toEqual({
      cmd: 'update_settings',
      args: { patchJson: '{"downloadDir":"/tmp"}' },
    })
  })

  it('磁盘空间为空时先取默认下载目录', async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = []
    const b = createTauriBindings(async <T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
      calls.push({ cmd, args })
      if (cmd === 'get_default_download_dir') return '/Users/me/Downloads' as T
      return { free: 1024, total: 2048 } as T
    })
    const res = await b.GetDiskSpace('')
    expect(res).toEqual({ free: 1024, total: 2048 })
    expect(calls.map((c) => c.cmd)).toEqual(['get_default_download_dir', 'get_disk_space'])
    expect(calls[1].args).toEqual({ dir: '/Users/me/Downloads' })
  })

  it('把扁平更新结果转成前端 CheckUpdate 形状', async () => {
    const b = createTauriBindings(async <T = unknown>(): Promise<T> => ({
      currentVersion: '1.9.0',
      latestVersion: '2.0.0',
      releaseNotes: '新功能',
      releaseDate: '2026-01-01',
      hasUpdate: true,
      manualOnly: false,
      incomplete: false,
    }) as T)
    const res = await b.CheckUpdate('github')
    expect(res).toMatchObject({
      release: { version: '2.0.0', releaseNotes: '新功能', releaseDate: '2026-01-01' },
      version: '1.9.0',
      hasUpdate: true,
      manualOnly: false,
    })
  })

  it('代理测试调用 Rust 的 test_proxy', async () => {
    const calls: Array<{ cmd: string; args?: Record<string, unknown> }> = []
    const b = createTauriBindings(async <T = unknown>(cmd: string, args?: Record<string, unknown>): Promise<T> => {
      calls.push({ cmd, args })
      return { ok: true, latencyMs: 12 } as T
    })
    const res = await b.TestProxy('http://127.0.0.1:7890')
    expect(res).toEqual({ ok: true, latencyMs: 12 })
    expect(calls[0]).toEqual({
      cmd: 'test_proxy',
      args: { proxy: 'http://127.0.0.1:7890' },
    })
  })
})

describe('formatReleaseDate', () => {
  it('把 ISO 发布时间显示成日期', () => {
    expect(formatReleaseDate('2026-12-08T02:50:12.080Z')).toBe('2026-12-08')
    expect(formatReleaseDate('2026-12-08')).toBe('2026-12-08')
    expect(formatReleaseDate('')).toBe('')
  })
})
