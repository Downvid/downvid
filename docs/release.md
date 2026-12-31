# 发布流程与版本策略

本文档是 DownVid 的发布契约。**改动发布相关配置前请先读完**——这里的每一条约束都对应过一次真实事故。

## 版本语义

采用 [Semantic Versioning 2.0.0](https://semver.org/lang/zh-CN/)，`MAJOR.MINOR.PATCH`。

这是一个桌面应用而不是库，因此"兼容性"指的是**用户侧的既有能力不被破坏**：

| 变更类型 | 版本位 | 判定标准 |
| --- | --- | --- |
| `PATCH` | 修复 | 只修 bug、改文案、更新依赖清单，不改变任何现有行为 |
| `MINOR` | 新增 | 新增功能、新增平台、新增设置项；**老版本用户不升级也能继续正常使用** |
| `MAJOR` | 破坏性 | 老版本客户端会失效或无法升级，或用户需要手工干预才能继续使用 |

### 属于 MAJOR 的典型改动

- 更换 GitHub 仓库、组织，或改变发布渠道（`shared/app.ts` 与各流水线里的仓库坐标）
- 改产物命名规则（`DownVid-*`，见下文「产物命名契约」）
- 提高最低系统版本要求（如放弃 macOS 12、Windows 10 以下）
- 移除或重命名 `settings.json` 中的字段（老用户设置会丢失）
- 移除已发布的后端绑定方法或广播事件

> 注意：**删除 `settings.json` 的字段名属于 MAJOR**，因为老用户的设置会静默失效。
> 改设置形状时应新增字段并在读取时做默认值兜底。

### 预发布版本

预发布用 `-beta.1` / `-rc.1` 这类后缀（如 `1.3.0-beta.1`），或在手动发布时勾选 `prerelease`。
版本号带 SemVer 预发布后缀时，`release.yml` 会自动按预发布处理：Release 标记为 prerelease，
并跳过官网版本号与更新清单的写入，稳定用户的自动更新不会拿到它。stable 更新清单本身也
不接受预发布版本——wmlUpdate v1.3.0 的 static 源会直接拒绝。当前项目没有独立预发布渠道。

## 发布步骤

### 1. 前置检查

```bash
# 全部必须通过，release.yml 的 gate job 是同一套
(cd app && gofmt -l . && go vet ./... && go test ./...)
(cd backend && gofmt -l . && go vet ./... && go test ./...)
pnpm --dir app/frontend check
pnpm test
pnpm deps:manifest:check      # 依赖清单是否落后上游
pnpm lint:website             # 官网（含版本号占位）静态约束
pnpm lint:docs && pnpm lint:workflows
pnpm sync:changelog           # 内嵌的 CHANGELOG 副本必须与根部一致
```

> **不要**为了发版去手工改 `website/index.html` 的版本号：`release.yml` 会在
> Release 创建成功后自动刷新它（见[官网版本号](#官网版本号为什么需要自动刷新)）。

### 2. 升版本号

改 `package.json` 的 `version`，并同步 `crates/downvid-shell/Cargo.toml` 的 version（Tauri 应用版本取它）。
更新通道只保留 GitHub。清单由
`release.yml` 从本次产物自动生成，**不要手工编辑**：GitHub 的
`website/updates/manifest.github.json` 由本地产物直接算哈希（不调 API），和官网版本号一起
提交回 main。

### 3. 写 CHANGELOG

在 `CHANGELOG.md` 顶部按已有格式加段落。这段内容会被 `release.yml` 提取为 Release Notes，因此：

- 标题必须是 `## [x.y.z] - YYYY-MM-DD`，与 `package.json` 完全一致
- 用 `### 新增` / `### 修复` / `### 变更` / `### 移除` 分类
- 面向用户描述影响，而不是罗列 commit

新条目同时写进 `CHANGELOG.en.md`（英文版），前端会按界面语言自解析选择；
英文文件可以暂缺尚未翻译的旧版本名，缺的版本会自动回退中文，但出现的版本号与日期必须与中文一致。
Release 正文同时包含中文段与英文段（中文在前，旧客户端仍只读取第一段）。
改完运行 `pnpm sync:changelog`（仅校验）或 `node scripts/sync-changelog.mjs`（同步前端与 Go 内嵌副本）。

### 4. 提交并打 tag

```bash
git add -A && git commit -m "chore(release): 1.3.0"
git tag v1.3.0
git push origin main --tags
```

也可以在 Actions 页面手动运行 `release.yml` 并填写与 `package.json` 一致的版本号，由工作流创建 tag。**版本号不一致时工作流会直接失败**，这是有意设计。

### 5. 观察构建

当前构建目标为 macOS 通用（Apple 芯片和 Intel）、Windows x64、Linux x64、Linux arm64。
四组并行构建；只要有产物就会发布，缺包会在正文和工作流日志提示。
构建失败时先排查原因，再按发布流程补齐：

```bash
git tag -d v1.3.0 && git push origin :refs/tags/v1.3.0
```

### 6. 发布后核对

- Release 页面产物齐全（macOS 的 dmg / zip、Windows 的 installer.exe / zip、
  Linux x64 与 arm64 的 AppImage / deb / rpm / tar.gz）
- 下载一个安装包，确认能打开
- 用**上一个版本**的应用检查一次「检查更新」，确认能发现新版本（这是更新链路唯一可靠的验证方式）

> 其中「官网版本号」这一项**不需要人核对**：`release.yml` 在 Release 创建成功、
> 且通过 `verify-release.mjs` 自检之后，会自动跑 `pnpm website:version` 把
> `website/index.html` 的版本号刷成本次版本并提交回 `main`，随后**显式触发一次
> Cloudflare Pages 部署并回读线上页面**，确认真的生效。详见下文「官网版本号为什么需要自动刷新」
> 与「为什么还要显式触发一次部署」。

## 官网版本号为什么需要自动刷新

官网（`website/index.html` + `styles.css` + `app.js`）由 Cloudflare Pages 从 `main` 直接发布，
**没有构建步骤**；版本号占位在 `index.html` 中，因此只能是硬编码的：

- 页面脚本加载后会请求 `releases/latest`，把版本号覆盖成真实 tag
- 但这条路径依赖三件事：能联网、没被 GitHub 限流、访问者没禁用 `sessionStorage`
- 任何一条不成立，界面就退回那个**写死的值**——它不会报错，只会安静地过期，
  于是页面上写着 `v1.3.4` 而实际最新版是 `v1.4.0`

所以写死的值必须每次发布后刷新，而不是靠人记得：

| 环节 | 做什么 |
| --- | --- |
| 标记 | `website/index.html` 的版本号元素带 `data-version`（刷新脚本的定位标记） |
| 刷新 | `pnpm website:version` → `scripts/sync-website-version.mjs`，只替换那个元素的文本 |
| 时机 | `release.yml` 的 `release` job **最后**三步：自检通过之后、预发布则跳过 |
| 部署 | 推 `main` 后显式跑一次 `wrangler pages deploy`，再轮询线上页面的 `data-version` |
| 校验 | `pnpm lint:website` 要求 `data-version` 占位存在且是 `v<数字>` 形态 |

**时机为什么放在最后**：发布被取消或失败时，官网不该先跳到一个不存在的版本。
自检失败时后续步骤不执行，写入的版本一定已经在 Releases 里。

**预发布为什么跳过**：`/releases/latest` 拿不到标记为 prerelease 的版本，
官网显示 beta 号会让稳定用户以为该去下 beta。

**产物直链不受影响**：下载按钮至今仍是运行时按 `ARTIFACTS` 模板 + 最新 Release
拼出来的（见 `website/README.md` 的「下载区」），本流程只刷新离线兜底的版本号，
不写死任何产物名。

## 为什么还要显式触发一次部署

推 `main` 会由 `deploy-website.yml` 部署到 Cloudflare Pages，但那条链路的成败在发布 job 里
**看不到**：

- `release.yml` 用 `GITHUB_TOKEN` 推提交，GitHub 不会为它新建 Actions run（防递归），
  `deploy-website.yml` 因此不会被触发
- 静默失败的后果和版本号过期一样：Release 已经发出去，官网却还停在上一版

所以发布流程最后自己再部署一次（`wrangler pages deploy website --project-name downvid`），
然后轮询 `https://downvid.yxxbc.bid`（域名取自 `shared/app.ts` 的 `WEBSITE_URL`，不另写一份），
直到页面的 `data-version` 变成 `v<本次版本>`；5 分钟仍未变就判这次发布失败。

**必须先配好**：Cloudflare 账户里创建 API Token（权限 `Cloudflare Pages:Edit`），
连同 Account ID 一起存成仓库 secret `CLOUDFLARE_API_TOKEN` / `CLOUDFLARE_ACCOUNT_ID`。
没配时发布**直接失败**，不是警告——从 1.15.0 起客户端优先读 `downvid.yxxbc.bid` 上的清单，
部署被跳过等于域名上永远是最旧的一份清单，客户端会认真地说「已是最新版本」。

> 同一个域名也托管更新清单（`/updates/manifest.github.json`）。为什么不再用
> `raw.githubusercontent.com`：那个域名在国内多数网络不可达；换成自有域名后国内外都能
> 直接读到同一份文件。
>
> `crates/downvid-core/src/update.rs` 的 `GITHUB_MANIFESTS` 里保留 raw 作为**第二条**：域名未解析或 Pages 不可达时
> 客户端会顺序回退。注意回退只处理「取不到」，不处理「取到了旧内容」——所以部署
> 必须成功，不能像普通站点那样「失败就跳过」。
>
> **第三条是给仓库迁移预留的**：`raw.githubusercontent.com/yxxbc/downvid/...`。
> 把仓库迁回个人账号时，老客户端里写死的 `Downvid/downvid` 靠 GitHub 的 301 通常
> 还能读到，但重定向不属于 API 契约（新仓库占掉旧名字就失效）。两个名字先在
> 1.15.0 里都列上，迁移当天不需要跟着发版。
> 迁完之后把第二条换成真正在用的那个，保留一条旧名做兜底即可。

## 产物命名契约

产物名以 `DownVid-<platform>-<arch>-<version>.<ext>` 开头（`DownVid-Wails-*` 是 1.x 的旧名，
2.0 起不再产出，只在清单生成脚本里作为存量 v1 客户端的兼容规则保留），
同时被四处引用，**改一处必须改四处**：

| 位置 | 用途 |
| --- | --- |
| `.github/workflows/release.yml` | 打包步骤（真正的名字来源） |
| `scripts/verify-release.mjs` | 发布后完整性校验 |
| `website/app.js` | 官网按系统直链产物 |
| `scripts/gen-release-notes.mjs` | Release 正文的镜像 / 平台下载徽章 |

| 平台 | 产物名（2.0，manual-only） |
| --- | --- |
| macOS（通用） | `DownVid-mac-universal-<version>.dmg` |
| Windows x64 | `DownVid-windows-x64-<version>.zip` |
| Linux x64 | `DownVid-linux-x64-<version>.tar.gz` · `.deb` |

> 2.0 起由 Tauri 打包（`crates/downvid-shell/build.sh`），三条 Go 子进程
> （`downvid-deps` / `downvid-plugins` / `downvid-parse`）作为 sidecar 随包分发。
> Linux arm64 2.0 暂不提供（官网会提示没有对应安装包）；
> 2.1 起可按需要恢复自动安装形态（mac `.zip` / Windows `-installer.exe` / Linux `.AppImage`）。
> Release 正文按 macOS、Windows、Linux 分组，每组先列架构，再列可下载的格式。
> 同一个包的下载源排在同一行。Release 正文与站内入口都指向 GitHub Release 直链。
> 缺少的架构不造下载链接；新增已有命名规则下的产物会自动出现。

`pnpm lint:website` 会比对官网模板与 `release.yml`；`scripts/verify-release.mjs`
会在发布后核对上表的 4 个产物是否都挂上了。

## 应用内自更新

2.0 起自更新实现在 Rust 侧（`crates/downvid-shell/src/updater.rs`，校验与产物选择在
`crates/downvid-core/src/update.rs`）；1.x 的 Go 实现（`app/internal/update`）已随 2.0 清理删除。
客户端读静态清单选包，按平台/架构下载后校验 SHA-256 再安装：

| 平台 | 安装方式 |
| --- | --- |
| macOS | zip → `ditto` 解压 → 替换 `.app` → 重开 |
| Windows | NSIS 安装器 → 静默安装 → 重启 |
| Linux | AppImage → 替换文件本身 → 重开 |

deb / rpm / tar.gz 不做自动安装（需要包管理器，静默替换会破坏系统包数据库），
界面会退回「打开下载页」。

## 发布后可选：补充外部徽章

README 顶部目前有 Downloads / Release / Stars / License / Product Hunt。以下徽章需要**外部平台先满足条件**，
不要提前加上去（会显示成破损图片）：

| 徽章 | 条件 | 地址 |
| --- | --- | --- |
| [Trendshift](https://trendshift.io/repositories/180707) | 进入 Trendshift **Top 25** 后徽章 API 才会生成 | `https://trendshift.io/api/badge/repositories/180707` |

判断方法：访问徽章地址，返回 **200** 说明已可用、**404** 说明还没生成
（对照：已进榜的仓库返回 200）。加的时候同步更新 `README.md` 与 `README.zh-CN.md` 两份。

## 如何统计真实的下载量 / 装机量

**不要用 release 资源下载量的总和**——它同时被三种因素放大，会得出严重偏高的结论：

| 资源类型 | 是否代表装机 | 说明 |
| --- | --- | --- |
| 安装包产物（`.zip` / `.dmg` / `.exe` / `.AppImage` / `.tar.gz` / `.deb` / `.rpm`） | ✅ 近似代表 | 用户主动下载，macOS 的 zip 与 Linux 的 AppImage 同时用于自动更新 |
| GitHub API 的 release 请求 | ❌ 只是查询 | 网页、徽章、第三方工具都会请求；**客户端自更新已不再访问 API** |

> 自更新走的是 static 清单 + 产物直链，**没有** API 请求；
> 因此 release 资源下载量比旧架构时代更接近真实装机量。
> 但 macOS 的 zip 同时用于自动更新，想区分「新增」与「升级」只能结合 API 请求次数估算。

### 为什么不做客户端匿名统计

曾评估过上报匿名使用数据（装机 ID / 版本 / 平台 / 崩溃率）。**结论：不做**，原因：

- 上述 GitHub 公开数据已覆盖"多少人在用、用什么平台、多少人在升级"这几个最常问的问题
- 客户端统计**独有**的价值只剩活跃留存、版本分布与崩溃率；但项目当前装机量级（数百），
  样本不足以支撑有意义的留存分析
- 代价不小：需要一套接收端点（Worker 或自建）、首次启动的知情同意流程、隐私说明，
  以及"被怀疑偷偷统计"的信任成本
- 崩溃与卡顿类问题，靠 `userData/downvid.log`（见 troubleshooting）与 Issue 反馈已能定位

若将来装机量增长到需要真实留存数据，再重新评估——届时可用 Cloudflare Worker 收事件，
客户端默认开启但首次启动明示告知、设置内可关闭。

## 发布后哪些东西能改，哪些不能

| 操作 | 是否可行 | 说明 |
| --- | --- | --- |
| 给已发布的 Release 补充说明 | ✅ | 只改文本 |
| 上传额外的附件 | ✅ | 不影响既有清单，但**不要**覆盖清单 |
| 删除 Release | ⚠️ | 会让尚未更新的用户失去下载来源；如需撤回请发新版本 |
| 覆盖已发布的安装包 | ❌ | 文件变了但清单里的 `sha512` 没变，用户端会报校验失败 |
| 修改已推送的 tag | ❌ | tag 指向的产物与清单是配套的，改动会让老客户端更新失败 |

如果某个版本有严重问题，**不要删 Release、不要覆盖产物**，按下面的流程撤回。

## 撤回（Rollback）

### 应用有严重 bug

1. 立即在 Release 页面把问题版本标记为 pre-release（或编辑说明加上醒目警告）
2. 修复后发一个 `PATCH` 版本，例如 `1.3.1`
3. 由于清单里的版本号高于故障版本，已升级的用户会自动收到新版本

> 无法让用户"降级"：更新机制只识别更高的版本号。这是有意设计，避免用户被降级到存在安全问题的旧版本。

### 依赖清单（yt-dlp / ffmpeg）有问题

依赖清单落后或哈希失配会让用户端"下载即校验失败"。处理顺序：

1. 运行 `Update dependencies manifest` 工作流（或本地 `pnpm deps:manifest`）修正 `assets.gen.go`
2. 由于清单是**编译进边车**的，必须发一个新版本才能生效
3. 已经在故障版本上的用户，可在「设置 → 运行依赖」里手动指定自己安装的路径临时绕过

### 更新源不可用

自动检查只查询 **GitHub**。源不可用且没有找到新版时，界面显示
「无法确认」，不是「已是最新」。用户可：
- 在「设置 → 代理」配置代理后重试
- 直接前往 Releases 页面手动下载

下载锁定检查时选中的版本和产物；安装仍由各平台的安装逻辑完成。

### 换框架（兼容迁移）

存量客户端把「选哪个产物、怎么装」**编译在体内**，我们改不了它。所以换框架的那一版
（**2.0.0 已按本节执行**：`release.yml` 的 `build-tauri` 出 dmg / zip / tar.gz+deb，
清单生成带 `--manual-only`）必须是「只能手动下载」的：

1. **产物名换成不带框架名的一套**：`DownVid-<platform>-<arch>-<version>.<ext>`
   （原来写死的 `DownVid-Wails-*` 只作为过渡期的兼容名）。
2. **这一版只出「不能自动安装」的形态**，让存量客户端能报出「有新版本」但装不了：

   | 平台 | 允许的形态 | 禁止的形态（会被静默安装） |
   | --- | --- | --- |
   | macOS | `.dmg` | `.zip` |
   | Windows | `.zip` | `-installer.exe` |
   | Linux | `.tar.gz` / `.deb` | `.AppImage` |

   新旧两套命名都不例外：从 1.15.0 起客户端同时认得两套名字，只拦旧名等于没拦。

3. **生成清单时加 `--manual-only`**：一旦混进上表右列的形态，脚本直接失败。
   检测逻辑在 `scripts/lib/update-manifest.mjs` 的 `autoInstallable()`。

用户这一版看到的是「有新版本 → 打开下载页面」，自己下载安装。新客户端自带新名的
规则，之后的版本又能正常自动更新。

> 旧名兼容规则（`scripts/lib/update-manifest.mjs` 的 `legacyAutoInstallable()`，对应 v1 客户端体内的
> `wmlAssetRules`）要等确认存量用户已经过完这一版再删；
> 提前删掉的结果是那些用户连「有新版本」都看不到，而不是报错。

### 更新清单分发

更新只保留 GitHub：清单里的资产 URL 指向 GitHub Release 下载地址，客户端只读普通 HTTPS 直链。

- GitHub 清单：`website/updates/manifest.github.json`，随发布提交回 main；客户端从
  `downvid.yxxbc.bid`（Cloudflare Pages）读取，raw 作为兜底，都不经过 GitHub API。
- `.github/workflows/sync-mirrors.yml` 与 `scripts/sync-cnb-release.mjs` 已删除；
  Release 不再向 CNB 同步资产或清单。

> **Gitee 已于 1.15.1 移除**：仓库附件配额 1GB 被旧 Release 占满，`v1.15.0` 起资产上传稳定
> 400（`文件大小已超出仓库附件配额：1 GB`），清单停在 1.12.0。留在更新链路里只会让每次检查
> 多一次必然失败的请求。**CNB 也已移除**，旧设置里存着 `auto / cnb / gitee` 的用户会被回退到 `github`。

本地重算清单（哈希由本地产物算，不调 API；提交回 main 后客户端从域名 / raw 读取）：

```bash
pnpm gen:update-manifest \
  --version 1.8.0 --tag v1.8.0 --artifacts artifacts \
  --notes-file /tmp/release-notes.github.md \
  --out website/updates/manifest.github.json
```

## 依赖清单与发布的关系

`backend/internal/manifest/assets.gen.go` 里的 tag 与 SHA-256 是**编译进 Go 边车**的，因此：

- 更新清单**必须**重新构建并发版才能对用户生效，不存在"服务端热更新"
- CI 会跑 `pnpm deps:manifest:check`，清单落后于上游时会失败
- yt-dlp 建议跟随上游 nightly（站点修复及时）；ffmpeg-static 没有官方校验值，`pnpm deps:manifest` 会下载后自算（约 130 MB 流量）

## 分支与 CI

- `main` 未开启分支保护，维护者可直接推送；外部贡献建议走 PR
- 推送 tag `v*` 触发发布；推送 `main` 或开 PR 都会触发 CI（Go 测试 + 前端检查 + 静态校验 + 构建 + CodeQL + 依赖审查）
- `release.yml` 的 `permissions` 只申请 `contents: write`，不要在 job 内扩大权限
