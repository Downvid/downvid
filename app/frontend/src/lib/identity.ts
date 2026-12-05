/**
 * 视频身份与下载变体键（唯一判据）。
 *
 * ## 为什么需要两层键
 *
 * 「同一个链接」不等于「同一个文件」。同一条视频可以合法地下载很多次：
 *
 *   - 8K 与 114P 是两个文件
 *   - 视频 / 仅音频 / 字幕是三种产物
 *   - 同一条视频选 `en` 字幕和选 `zh-Hans` 字幕也是两个文件
 *
 * 但**同一个视频 + 同一种产物**只能存在一份，否则历史里会出现两条一模一样的
 * 记录，用户也分不清哪条是刚下的。所以判据拆成：
 *
 *   videoId    —— 「这是哪条视频」，跨解析、跨重启稳定
 *   variantKey —— videoId + 模式 + 具体选择（清晰度 / 语言）
 *
 * 判重只看 `variantKey`。旧历史没有这个字段，调用方回退到
 * 「URL + 清晰度 + 模式」的老判据（见 lib/dedupe.ts）。
 *
 * ## 为什么视频 ID 不能直接用 URL
 *
 * 同一个视频在不同入口下 URL 不同：`youtu.be/xxx`、`youtube.com/watch?v=xxx`、
 * 带 `si=` / `utm_*` 追踪参数、抖音短链跳转后的长链……按 URL 判重会把
 * 「同一条视频」当成两条。解析结果里的平台 ID 才是稳定的，URL 只作为兜底。
 */

import type { Mode } from './constants'

/** 追踪参数：同一视频的分享链接几乎都带，比较前必须去掉 */
const TRACKING_PARAMS = [
  'si',
  'feature',
  'utm_source',
  'utm_medium',
  'utm_campaign',
  'utm_term',
  'utm_content',
  'spm_id_from',
  'vd_source',
  'share_source',
  'share_medium',
  'share_plat',
  'share_token',
  'share_session_id',
  'timestamp',
  'is_from_webapp',
  'sender_device',
  'web_id',
]

/**
 * 归一化 URL：只用于「拿不到平台 ID」时的兜底。
 *
 * 保留协议、主机、路径与业务查询参数，去掉追踪参数、hash 与末尾斜杠。
 */
export function normalizeVideoURL(raw: string): string {
  const text = (raw || '').trim()
  if (!text) return ''
  try {
    const url = new URL(text)
    url.hash = ''
    for (const key of TRACKING_PARAMS) url.searchParams.delete(key)
    // 参数顺序不稳定（分享链接与网页地址顺序不同），排序后再比
    url.searchParams.sort()
    const path = url.pathname.replace(/\/+$/, '')
    const query = url.searchParams.toString()
    return `${url.protocol}//${url.host.toLowerCase()}${path}${query ? `?${query}` : ''}`
  } catch {
    return text
  }
}

/**
 * 一条视频的稳定身份。
 *
 * 平台给了 ID 就用 `平台:ID`——它跨 URL 形态、跨重启都不变。
 * 没给（本地文件、未知站点）才退回归一化 URL。
 */
export function videoIdentity(video: {
  id?: string
  platformId?: string
  url?: string
}): string {
  const id = (video.id ?? '').trim()
  if (id) return `${video.platformId || 'site'}:${id}`
  return `url:${normalizeVideoURL(video.url ?? '')}`
}

/** 清晰度标签归一化：大小写与空格不该产生「两个变体」 */
function normalizeQuality(quality: string): string {
  return (quality || '').trim().toLowerCase().replace(/\s+/g, ' ')
}

/**
 * 一个下载变体的键。
 *
 * 模式是键的一部分：同一条视频的「视频 1080P」和「音频 1080P」不是同一份产物。
 * 字幕模式带上选中语言集合（排序后），选的字幕不同就是不同变体。
 *
 * 视频/音频模式用 **format id** 而不是清晰度文案：同一分辨率的 144P 与
 * 144P 60fps 是两个不同的 format，文案可能被改，format id 才是稳定的那份。
 * 拿不到 format id 时才退回清晰度文案。
 */
export function variantKeyOf(
  videoKey: string,
  mode: Mode,
  pick: string,
  subtitleLangs: string[] = [],
): string {
  const base = `${videoKey}|${mode}`
  if (mode === 'subtitle') {
    const langs = [...new Set(subtitleLangs.map((x) => x.trim()).filter(Boolean))].sort()
    return `${base}|${langs.join(',')}`
  }
  return `${base}|${normalizeQuality(pick)}`
}

/**
 * 解析结果 + 当前选择 → 变体键。选择为空时返回空串（不可判重）。
 *
 * @param pick 视频/音频模式传 format id（退回清晰度文案亦可）；字幕模式忽略
 */
export function variantKeyFor(
  video: { id?: string; platformId?: string; url?: string },
  mode: Mode,
  pick: string,
  subtitleLangs: string[] = [],
): string {
  const base = videoIdentity(video)
  if (!base || base === 'url:') return ''
  return variantKeyOf(base, mode, pick, subtitleLangs)
}
