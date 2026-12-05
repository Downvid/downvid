import { describe, expect, it } from 'vitest'
import { clipboardURLInput, extractUrl, isDouyinPageURL } from './url'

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

  it('粘贴只显示链接，不带分享文案或乱码，也不改写签名', () => {
    expect(clipboardURLInput('6.69 :7pm 真想在评论区随便找一个嫁了 🎬\n https://v.douyin.com/3kcpz9TIDEE/ 复制此链接')).toBe(
      'https://v.douyin.com/3kcpz9TIDEE/',
    )
    expect(clipboardURLInput('锟斤拷 https://v.douyin.com/abc/?token=A%2B%2F�打开')).toBe(
      'https://v.douyin.com/abc/?token=A%2B%2F',
    )
    expect(clipboardURLInput(' 这是普通中文，留着编辑 🎬 ')).toBe('这是普通中文，留着编辑 🎬')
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
