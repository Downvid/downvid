/**
 * 更新源。
 *
 * 现在只支持 GitHub：清单随发布提交在仓库里，由官网域名与 raw 地址托管，
 * 详见 Go 侧 `app/internal/update/wml.go`（wmlUpdate）。
 *
 * 旧版本存下的 auto / cnb / gitee / jsdelivr / ghproxy / website 都会
 * 被 normalizeUpdateSource 统一回退到 `github`。
 */

export type UpdateSourceId = 'github'

/** 合法更新源集合（顺序即展示顺序） */
export const UPDATE_SOURCE_IDS: readonly UpdateSourceId[] = ['github']

/** 源的展示名（诊断与日志用；界面文案仍走 i18n） */
export const SOURCE_LABELS: Record<UpdateSourceId, string> = {
  github: 'GitHub',
}

/** 校验用户设置里的源 id；未知或旧值一律回退 `github`。 */
export function normalizeUpdateSource(_value: unknown): UpdateSourceId {
  return 'github'
}

/** 供设置面板展示的候选（顺序即展示顺序） */
export function updateSourceOptions(): Array<{ id: UpdateSourceId; label: string }> {
  return UPDATE_SOURCE_IDS.map((id) => ({ id, label: id }))
}
