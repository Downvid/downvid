/**
 * 文件名模板的「清晰度消歧」。
 *
 * ## 要解决的问题
 *
 * 默认模板是 `%(title)s.%(ext)s`，同一个视频的 1080P 与 4K 会算出**同一个文件名**。
 * 先下 1080P 再下 4K 时，yt-dlp 发现文件已存在就跳过并报成功——用户以为
 * 拿到了 4K，实际还是原来那个文件。所以模板里必须带清晰度。
 *
 * ## 为什么要由**前端**决定加不加
 *
 * 后端不知道用户此刻选的是哪个格式的分辨率，只能瞎补。而纯音频、直链、
 * 本地文件这些格式**根本没有 height**，`%(height)s` 会渲染成 `NA`
 * ——产物名变成 `标题 [NAp].mp4`（真机 e2e 里就出现过）。
 *
 * 前端在选格式时就知道 height，所以：
 *   - 有 height → 追加 `[1080p]`
 *   - 没有 height → 不追加（同一个视频的音频/视频本来就是不同扩展名，
 *     不会互相覆盖）
 *
 * ## 已经带了清晰度字段的模板不处理
 *
 * 用户写 `%(title)s-%(id)s.%(ext)s` 时是有意为之，擅自追加会改乱他的命名。
 */

/** 模板里已有的清晰度占位符（写了任意一个就不再追加） */
const HAS_QUALITY_FIELD = /%\((?:height|resolution|format_id|format|quality)\)/

/** 扩展名占位符：后缀要插在它**前面**，否则会变成 `标题.mp4 [1080p]` */
const EXT_TOKEN = '.%(ext)s'

/**
 * 可以参与「后缀要不要带帧率 / 格式号」判断的格式。
 *
 * 只要求有分辨率与帧率：调用方传 `video.formats` 即可。**必须传全集**，
 * 否则「同分辨率只有一档」与「同分辨率有两档」算出来的后缀不同，
 * 同一个视频先后下两次会得到两个文件名。
 */
export interface QualityCandidate {
  height?: number
  fps?: number
}

/**
 * 同一分辨率是否还有别的格式会算出同样的标签。
 *
 * `siblings` 必须**包含当前格式**（调用方传 `video.formats` 整份），
 * 所以「只有一档」对应的是同分辨率条目数 == 1，而不是「除了自己还有没有别人」。
 */
function collides(
  pick: { height: number; fps?: number },
  siblings: readonly QualityCandidate[] | undefined,
  compareFps: boolean,
): boolean {
  const sameHeight = (siblings ?? []).filter((f) => f.height === pick.height)
  if (sameHeight.length <= 1) return false
  if (!compareFps) return true
  return sameHeight.filter((f) => Math.round(f.fps ?? 0) === Math.round(pick.fps ?? 0)).length > 1
}

/**
 * 算出这次下载要追加的清晰度标签（不含方括号）。
 *
 * 为什么不能只写 `[144p]`：同一个分辨率常常有多个格式——144P 与 144P 60fps、
 * 同分辨率不同编码（AVC / HEVC / AV1）。只带高度时它们的**文件名完全相同**，
 * yt-dlp 配合 `--continue` 会认为「已经下过了」，直接报成功退出：
 * 用户看到「下载完成」，目录里却只有第一次那份文件。
 *
 * 规则（逐级加细节，直到能区分）：
 *   1. 只有一档该分辨率 → `1080p`
 *   2. 该分辨率有不同帧率 → `1080p60`
 *   3. 连帧率也相同（编码不同）→ `1080p60-137`（带 format id）
 *
 * @param pick     当前格式
 * @param siblings 同一视频的全部格式（必须传全集）
 */
export function qualityTag(
  pick: { height?: number; fps?: number; formatId?: string },
  siblings: readonly QualityCandidate[] = [],
): string {
  const height = Math.round(pick.height ?? 0)
  if (!height || !Number.isFinite(height) || height <= 0) return ''

  const fps = Math.round(pick.fps ?? 0)
  if (!collides({ height }, siblings, false)) return `${height}p`

  const tag = fps > 0 ? `${height}p${fps}` : `${height}p`
  if (!collides({ height, fps }, siblings, true)) return tag

  // 同分辨率同帧率仍有多档：只能带 format id。
  // 没有 id 时退回帧率标签并接受极小概率的覆盖——比生成 `[144p-undefined]` 好。
  return pick.formatId ? `${tag}-${pick.formatId}` : tag
}

/**
 * 音质标签（纯音频模式）。
 *
 * 同一视频的 128k / 320k 都会被转成同名 mp3，必须靠它区分。
 */
export function audioQualityTag(
  pick: { kbps?: number; formatId?: string },
  siblings: readonly { kbps?: number }[] = [],
): string {
  const kbps = Math.round(pick.kbps ?? 0)
  if (!kbps) return ''
  // siblings 包含当前项：同码率出现两次以上才算「有别的档」
  const same = siblings.filter((f) => Math.round(f.kbps ?? 0) === kbps).length > 1
  return same && pick.formatId ? `${kbps}kbps-${pick.formatId}` : `${kbps}kbps`
}

/**
 * 按元数据给模板补清晰度后缀。
 *
 * @param template 用户设置里的模板
 * @param meta     `qualityTag()` / `audioQualityTag()` 的结果；空串表示不追加
 */
export function applyQualityDisambiguation(
  template: string,
  meta: { height?: number } | string | number | undefined,
): string {
  const base = template?.trim() ? template : '%(title)s.%(ext)s'

  // 模板自己已经区分清晰度 → 尊重用户的写法
  if (HAS_QUALITY_FIELD.test(base)) return base

  // 兼容旧调用：数字表示分辨率
  const tag =
    typeof meta === 'number'
      ? meta > 0 ? `${Math.round(meta)}p` : ''
      : typeof meta === 'string'
        ? meta
        : meta?.height
          ? `${Math.round(meta.height)}p`
          : ''

  // 没有可用的标签：追加了只会得到 `[NAp]`，所以什么都不加
  if (!tag) return base

  // 模板没写扩展名时，BuildArgs 会补 `.%(ext)s`，这里按同样的规则把后缀
  // 放在末尾——插入位置不同会让两边算出的文件名不一致。
  const idx = base.lastIndexOf(EXT_TOKEN)
  const suffix = ` [${tag}]`
  return idx >= 0 ? `${base.slice(0, idx)}${suffix}${base.slice(idx)}` : `${base}${suffix}`
}
