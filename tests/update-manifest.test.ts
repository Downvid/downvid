import { describe, it, expect } from 'vitest'
import {
  buildManifest,
  classifyAsset,
  autoInstallable,
  legacyAutoInstallable,
  manualOnlyViolations,
  normalizeVersion,
} from '../scripts/lib/update-manifest.mjs'

/**
 * wmlUpdate static manifest 的生成规则。
 *
 * 这份文件是 GitHub 更新源的清单；产物分类写错、
 * SHA-256 漏填，都会让用户端「检查更新成功、下载校验失败」——所以每个平台
 * 的现有产物名各留一个断言。
 */

describe('classifyAsset', () => {
  const cases: Array<[string, { os: string; arch: string; format: string }]> = [
    ['DownVid-Wails-mac-universal-1.7.3.zip', { os: 'darwin', arch: 'universal', format: 'zip' }],
    ['DownVid-Wails-mac-universal-1.7.3.dmg', { os: 'darwin', arch: 'universal', format: 'dmg' }],
    [
      'DownVid-Wails-windows-x64-1.7.3-installer.exe',
      { os: 'windows', arch: 'amd64', format: 'exe' },
    ],
    ['DownVid-Wails-windows-x64-1.7.3.zip', { os: 'windows', arch: 'amd64', format: 'zip' }],
    ['DownVid-Wails-linux-x64-1.7.3.tar.gz', { os: 'linux', arch: 'amd64', format: 'tar.gz' }],
    ['DownVid-Wails-linux-x64-1.7.3.deb', { os: 'linux', arch: 'amd64', format: '' }],
    ['DownVid-Wails-linux-x64-1.7.3.rpm', { os: 'linux', arch: 'amd64', format: '' }],
    ['DownVid-Wails-linux-x64-1.7.3.AppImage', { os: 'linux', arch: 'amd64', format: 'raw' }],
    ['DownVid-Wails-linux-arm64-1.7.3.AppImage', { os: 'linux', arch: 'arm64', format: 'raw' }],
    ['DownVid-Wails-linux-arm64-1.7.3.rpm', { os: 'linux', arch: 'arm64', format: '' }],
  ]

  for (const [name, want] of cases) {
    it(name, () => {
      expect(classifyAsset(name)).toEqual(want)
    })
  }

  it('新命名（去掉 Wails）解析结果与旧名一致', () => {
    // 换框架后的产物名。解析不出平台/架构，这一版就根本进不了清单，
    // 存量用户会以为「没有新版本」—— 静默失效比报错更难发现。
    const pairs: Array<[string, string]> = [
      ['DownVid-mac-universal-2.0.0.zip', 'DownVid-Wails-mac-universal-1.7.3.zip'],
      ['DownVid-windows-x64-2.0.0-installer.exe', 'DownVid-Wails-windows-x64-1.7.3-installer.exe'],
      ['DownVid-linux-x64-2.0.0.deb', 'DownVid-Wails-linux-x64-1.7.3.deb'],
      ['DownVid-linux-arm64-2.0.0.tar.gz', 'DownVid-Wails-linux-x64-1.7.3.tar.gz'],
    ]
    for (const [next, legacy] of pairs) {
      const a = classifyAsset(next)
      const b = classifyAsset(legacy)
      expect(a, next).not.toBeNull()
      expect({ ...a, arch: b!.arch }, `${next} 的平台与格式应与旧名一致`).toEqual(b)
    }
    expect(classifyAsset('DownVid-linux-arm64-2.0.0.tar.gz')).toMatchObject({ arch: 'arm64' })
  })

  it('拒绝版本段不是数字开头的名字', () => {
    // 这类名字进了清单，客户端会拿它跟真实版本比大小，结果不可预测
    expect(classifyAsset('DownVid-mac-universal-x.zip')).toBeNull()
    expect(classifyAsset('DownVid-mac-universal--1.0.0.zip')).toBeNull()
  })

  it('忽略 Electron 产物与校验文件', () => {
    expect(classifyAsset('DownVid-Setup-1.7.3.exe')).toBeNull()
    expect(classifyAsset('DownVid-Portable-1.7.3.exe')).toBeNull()
    expect(classifyAsset('checksums.txt')).toBeNull()
  })
})

