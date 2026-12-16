/**
 * static update manifest 的纯逻辑。
 *
 * 这份 manifest 是 wmlUpdate 的 `source.type: static` 读取的格式，也是
 * GitHub 更新清单。它必须带上每个产物的
 * SHA-256：wmlUpdate 在没有 `security.allow_unverified_assets` 时拒绝下载
 * 没有哈希的包，这正是我们要的行为。
 *
 * 单独放在 lib 里是为了让 `tests/update-manifest.test.ts` 能直接导入纯函数，
 * 不必启动 CLI 或联网。
 */

// 两套产物名并存：
//
//   DownVid-Wails-mac-universal-1.7.3.zip   ← v1 客户端编译在里的规则
//   DownVid-mac-universal-1.7.3.zip         ← 去掉框架名的新方案
//
// 旧客户端无法更新自己的产物规则，所以换框架后的第一版必须**同时**列出
// 旧名的 discovery-only 产物（dmg / zip / deb），否则它们连版本号都看不到。
// 新客户端只认新名，过渡期结束就能把旧名的规则整段删掉。
const ASSET_RE =
  /^DownVid-(?:Wails-)?(mac|windows|linux)-([a-z0-9]+)-(.+?)(-installer)?\.(zip|dmg|exe|tar\.gz|deb|rpm|AppImage)$/i

const SHA256_RE = /^[0-9a-f]{64}$/i

/**
 * 从产物名解析平台、架构与格式。
 *
 * 认两套命名：带 `Wails-` 的旧名与不带的新名。Electron 的 DownVid-Setup-* /
 * DownVid-Portable-* 不属于任何一套更新通道，返回 null 由调用方跳过。
 */
export function classifyAsset(name) {
  const m = ASSET_RE.exec(name)
  if (!m) return null
  // 版本段必须以数字开头：`DownVid-mac-universal-x.zip` 这种名字进了清单，
  // 客户端会把它当成一个真实版本去比较，而它永远排不出先后。
  if (!/^[0-9]/.test(m[3])) return null

  const platform = m[1].toLowerCase()
  const os = platform === 'mac' ? 'darwin' : platform
  const archRaw = m[2].toLowerCase()
  const arch = archRaw === 'x64' ? 'amd64' : archRaw

  const ext = m[5].toLowerCase()
  let format = ext
  if (ext === 'tar.gz') format = 'tar.gz'
  // wmlUpdate 的 format 枚举里没有 deb / rpm；deb、rpm 交给系统包管理器，
  // AppImage 按 raw 处理（应用内自替换）。
  else if (ext === 'deb' || ext === 'rpm') format = ''
  else if (ext === 'appimage') format = 'raw'

  return { os, arch, format }
}

/**
 * 判断某个产物会不会被 **v1 客户端**自动装（而不是只当作「有新版本」）。
 *
 * v1 客户端把 `wmlAssetRules` 编译在体内，只认 `DownVid-Wails-*`：
 *   macOS   只看 `.zip`（内含 .app，ditto 整包替换）
 *   Windows 只看 `-installer.exe`（NSIS `/S` 静默安装）
 *   Linux   只看 `.AppImage`（原子 rename 覆盖）
 *
 * 换框架的那一版**必须**让这个函数对每个平台都返回 false：否则存量用户会
 * 用旧安装器去装新架构的包（macOS 替换 .app、Windows 跑 NSIS），而这条
 * 路径没人验证过。不带 Wails 的新名产物一律返回 false —— v1 的规则匹配不到它。
 */
export function legacyAutoInstallable(name) {
  const m = ASSET_RE.exec(name)
  if (!m) return false
  if (m[0].toLowerCase().indexOf('downvid-wails-') !== 0) return false
  const os = m[1].toLowerCase() === 'mac' ? 'darwin' : m[1].toLowerCase()
  const ext = m[5].toLowerCase()
  if (os === 'darwin') return ext === 'zip'
  if (os === 'windows') return Boolean(m[4]) && ext === 'exe'
  if (os === 'linux') return ext === 'appimage'
  return false
}

/**
 * 任意一套命名下，这个产物会不会被**某个已发布客户端**自动安装。
 *
 * 与 `legacyAutoInstallable` 的差别是名字无关：从 1.15.0 起，客户端同时认得
 * 新名与旧名，所以「手动下载」的那一版连新名的 mac `.zip` / windows
 * `-installer.exe` / linux `.AppImage` 也不能发 —— 否则 1.15.0 的用户会静默
 * 跨架构自动升级，而那条安装路径没有人在真机上验证过。
 */
export function autoInstallable(name) {
  const m = ASSET_RE.exec(name)
  if (!m) return false
  const os = m[1].toLowerCase() === 'mac' ? 'darwin' : m[1].toLowerCase()
  const ext = m[5].toLowerCase()
  if (os === 'darwin') return ext === 'zip'
  if (os === 'windows') return Boolean(m[4]) && ext === 'exe'
  if (os === 'linux') return ext === 'appimage'
  return false
}

