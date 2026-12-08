#!/usr/bin/env node
/**
 * 设置与路径规则的对拍：Go 与 Rust 必须给出同一份结果。
 *
 * 迁移期间同一个规则有两份实现（Go 正在跑，Rust 将来跑）。分叉的后果不是报错，
 * 而是「用户升级后设置悄悄变了」「历史文件找不到了」——最难发现、也最难归因的
 * 一类问题。
 *
 * 两部分：
 *   1. 归一化：同一份（含坏数据的）设置 JSON → 逐字段比较
 *   2. 路径：同一套环境变量 → 逐项比较。只能对当前平台，跨平台规则由 Rust
 *      的单元测试（注入 Env）覆盖。
 *
 * 用法：node scripts/crosscheck-settings.mjs
 */

import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import os from 'node:os'
import path from 'node:path'

const ROOT = path.resolve(import.meta.dirname, '..')

/**
 * 刻意包含每一种「坏数据」：
 *   - Windows 路径（反斜杠不能丢）
 *   - 非法枚举值（cookieMode / updateSource / depMirror / language）
 *   - 空白的字符串字段（模板为空会让文件名变成 `@/path/.mp4`）
 *   - 越界的加速设置（1 与 100 都要被 clamp）
 *   - depPaths 里的未知键、空白值、非字符串
 *   - 未知字段（将来新版本写的字段，旧版本要忽略而不是报错）
 *   - 缺少大部分字段（旧存档）
 */
const FIXTURE = {
  downloadDir: 'C:\\Users\\测试\\Videos',
  filenameTemplate: '   ',
  preferredQuality: '',
  cookieMode: 'sometimes',
  cookiesFile: '',
  proxy: '  http://127.0.0.1:7890  ',
  acceleration: { enabled: false, maxConnections: 100, aria2Path: '  C:\\tools\\aria2c.exe  ' },
  depPaths: { 'yt-dlp': '  C:\\tools\\yt-dlp.exe  ', ffmpeg: '   ', unknown: 'x' },
  autoCheckUpdate: false,
  autoDownloadUpdate: true,
  depMirror: 'gitee',
  updateSource: 'github ',
  language: 'fr-FR',
  bypassProxy: true,
  someFutureField: { nested: [1, 2, 3] },
}

const LOW = {
  acceleration: { maxConnections: 1 },
}

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'downvid-crosscheck-'))
const failures = []

