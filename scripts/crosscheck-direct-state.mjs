#!/usr/bin/env node
/**
 * 直链分段与续传判定的对拍：Go 与 Rust 必须给出同一答案。
 *
 * 判宽了会把两个不同文件的片段拼成损坏视频，判严了会让暂停后的进度作废。
 * 这类错误不会在编译期暴露，也不会在只测自己那一份的单元测试里暴露。
 *
 * 两边读同一份 `tests/fixtures/direct-state.json`。
 *
 * 用法：node scripts/crosscheck-direct-state.mjs
 */

import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const FIXTURE = path.join(ROOT, 'tests/fixtures/direct-state.json')

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-direct-'))
const goOut = path.join(tmp, 'go.json')
const failures = []

try {
  execFileSync('go', ['test', '-run', 'TestCrosscheckDirectStateDump', '-count=1', '.'], {
    cwd: path.join(ROOT, 'app/internal/fetch'),
    env: {
      ...process.env,
      DOWNVID_CROSSCHECK_DIRECT_IN: FIXTURE,
      DOWNVID_CROSSCHECK_DIRECT_OUT: goOut,
    },
    stdio: 'pipe',
  })
  const goCases = JSON.parse(fs.readFileSync(goOut, 'utf8'))

  const rustOut = execFileSync(
    'cargo',
    ['run', '-q', '-p', 'downvid-core', '--example', 'direct_state', '--', FIXTURE],
    { cwd: ROOT, encoding: 'utf8' },
  )
  const start = rustOut.indexOf('[')
  const rustCases = JSON.parse(start >= 0 ? rustOut.slice(start) : rustOut)

  if (goCases.length !== rustCases.length) {
    failures.push(`用例数不同：Go ${goCases.length}，Rust ${rustCases.length}`)
  }

  const count = Math.min(goCases.length, rustCases.length)
  for (let i = 0; i < count; i++) {
    const go = goCases[i]
    const rust = rustCases[i]
    if (go.name !== rust.name) {
      failures.push(`第 ${i} 个用例名不同：Go「${go.name}」，Rust「${rust.name}」`)
      continue
    }
    if (go.kind !== rust.kind) {
      failures.push(`${go.name}：kind 不同 Go=${go.kind} Rust=${rust.kind}`)
      continue
    }
    if (go.kind === 'segments') {
      const a = go.segments ?? []
      const b = rust.segments ?? []
      const same =
        a.length === b.length &&
        a.every(
          (segment, index) =>
            segment.start === b[index].start &&
            segment.end === b[index].end &&
            segment.offset === b[index].offset,
        )
      if (!same) {
        failures.push(
          `${go.name}：分段不同（Go ${a.length} 段，Rust ${b.length} 段）\n` +
            `    Go  : ${JSON.stringify(a.slice(0, 6))}\n` +
            `    Rust: ${JSON.stringify(b.slice(0, 6))}`,
        )
      }
    } else if (go.kind === 'resume') {
      if (go.resumable !== rust.resumable) {
        failures.push(
          `${go.name}：续传判定不同 Go=${go.resumable} Rust=${rust.resumable}`,
        )
      }
    } else if (go.kind === 'range') {
      if (go.matches !== rust.matches) {
        failures.push(`${go.name}：范围判定不同 Go=${go.matches} Rust=${rust.matches}`)
      }
    } else {
      failures.push(`${go.name}：未知 kind=${go.kind}`)
    }
  }
} finally {
  fs.rmSync(tmp, { recursive: true, force: true })
}

if (failures.length > 0) {
  console.error('直链状态规则对拍失败：')
  for (const line of failures) console.error(`  ✗ ${line}`)
  console.error(
    '\n两边必须一致：改规则时同时改 app/internal/fetch/direct_state.go 与' +
      ' crates/downvid-core/src/fetch/direct_state.rs，并更新 tests/fixtures/direct-state.json。',
  )
  process.exit(1)
}

console.log('直链状态规则对拍通过：分段、续传判定与范围校验逐项一致。')
