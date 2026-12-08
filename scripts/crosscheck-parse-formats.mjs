#!/usr/bin/env node
/**
 * 格式列表的对拍：Go 与 Rust 必须对同一份 info JSON 产出同一个列表。
 *
 * 这段逻辑的坑全在「看起来等价的写法」里：帧率不归一化会让界面出现两个 1080P，
 * 按码率排序会把最不兼容的编码推给用户，纯音频站点会凭空多出一条「最佳画质」。
 * 单元测试只能证明各自的假设，对拍才能证明两边一致。
 *
 * 两边读同一份 `tests/fixtures/parse-formats.json`。
 *
 * 用法：node scripts/crosscheck-parse-formats.mjs
 */

import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')
const FIXTURE = path.join(ROOT, 'tests/fixtures/parse-formats.json')

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-formats-'))
const goOut = path.join(tmp, 'go.json')
const failures = []

try {
  execFileSync('go', ['test', '-run', 'TestCrosscheckFormatsDump', '-count=1', '.'], {
    cwd: path.join(ROOT, 'app/internal/parse'),
    env: {
      ...process.env,
      DOWNVID_CROSSCHECK_FORMATS_IN: FIXTURE,
      DOWNVID_CROSSCHECK_FORMATS_OUT: goOut,
    },
    stdio: 'pipe',
  })
  const goCases = JSON.parse(fs.readFileSync(goOut, 'utf8'))

  const rustOut = execFileSync(
    'cargo',
    ['run', '-q', '-p', 'downvid-core', '--example', 'formats', '--', FIXTURE],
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
    const a = go.formats ?? []
    const b = rust.formats ?? []
    if (a.length !== b.length) {
      failures.push(
        `${go.name}：格式数量不同（Go ${a.length}，Rust ${b.length}）\n` +
          `    Go  : ${a.map((f) => f.formatId).join(', ')}\n` +
          `    Rust: ${b.map((f) => f.formatId).join(', ')}`,
      )
      continue
    }
    for (let j = 0; j < a.length; j++) {
      // 逐字段比较：顺序也是契约（界面按下标取第一个作为默认选中）
      for (const key of ['formatId', 'quality', 'ext', 'filesize', 'width', 'height', 'fps', 'hasAudio']) {
        const av = a[j][key]
        const bv = b[j][key]
        if (JSON.stringify(av) !== JSON.stringify(bv)) {
          failures.push(
            `${go.name}：第 ${j} 个格式的 ${key} 不同\n    Go  : ${JSON.stringify(av)}\n    Rust: ${JSON.stringify(bv)}`,
          )
          break
        }
      }
    }
  }
} finally {
  fs.rmSync(tmp, { recursive: true, force: true })
}

if (failures.length > 0) {
  console.error('格式列表对拍失败：')
  for (const line of failures) console.error(`  ✗ ${line}`)
  console.error(
    '\n两边必须一致：改规则时同时改 app/internal/parse/formats.go 与' +
      ' crates/downvid-core/src/parse_formats.rs，并更新 tests/fixtures/parse-formats.json。',
  )
  process.exit(1)
}

console.log('格式列表对拍通过：Go 与 Rust 的每个用例逐字段一致。')