describe('buildManifest', () => {
  const sha = 'a'.repeat(64)
  const base = {
    appId: 'com.downvid.downvid',
    version: 'v1.7.3',
    tag: 'v1.7.3',
    repo: 'Downvid/downvid',
    publishedAt: '2026-10-28T00:00:00Z',
    notes: 'notes',
    assets: [
      { name: 'DownVid-Wails-windows-x64-1.7.3.zip', sha256: sha, size: 10 },
      { name: 'DownVid-Wails-mac-universal-1.7.3.zip', sha256: `sha256:${sha}`, size: 20 },
      { name: 'checksums.txt', sha256: sha, size: 1 },
    ],
  }

  it('只保留 Wails 产物，去掉 v 前缀并按名字排序', () => {
    const m = buildManifest(base)
    expect(m.version).toBe('1.7.3')
    expect(m.schema_version).toBe(1)
    expect(m.app_id).toBe('com.downvid.downvid')
    expect(m.assets.map((a: { name: string }) => a.name)).toEqual([
      'DownVid-Wails-mac-universal-1.7.3.zip',
      'DownVid-Wails-windows-x64-1.7.3.zip',
    ])
  })

  it('拼出可下载的 GitHub 直链，并规范化 sha256', () => {
    const m = buildManifest(base)
    const mac = m.assets.find((a: { os: string }) => a.os === 'darwin')
    expect(mac.url).toBe(
      'https://github.com/Downvid/downvid/releases/download/v1.7.3/DownVid-Wails-mac-universal-1.7.3.zip',
    )
    expect(mac.sha256).toBe(sha)
    expect(mac.size).toBe(20)
  })

  it('支持镜像自己的产物地址', () => {
    const m = buildManifest({
      ...base,
      releaseBase: 'https://example.com/releases/download/v1.7.3',
    })
    const mac = m.assets.find((a: { os: string }) => a.os === 'darwin')
    expect(mac.url).toBe(
      'https://example.com/releases/download/v1.7.3/DownVid-Wails-mac-universal-1.7.3.zip',
    )
  })

  it('缺少 SHA-256 直接失败', () => {
    expect(() =>
      buildManifest({
        ...base,
        assets: [{ name: 'DownVid-Wails-mac-universal-1.7.3.zip', sha256: '', size: 1 }],
      }),
    ).toThrow(/SHA-256/)
  })

  it('没有可识别的产物直接失败', () => {
    expect(() =>
      buildManifest({ ...base, assets: [{ name: 'checksums.txt', sha256: sha, size: 1 }] }),
    ).toThrow(/DownVid-<platform>/)
  })

  it('stable 通道拒绝预发布版本，其他通道允许', () => {
    // wmlUpdate v1.3.0 起 static 源在 stable 通道拒绝预发布 manifest；
    // 生成阶段就拦住，避免发布一份客户端读不了的清单。
    const previewBase = { ...base, version: '1.7.4-beta.1', tag: 'v1.7.4-beta.1' }
    expect(() => buildManifest(previewBase)).toThrow(/stable.*预发布/)
    const preview = buildManifest({ ...previewBase, channel: 'preview' })
    expect(preview.version).toBe('1.7.4-beta.1')
    expect(preview.channel).toBe('preview')
  })

  it('通道名 trim + 小写，非法通道名失败', () => {
    expect(buildManifest({ ...base, channel: ' Stable ' }).channel).toBe('stable')
    expect(() =>
      buildManifest({ ...base, channel: ' Stable ', version: '1.7.4-rc.1', tag: 'v1.7.4-rc.1' }),
    ).toThrow(/stable.*预发布/)
    expect(() => buildManifest({ ...base, channel: 'bad/name' })).toThrow(/通道名/)
  })
})