/**
 * 兼容迁移的硬阀：只允许「手动下载」的清单。
 *
 * 返回违规产物名；空数组表示这一版不会让任何已发布客户端静默换掉自己的安装。
 */
export function manualOnlyViolations(assets) {
  return (assets ?? [])
    .map((asset) => asset?.name)
    .filter((name) => typeof name === 'string' && autoInstallable(name))
}

/**
 * 严格 SemVer 2.0.0（与 wmlUpdate 的 version.Parse 一致）。
 *
 * 宽松版本号（`1.7`、`1.7.3.4`、前导零）会被客户端拒绝；
 * 生成清单时就应该失败，而不是让发布产物变成一份客户端读不了的清单。
 */
const SEMVER_RE =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(?:-((?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(?:\.(?:0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*))?(?:\+([0-9a-zA-Z-]+(?:\.[0-9a-zA-Z-]+)*))?$/

/** 去掉版本号前的 v；只接受严格 SemVer 2.0.0，避免生成客户端读不了的清单。 */
export function normalizeVersion(version) {
  const out = String(version ?? '')
    .trim()
    .replace(/^[vV]/, '')
  if (!SEMVER_RE.test(out)) {
    throw new Error(`版本号不是合法的 SemVer：${JSON.stringify(version)}`)
  }
  return out
}

/** 是否是 SemVer 预发布版本（`-` 后的部分；构建元数据 `+` 不算）。 */
function isPrereleaseVersion(version) {
  return version.split('+')[0].includes('-')
}

/** 通道名规范化：与 wmlUpdate 的配置校验一致（trim、小写、空值回退 stable）。 */
function normalizeChannel(channel) {
  const out = String(channel ?? '').trim().toLowerCase() || 'stable'
  if (out.length > 64 || /[/\\]/.test(out)) {
    throw new Error(`通道名不合法：${JSON.stringify(channel)}`)
  }
  return out
}

/** 构造 manifest；assets 形如 [{ name, sha256, size }]。 */
export function buildManifest({
  appId,
  channel = 'stable',
  version,
  tag,
  repo,
  assets,
  notes = '',
  publishedAt = new Date().toISOString(),
  releaseBase,
  manualOnly = false,
}) {
  if (!appId) throw new Error('appId 不能为空')
  if (!repo) throw new Error('repo 不能为空')
  if (manualOnly) {
    const bad = manualOnlyViolations(assets)
    if (bad.length > 0) {
      throw new Error(
        `这一版声明为「仅手动下载」，但这些产物会被已发布客户端自动安装：${bad.join('、')}\n` +
          'macOS 只发 .dmg，Windows 只发 .zip，Linux 只发 .tar.gz / .deb（新旧两套命名都一样）。',
      )
    }
  }
  const normalizedChannel = normalizeChannel(channel)
  const normalizedVersion = normalizeVersion(version)
  if (normalizedChannel === 'stable' && isPrereleaseVersion(normalizedVersion)) {
    throw new Error(
      `stable 通道不能发布预发布版本：${normalizedVersion}（预发布应使用独立通道）`,
    )
  }
  const releaseTag = tag || `v${normalizedVersion}`
  const base =
    releaseBase || `https://github.com/${repo}/releases/download/${encodeURIComponent(releaseTag)}`

  if (typeof notes !== 'string') throw new Error('notes 必须是字符串')
  if (Buffer.byteLength(notes, 'utf8') > 1 << 20) {
    throw new Error('notes 超过 1 MiB，wmlUpdate 会拒绝这份 manifest')
  }

  const out = []
  const seen = new Set()
  for (const asset of assets ?? []) {
    const meta = classifyAsset(asset?.name)
    if (!meta) continue
    if (seen.has(asset.name)) throw new Error(`产物名重复：${asset.name}`)
    seen.add(asset.name)

    const sha256 = String(asset.sha256 ?? '')
      .trim()
      .toLowerCase()
      .replace(/^sha256:/, '')
    if (!SHA256_RE.test(sha256)) {
      throw new Error(`产物 ${asset.name} 缺少合法的 SHA-256（发布流程必须提供）`)
    }
    const size = Number(asset.size)
    if (!Number.isSafeInteger(size) || size < 0) {
      throw new Error(`产物 ${asset.name} 的 size 非法：${asset.size}`)
    }

    const entry = {
      name: asset.name,
      os: meta.os,
      arch: meta.arch,
      url: `${base}/${encodeURIComponent(asset.name)}`,
      sha256,
      size,
    }
    if (meta.format) entry.format = meta.format
    out.push(entry)
  }

  if (out.length === 0) throw new Error('没有找到任何 DownVid-<platform>-* 产物')
  out.sort((a, b) => a.name.localeCompare(b.name))

  return {
    schema_version: 1,
    app_id: appId,
    channel: normalizedChannel,
    version: normalizedVersion,
    published_at: publishedAt,
    notes,
    assets: out,
  }
}
