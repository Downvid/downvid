#!/usr/bin/env node
/**
 * yt-dlp 参数组装的对拍：Go 与 Rust 必须产出完全相同的 argv。
 *
 * 为什么值得单独做：`BuildArgs` 是逐字契约——参数顺序、取值、模板字符串都被
 * yt-dlp 本身、进度解析器与前端依赖。改坏不会报错，只会让下载变慢、拿不到
 * 想要的格式、或进度条不动。单元测试只能证明「我以为的对」，对拍才能证明
 * 「两边一致」。
 *
 * 两边读同一份 `tests/fixtures/download-args.json`：用例不会悄悄分叉。
 *
 * 用法：node scripts/crosscheck-download-args.mjs
 */

import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const FIXTURE = path.join(ROOT, 'tests/fixtures/download-args.json')

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-args-'))
const goOut = path.join(tmp, 'go.json')
const failures = []

try {
  execFileSync('go', ['test', '-run', 'TestCrosscheckArgsDump', '-count=1', '.'], {
    cwd: path.join(ROOT, 'app/internal/download'),
    env: {
      ...process.env,
      DOWNVID_CROSSCHECK_ARGS_IN: FIXTURE,
      DOWNVID_CROSSCHECK_ARGS_OUT: goOut,
    },
    stdio: 'pipe',
  })
  const goCases = JSON.parse(fs.readFileSync(goOut, 'utf8'))

  const rustOut = execFileSync(
    'cargo',
    ['run', '-q', '-p', 'downvid-core', '--example', 'args', '--', FIXTURE],
    { cwd: ROOT, encoding: 'utf8' },
  )
  // cargo 可能把编译警告混进 stdout，从第一个 `[` 起截取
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
    const a = go.args ?? []
    const b = rust.args ?? []
    if (a.length !== b.length) {
      failures.push(
        `${go.name}：参数个数不同（Go ${a.length}，Rust ${b.length}）\n` +
          `    Go  : ${a.join(' ')}\n    Rust: ${b.join(' ')}`,
      )
      continue
    }
    for (let j = 0; j < a.length; j++) {
      if (a[j] !== b[j]) {
        failures.push(
          `${go.name}：第 ${j} 个参数不同\n    Go  : ${JSON.stringify(a[j])}\n    Rust: ${JSON.stringify(b[j])}`,
        )
        break
      }
    }
  }
} finally {
  fs.rmSync(tmp, { recursive: true, force: true })
}

if (failures.length > 0) {
  console.error('参数组装对拍失败：')
  for (const line of failures) console.error(`  ✗ ${line}`)
  console.error(
    '\n两边必须一致：改参数时同时改 app/internal/download/ytdlp_args.go 与' +
      ' crates/downvid-core/src/download_args.rs，并更新 tests/fixtures/download-args.json。',
  )
  process.exit(1)
}

console.log(`参数组装对拍通过：${FIXTURE.split('/').pop()} 的用例，Go 与 Rust 逐参数一致。`)
