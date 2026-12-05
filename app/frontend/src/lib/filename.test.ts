import { describe, it, expect } from 'vitest'
import { applyQualityDisambiguation, audioQualityTag, qualityTag } from './filename'

/**
 * 文件名模板的清晰度消歧。
 *
 * 两个真实故障驱动了这组用例：
 *   1. 同一视频下过 1080P 后再下 4K，文件名相同 → yt-dlp 跳过并报成功，
 *      用户拿到的是旧文件。
 *   2. 纯音频/直链没有 height，`%(height)s` 渲染成 `NA` →
 *      产物名成了 `标题 [NAp].mp4`。
 */

describe('applyQualityDisambiguation', () => {
  it('默认模板 + 有高度 → 在扩展名前插入 [1080p]', () => {
    expect(applyQualityDisambiguation('%(title)s.%(ext)s', 1080)).toBe(
      '%(title)s [1080p].%(ext)s',
    )
  })

  it('没有高度 → 原样返回（否则会得到 [NAp]）', () => {
    const tpl = '%(title)s.%(ext)s'
    expect(applyQualityDisambiguation(tpl, undefined)).toBe(tpl)
    expect(applyQualityDisambiguation(tpl, 0)).toBe(tpl)
    expect(applyQualityDisambiguation(tpl, NaN)).toBe(tpl)
  })

  it('模板已含清晰度字段 → 尊重用户写法，不追加', () => {
    for (const tpl of [
      '%(title)s-%(height)sp.%(ext)s',
      '%(title)s-%(resolution)s.%(ext)s',
      '%(title)s-%(format_id)s.%(ext)s',
    ]) {
      expect(applyQualityDisambiguation(tpl, 1080)).toBe(tpl)
    }
  })

  it('模板没写扩展名 → 后缀加在末尾（与后端补 .%(ext)s 的规则一致）', () => {
    expect(applyQualityDisambiguation('%(title)s', 720)).toBe('%(title)s [720p]')
  })

  it('空模板退回默认值再加后缀', () => {
    expect(applyQualityDisambiguation('', 480)).toBe('%(title)s [480p].%(ext)s')
    expect(applyQualityDisambiguation('   ', 480)).toBe('%(title)s [480p].%(ext)s')
  })

  it('高度取整（29.97fps 那类浮点不该漏进文件名）', () => {
    expect(applyQualityDisambiguation('%(title)s.%(ext)s', 1079.6)).toBe(
      '%(title)s [1080p].%(ext)s',
    )
  })

  it('不同清晰度算出不同文件名——这是本函数存在的唯一理由', () => {
    const tpl = '%(title)s.%(ext)s'
    expect(applyQualityDisambiguation(tpl, 1080)).not.toBe(
      applyQualityDisambiguation(tpl, 2160),
    )
  })
})

/**
 * 同分辨率多格式的消歧。
 *
 * 真实故障：同一视频的第 1 档是 `144P`，第 2 档是 `144P 60fps`。旧实现只写
 * `[144p]`，两次下载算出**同一个文件名**；yt-dlp 带 `--continue`，看到文件已存在
 * 就报成功退出——用户看到「下载完成」，下载目录里只有一份。
 */
describe('qualityTag', () => {
  it('该分辨率只有一档 → 只带高度', () => {
    const formats = [{ height: 1080, fps: 60 }, { height: 720, fps: 30 }]
    expect(qualityTag({ height: 1080, fps: 60 }, formats)).toBe('1080p')
  })

  it('同分辨率有不同帧率 → 带上帧率', () => {
    const formats = [
      { height: 144, fps: 30 },
      { height: 144, fps: 60 },
    ]
    expect(qualityTag({ height: 144, fps: 30 }, formats)).toBe('144p30')
    expect(qualityTag({ height: 144, fps: 60 }, formats)).toBe('144p60')
    // 两档必须真的不同，否则等于没修
    expect(qualityTag({ height: 144, fps: 30 }, formats)).not.toBe(
      qualityTag({ height: 144, fps: 60 }, formats),
    )
  })

  it('同分辨率同帧率仍有多档（编码不同）→ 追加 format id', () => {
    const formats = [
      { height: 1080, fps: 60 },
      { height: 1080, fps: 60 },
    ]
    expect(qualityTag({ height: 1080, fps: 60, formatId: '137' }, formats)).toBe('1080p60-137')
    expect(qualityTag({ height: 1080, fps: 60, formatId: '399' }, formats)).toBe('1080p60-399')
  })

  it('没有高度 → 空标签（不能让文件名出现 [NAp]）', () => {
    expect(qualityTag({})).toBe('')
    expect(qualityTag({ height: 0 })).toBe('')
    expect(qualityTag({ height: NaN })).toBe('')
  })

  it('浮点帧率不入文件名（60.0000000001 那类）', () => {
    const formats = [
      { height: 720, fps: 30 },
      { height: 720, fps: 59.94 },
    ]
    expect(qualityTag({ height: 720, fps: 59.94 }, formats)).toBe('720p60')
  })
})

describe('audioQualityTag', () => {
  it('同码率多档 → 带 format id；单档只带码率', () => {
    expect(audioQualityTag({ kbps: 128 }, [{ kbps: 128 }])).toBe('128kbps')
    expect(audioQualityTag({ kbps: 128, formatId: '251' }, [{ kbps: 128 }, { kbps: 128 }])).toBe(
      '128kbps-251',
    )
  })

  it('码率未知 → 空标签', () => {
    expect(audioQualityTag({})).toBe('')
    expect(audioQualityTag({ kbps: 0 })).toBe('')
  })
})

describe('applyQualityDisambiguation + 标签', () => {
  it('带帧率的标签完整进文件名', () => {
    expect(applyQualityDisambiguation('%(title)s.%(ext)s', '144p60')).toBe(
      '%(title)s [144p60].%(ext)s',
    )
  })

  it('空标签 → 不加后缀（纯音频/本地文件）', () => {
    expect(applyQualityDisambiguation('%(title)s.%(ext)s', '')).toBe('%(title)s.%(ext)s')
  })
})
