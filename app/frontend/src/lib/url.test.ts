import { describe, expect, it } from 'vitest'
import { extractUrl, isDouyinPageURL } from './url'

describe('抖音链接', () => {
  it('从分享文案提取完整短链，不裁掉斜杠或查询参数', () => {
    expect(extractUrl('复制打开抖音 https://v.douyin.com/Abc_12/?s=foo%2Fbar&x=2，看看视频')).toBe(
      'https://v.douyin.com/Abc_12/?s=foo%2Fbar&x=2',
    )
    expect(extractUrl('抖音 http://v.douyin.com/test/ 一起来看')).toBe('http://v.douyin.com/test/')
  })

  it('视频文件地址保留签名查询串', () => {
    expect(extractUrl('https://v.douyinvod.com/video/tos/cn/obj?sig=A%2Bb%2FC&expires=123')).toBe(
      'https://v.douyinvod.com/video/tos/cn/obj?sig=A%2Bb%2FC&expires=123',
    )
  })

  it('浏览器回退不匹配伪装域名、普通直链和非 HTTP 网址', () => {
    expect(isDouyinPageURL('https://www.douyin.com/video/123')).toBe(true)
    expect(isDouyinPageURL('https://www.iesdouyin.com/share/video/123')).toBe(true)
    expect(isDouyinPageURL('https://douyin.com.example.org/video/123')).toBe(false)
    expect(isDouyinPageURL('https://douyin.com@example.org/video/123')).toBe(false)
    expect(isDouyinPageURL('https://v.douyinvod.com/clip.mp4')).toBe(false)
    expect(isDouyinPageURL('ftp://douyin.com/video/123')).toBe(false)
  })
})