describe('兼容迁移：仅手动下载', () => {
  const manifestSha = 'a'.repeat(64)
  const manifestBase = {
    appId: 'com.downvid.downvid',
    repo: 'Downvid/downvid',
    version: '2.0.0',
    tag: 'v2.0.0',
  }
  const legacy = (name: string) => ({ name, sha256: manifestSha, size: 1 })

  it('旧名里可自动安装的形态会被拦下', () => {
    // 这几种会被 v1 客户端直接拿去静默安装，而换框架后的安装路径没人验证过
    expect(legacyAutoInstallable('DownVid-Wails-mac-universal-1.7.3.zip')).toBe(true)
    expect(legacyAutoInstallable('DownVid-Wails-windows-x64-1.7.3-installer.exe')).toBe(true)
    expect(legacyAutoInstallable('DownVid-Wails-linux-x64-1.7.3.AppImage')).toBe(true)
  })

  it('旧名的 discovery-only 形态放行', () => {
    expect(legacyAutoInstallable('DownVid-Wails-mac-universal-1.7.3.dmg')).toBe(false)
    expect(legacyAutoInstallable('DownVid-Wails-windows-x64-1.7.3.zip')).toBe(false)
    expect(legacyAutoInstallable('DownVid-Wails-linux-x64-1.7.3.deb')).toBe(false)
  })

  it('新名产物对 v1 客户端一律不可自动安装', () => {
    // v1 的规则里根本没有不带 Wails 的名字，所以哪怕是 zip 也只会「发现版本」
    expect(legacyAutoInstallable('DownVid-mac-universal-2.0.0.zip')).toBe(false)
    expect(legacyAutoInstallable('DownVid-windows-x64-2.0.0-installer.exe')).toBe(false)
  })

  it('manualOnly 清单里混进可自动安装的产物就报错', () => {
    // 从 1.15.0 起客户端同时认两套名字，所以新名的 zip 也算违规：
    // 那时候的用户会静默跨架构自动升级，而这条安装路径没人验证过。
    const assets = [
      legacy('DownVid-mac-universal-2.0.0.zip'),
      legacy('DownVid-Wails-mac-universal-2.0.0.zip'),
      legacy('DownVid-mac-universal-2.0.0.dmg'),
    ]
    expect(manualOnlyViolations(assets)).toEqual([
      'DownVid-mac-universal-2.0.0.zip',
      'DownVid-Wails-mac-universal-2.0.0.zip',
    ])
    expect(() => buildManifest({ ...manifestBase, assets, manualOnly: true })).toThrow(/仅手动下载/)
  })

  it('autoInstallable 与名字无关，legacyAutoInstallable 只认旧名', () => {
    const name = 'DownVid-windows-x64-2.0.0-installer.exe'
    expect(legacyAutoInstallable(name)).toBe(false)
    expect(autoInstallable(name)).toBe(true)
  })

  it('全部是 discovery-only 时正常生成', () => {
    const assets = [
      legacy('DownVid-mac-universal-2.0.0.dmg'),
      legacy('DownVid-windows-x64-2.0.0.zip'),
      legacy('DownVid-linux-x64-2.0.0.deb'),
    ]
    const manifest = buildManifest({ ...manifestBase, assets, manualOnly: true })
    expect(manifest.assets.map((a) => a.name)).toEqual([...assets.map((a) => a.name)].sort())
    expect(manualOnlyViolations(manifest.assets)).toEqual([])
  })
})

describe('normalizeVersion', () => {
  it('接受 v 前缀、预发布与构建元数据', () => {
    expect(normalizeVersion('v1.7.3')).toBe('1.7.3')
    expect(normalizeVersion('v1.7.3-rc.1+build.5')).toBe('1.7.3-rc.1+build.5')
  })
  it('拒绝非严格 SemVer', () => {
    for (const bad of ['latest', '1', '1.7', '01.7.3', '1.7.3-01', '1.7.3+', '1.7.3-']) {
      expect(() => normalizeVersion(bad), bad).toThrow(/SemVer/)
    }
  })
})
