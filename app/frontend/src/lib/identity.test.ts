import { describe, it, expect } from 'vitest'
import { normalizeVideoURL, variantKeyFor, variantKeyOf, videoIdentity } from './identity'

/**
 * 视频身份与变体键。
 *
 * 这里钉住的是**判重的边界**：哪些「看起来不同」其实是同一份，
 * 哪些「看起来相同」其实是两份。每一条都对应一种真实分享链接形态。
 */

describe('normalizeVideoURL', () => {
  it('去掉追踪参数与 hash', () => {
    expect(
      normalizeVideoURL('https://youtu.be/abc?si=TRACK#t=10'),
    ).toBe('https://youtu.be/abc')
  })

  it('业务参数保留，且顺序不影响结果', () => {
    const a = normalizeVideoURL('https://www.youtube.com/watch?v=abc&list=L1&utm_source=x')
    const b = normalizeVideoURL('https://www.youtube.com/watch?list=L1&v=abc')
    expect(a).toBe(b)
  })

  it('主机大小写与末尾斜杠归一', () => {
    expect(normalizeVideoURL('https://WWW.Bilibili.com/video/BV1xx/')).toBe(
      'https://www.bilibili.com/video/BV1xx',
    )
  })

  it('非法 URL 原样返回（不能把空串当成「同一视频」）', () => {
    expect(normalizeVideoURL('not a url')).toBe('not a url')
    expect(normalizeVideoURL('')).toBe('')
  })
})

describe('videoIdentity', () => {
  it('平台给了 ID 就用 ID，URL 形态不同也相等', () => {
    const short = videoIdentity({ id: 'BV1xx', platformId: 'bilibili' as const, url: 'https://b23.tv/abc' })
    const full = videoIdentity({
      id: 'BV1xx',
      platformId: 'bilibili' as const,
      url: 'https://www.bilibili.com/video/BV1xx?spm_id_from=333',
    })
    expect(short).toBe(full)
    expect(short).toBe('bilibili:BV1xx')
  })

  it('没有 ID 时退回归一化 URL，并带 url: 前缀', () => {
    expect(videoIdentity({ platformId: 'other' as const, url: 'https://x.test/a/?si=1' })).toBe(
      'url:https://x.test/a',
    )
  })

  it('完全没有信息时返回空 url 身份（调用方据此放弃判重）', () => {
    expect(videoIdentity({})).toBe('url:')
  })
})

describe('variantKeyOf / variantKeyFor', () => {
  const video = {
    id: 'BV1xx',
    platformId: 'bilibili' as const,
    url: 'https://www.bilibili.com/video/BV1xx',
  }
  const base = 'bilibili:BV1xx'

  it('同视频 + 同模式 + 同清晰度 → 同键', () => {
    expect(variantKeyFor(video, 'video', '1080P')).toBe(variantKeyFor(video, 'video', ' 1080p '))
  })

  it('同视频不同清晰度 → 不同键（8K 与 114P 本来是两个文件）', () => {
    expect(variantKeyFor(video, 'video', '8K')).not.toBe(variantKeyFor(video, 'video', '114P'))
  })

  it('同视频同清晰度但模式不同 → 不同键', () => {
    expect(variantKeyFor(video, 'video', '1080P')).not.toBe(variantKeyFor(video, 'audio', '1080P'))
  })

  it('字幕：选中语言集合不同 → 不同键；顺序不同 → 同键', () => {
    const en = variantKeyFor(video, 'subtitle', '', ['en'])
    const zhEn = variantKeyFor(video, 'subtitle', '', ['en', 'zh-Hans'])
    const enZh = variantKeyFor(video, 'subtitle', '', ['zh-Hans', 'en'])
    expect(zhEn).toBe(enZh)
    expect(zhEn).not.toBe(en)
  })

  it('字幕：同一组语言的重复项不影响结果', () => {
    expect(variantKeyFor(video, 'subtitle', '', ['en', 'en'])).toBe(
      variantKeyFor(video, 'subtitle', '', ['en']),
    )
  })

  it('空视频身份 → 空键（不可判重）', () => {
    expect(variantKeyFor({}, 'video', '1080P')).toBe('')
  })

  it('键里包含模式，便于诊断', () => {
    expect(variantKeyOf(base, 'video', '1080P')).toBe('bilibili:BV1xx|video|1080p')
  })
})
