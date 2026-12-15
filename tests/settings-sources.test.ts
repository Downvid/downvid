import { describe, it, expect } from 'vitest'
import fs from 'node:fs'
import path from 'node:path'
import { UPDATE_SOURCE_IDS } from '../shared/update-sources'
import { DEP_MIRROR_IDS } from '../shared/acceleration'

/**
 * 设置里的源白名单契约（Go ↔ TS）。
 *
 * 为什么值得单独钉：`internal/settings` 的 `Normalize` 会把**不认识的值静默回退
 * auto**。所以「前端多了一个选项、后端白名单没跟上」不会报错，只会表现为
 * 「用户选了一个不存在的源，重启后又变回另一个」——而且日志里什么都没有。
 *
 * 这里直接读 Go 源码里的两份 map 字面量，和 shared 常量逐一比对。
 * 之所以不用正则去猜结构，是因为这两份 map 的字面量格式是固定的；
 * 一旦有人改成非字面量，下面的解析会直接抛错，不会静默通过。
 */

const ROOT = path.resolve(import.meta.dirname, '..')
const GO_SETTINGS = fs.readFileSync(path.join(ROOT, 'app/internal/settings/settings.go'), 'utf8')

function goStringSet(varName: string): string[] {
  const block = new RegExp(`var ${varName} = map\\[string\\]bool\\{([\\s\\S]*?)\\n\\}`).exec(
    GO_SETTINGS,
  )?.[1]
  if (!block) throw new Error(`在 settings.go 里找不到 ${varName} 的 map 字面量`)
  return [...block.matchAll(/"([^"]+)"\s*:\s*true/g)].map((m) => m[1])
}

describe('更新源白名单', () => {
  it('Go 与 shared/update-sources.ts 完全一致', () => {
    expect(goStringSet('updateSources').sort()).toEqual([...UPDATE_SOURCE_IDS].sort())
  })
})

describe('依赖镜像白名单', () => {
  it('Go 与 shared/acceleration.ts 完全一致', () => {
    expect(goStringSet('depMirrors').sort()).toEqual([...DEP_MIRROR_IDS].sort())
  })
})
