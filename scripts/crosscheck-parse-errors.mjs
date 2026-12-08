#!/usr/bin/env node
/**
 * 错误分类的对拍：Go 与 Rust 必须对同一段 yt-dlp 输出给出同一类别。
 *
 * 分类错了不会崩，只会让用户看到错误的建议：把「缺签名」说成「请检查 Cookies」，
 * 用户会反复去配 Cookies，而那条路是死的。这段逻辑又是启发式匹配，
 * 上游改一句文案就可能失配——只有对拍能及时发现。
 *
 * 用法：node scripts/crosscheck-parse-errors.mjs
 */

import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const FIXTURE = path.join(ROOT, 'tests/fixtures/parse-errors.json')

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-errors-'))
const goOut = path.join(tmp, 'go.json')
const failures = []

try {
  execFileSync('go', ['test', '-run', 'TestCrosscheckErrorsDump', '-count=1', '.'], {
    cwd: path.join(ROOT, 'app/internal/parse'),
    env: {
      ...process.env,
      DOWNVID_CROSSCHECK_ERRORS_IN: FIXTURE,
      DOWNVID_CROSSCHECK_ERRORS_OUT: goOut,
    },
    stdio: 'pipe',
  })
  const goCases = JSON.parse(fs.readFileSync(goOut, 'utf8'))

  const rustOut = execFileSync(
    'cargo',
    ['run', '-q', '-p', 'downvid-core', '--example', 'errors', '--', FIXTURE],
    { cwd: ROOT, encoding: 'utf8' },
  )
  const start = rustOut.indexOf('[')
  const rustCases = JSON.parse(start >= 0 ? rustOut.slice(start) : rustOut)

  const count = Math.min(goCases.length, rustCases.length)
  for (let i = 0; i < count; i++) {
    if (goCases[i].name !== rustCases[i].name) {
      failures.push(`第 ${i} 个用例名不同：Go「${goCases[i].name}」，Rust「${rustCases[i].name}」`)
      continue
    }
    if (goCases[i].kind !== rustCases[i].kind) {
      failures.push(
        `${goCases[i].name}：Go=${goCases[i].kind}，Rust=${rustCases[i].kind}`,
      )
    }
  }
  if (goCases.length !== rustCases.length) {
    failures.push(`用例数不同：Go ${goCases.length}，Rust ${rustCases.length}`)
  }
} finally {
  fs.rmSync(tmp, { recursive: true, force: true })
}

if (failures.length > 0) {
  console.error('错误分类对拍失败：')
  for (const line of failures) console.error(`  ✗ ${line}`)
  console.error(
    '\n两边必须一致：改规则时同时改 app/internal/parse/errors.go 与' +
      ' crates/downvid-core/src/parse_errors.rs，并更新 tests/fixtures/parse-errors.json。',
  )
  process.exit(1)
}

console.log('错误分类对拍通过：Go 与 Rust 对每个用例给出同一类别。')