try {
  for (const [label, fixture] of [
    ['坏数据', FIXTURE],
    ['只给了加速度下限', LOW],
  ]) {
    const inputFile = path.join(dir, 'in.json')
    const goOut = path.join(dir, 'go.json')
    fs.writeFileSync(inputFile, JSON.stringify(fixture))

    execFileSync('go', ['test', '-run', 'TestCrosscheckDump', '-count=1', '.'], {
      cwd: path.join(ROOT, 'app/internal/settings'),
      env: {
        ...process.env,
        DOWNVID_CROSSCHECK_IN: inputFile,
        DOWNVID_CROSSCHECK_OUT: goOut,
      },
      stdio: 'pipe',
    })

    const rustOut = execFileSync(
      'cargo',
      ['run', '-q', '-p', 'downvid-core', '--example', 'normalize'],
      { cwd: ROOT, input: JSON.stringify(fixture), encoding: 'utf8' },
    )

    const goJson = JSON.parse(fs.readFileSync(goOut, 'utf8'))
    const rustJson = JSON.parse(rustOutput(rustOut))
    compare(`[${label}]`, goJson, rustJson)
  }
  // ===== 路径规则 =====
  //
  // DOWNVID_HOME 指到临时目录：既能测「覆盖生效」，又不会碰到真实用户数据。
  // （两个实现搬家逻辑都是「不覆盖已有文件」，指向真实目录会有副作用。）
  const homeOverride = path.join(dir, 'devhome')
  //
  // 两遍：
  //   A. 设了 DOWNVID_HOME（覆盖分支）——连会搬家的 history / managedBin 一起比
  //   B. 没设（真实分支）——只比纯路径，history / managedBin 会动真实用户数据
  //
  // 只做 A 的话，「覆盖时正确、真实环境里错」的分支永远测不到。
  const passes = [
    {
      label: '覆盖',
      env: { ...process.env, DOWNVID_HOME: homeOverride, DOWNVID_CROSSCHECK_PATHS_ALL: '1' },
      keys: ['home', 'userData', 'downloads', 'settings', 'parseCache', 'history', 'managedBin'],
    },
    {
      label: '真实',
      env: cleanEnvWithout('DOWNVID_HOME'),
      keys: ['home', 'userData', 'downloads', 'settings', 'parseCache'],
    },
  ]

  for (const pass of passes) {
    const goPathsFile = path.join(dir, `go-paths-${pass.label}.json`)
    execFileSync('go', ['test', '-run', 'TestCrosscheckPathsDump', '-count=1', '.'], {
      cwd: path.join(ROOT, 'app/internal/appdir'),
      env: { ...pass.env, DOWNVID_CROSSCHECK_PATHS_OUT: goPathsFile },
      stdio: 'pipe',
    })
    const goPaths = JSON.parse(fs.readFileSync(goPathsFile, 'utf8'))

    const rustPathsOut = execFileSync(
      'cargo',
      ['run', '-q', '-p', 'downvid-core', '--example', 'paths'],
      { cwd: ROOT, env: pass.env, encoding: 'utf8' },
    )
    const rustPaths = {}
    for (const line of rustPathsOut.split('\n')) {
      const [key, ...rest] = line.split('\t')
      if (key && rest.length > 0) rustPaths[key] = rest.join('\t')
    }

    for (const key of pass.keys) {
      if (!(key in goPaths)) {
        failures.push(`[${pass.label}] Go 没有输出 ${key}（输出格式可能被改了）`)
        continue
      }
      if (!(key in rustPaths)) {
        failures.push(`[${pass.label}] Rust 没有输出 ${key}（输出格式可能被改了）`)
        continue
      }
      if (path.resolve(goPaths[key]) !== path.resolve(rustPaths[key])) {
        failures.push(`[${pass.label}] 路径 ${key}：Go=${goPaths[key]} Rust=${rustPaths[key]}`)
      }
    }
  }
} finally {
  fs.rmSync(dir, { recursive: true, force: true })
}

/** 复制一份环境变量并去掉指定键（`process.env` 里设成 undefined 字符串会被当成值）。 */
function cleanEnvWithout(key) {
  const env = {}
  for (const [name, value] of Object.entries(process.env)) {
    if (name !== key) env[name] = value
  }
  return env
}

/** cargo 可能把编译警告混进 stdout，只取第一行 `{` 起的部分。 */
function rustOutput(text) {
  const start = text.indexOf('{')
  return start < 0 ? text : text.slice(start)
}

function compare(label, go, rust) {
  const goKeys = Object.keys(go).sort()
  const rustKeys = Object.keys(rust).sort()
  for (const key of goKeys) {
    if (!rustKeys.includes(key)) failures.push(`${label} Rust 缺少字段 ${key}`)
  }
  for (const key of rustKeys) {
    if (!goKeys.includes(key)) failures.push(`${label} Rust 多了字段 ${key}`)
  }
  for (const key of goKeys) {
    const a = JSON.stringify(go[key])
    const b = JSON.stringify(rust[key])
    if (a !== b) failures.push(`${label} 字段 ${key}：Go=${a} Rust=${b}`)
  }
}

if (failures.length > 0) {
  console.error('设置归一化对拍失败：')
  for (const line of failures) console.error(`  ✗ ${line}`)
  console.error(
    '\n两边规则必须一致：设置看 app/internal/settings 与 crates/downvid-core/src/settings.rs，' +
      '路径看 app/internal/appdir 与 crates/downvid-core/src/appdir.rs。',
  )
  process.exit(1)
}

console.log('设置对拍通过：归一化 2 份输入一致，路径规则两遍（覆盖 / 真实）一致。')
