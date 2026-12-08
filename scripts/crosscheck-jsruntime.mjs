#!/usr/bin/env node
/**
 * JS 运行时候选表的对拍：Go 与 Rust 必须给出同一份候选列表与判定。
 *
 * 候选表的错法都是「静默」的：某个平台上装好的 Node 找不到，用户只会看到
 * 「需要 Node.js 22+」，而终端里 `node -v` 明明是 v22。这类分支在真机上跑不出
 * 别的平台，只能靠注入环境对拍。
 *
 * 用法：node scripts/crosscheck-jsruntime.mjs
 */

import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const FIXTURE = path.join(ROOT, 'tests/fixtures/jsruntime.json')

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-jsrt-'))
const goOut = path.join(tmp, 'go.json')
const failures = []

try {
  execFileSync('go', ['test', '-run', 'TestCrosscheckRustDump', '-count=1', '.'], {
    cwd: path.join(ROOT, 'app/internal/jsruntime'),
    env: {
      ...process.env,
      DOWNVID_CROSSCHECK_JSRT_IN: FIXTURE,
      DOWNVID_CROSSCHECK_JSRT_OUT: goOut,
    },
    stdio: 'pipe',
  })
  const goCases = JSON.parse(fs.readFileSync(goOut, 'utf8'))

  const rustOut = execFileSync(
    'cargo',
    ['run', '-q', '-p', 'downvid-core', '--example', 'jsruntime', '--', FIXTURE],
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
    if (go.kind !== rust.kind) {
      failures.push(`第 ${i} 个用例 kind 不同：Go ${go.kind}，Rust ${rust.kind}`)
      continue
    }
    if (go.kind === 'candidates') {
      const a = go.candidates ?? []
      const b = rust.candidates ?? []
      if (a.length !== b.length) {
        failures.push(
          `${go.name}：候选数不同（Go ${a.length}，Rust ${b.length}）\n` +
            `    Go  : ${a.slice(0, 6).map((c) => c.path).join(', ')}\n` +
            `    Rust: ${b.slice(0, 6).map((c) => c.path).join(', ')}`,
        )
        continue
      }
      for (let j = 0; j < a.length; j++) {
        if (a[j].kind !== b[j].kind || a[j].path !== b[j].path) {
          failures.push(
            `${go.name}：第 ${j} 个候选不同\n    Go  : ${a[j].kind} ${a[j].path}\n    Rust: ${b[j].kind} ${b[j].path}`,
          )
          break
        }
      }
    } else if (go.kind === 'version') {
      const a = go.version ?? ''
      const b = rust.version ?? ''
      if (a !== b) {
        failures.push(`${go.name}：版本判定不同 Go=${JSON.stringify(a)} Rust=${JSON.stringify(b)}`)
      }
    } else if (go.kind === 'looks-like-node') {
      if (go.looksLikeNode !== rust.looksLikeNode) {
        failures.push(
          `${go.name}：Electron 判定不同 Go=${go.looksLikeNode} Rust=${rust.looksLikeNode}`,
        )
      }
    }
  }
} finally {
  fs.rmSync(tmp, { recursive: true, force: true })
}

if (failures.length > 0) {
  console.error('JS 运行时候选表对拍失败：')
  for (const line of failures) console.error(`  ✗ ${line}`)
  console.error(
    '\n两边必须一致：改规则时同时改 app/internal/jsruntime 与' +
      ' crates/downvid-core/src/jsruntime.rs，并更新 tests/fixtures/jsruntime.json。',
  )
  process.exit(1)
}

console.log('JS 运行时候选表对拍通过：候选、版本判定、Electron 排除逐项一致。')
