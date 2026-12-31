# 仓库规范

面向维护者与贡献者的操作规范。**目标是让改动可预测、可回滚、可审计**——本项目的安装包会分发到用户机器上并长期存活，因此"发布之后再发现问题"的代价很高。

相关文档：[发布流程](./release.md) · [贡献指南](../CONTRIBUTING.md) · [安全政策](../SECURITY.md) · [架构说明](./architecture.html)

## 1. 分支

| 类型 | 命名 | 用途 |
| --- | --- | --- |
| 功能 | `feat/<简述>` | 新功能 |
| 修复 | `fix/<简述>` | Bug 修复 |
| 文档 | `docs/<简述>` | 仅文档 |
| 重构 | `refactor/<简述>` | 不改行为的结构调整 |
| 杂项 | `chore/<简述>` | 构建、依赖、CI |
| 安全 | `security/<简述>` | 安全修复（**先走私密报告渠道**） |

- 分支名用小写与连字符，避免中文与空格
- 合入后删除分支

`main` **没有**开启分支保护，维护者可直接推送。下面的分支与 PR 规范是**给外部贡献者的建议流程**，维护者本人不受约束：

- 维护者可以直接提交、直接推送 `main`（文档、依赖清单、CI 配置等改动尤其适合直接推）
- 外部贡献者请走 PR，便于评审与追溯
- 单个改动拆成多个提交、每个提交独立可理解，比"是否走了 PR"更重要

## 2. 提交信息

遵循 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/)，**正文用中文**。

```
<type>(<scope>): <简述>

<可选正文：为什么这么改，而不是改了什么>
```

### type

`feat` `fix` `docs` `refactor` `perf` `test` `build` `ci` `chore` `revert` `security`

### scope（按目录/模块）

| scope | 对应区域 |
| --- | --- |
| `deps` | 运行依赖（探测/下载/清单） |
| `download` | 下载链路与解析分发 |
| `parser` | 各平台解析器 |
| `updater` | 应用内更新 |
| `cookies` | Cookie 读取与策略 |
| `ui` | 渲染进程界面 |
| `backend` | Go 依赖边车 |
| `ci` / `build` | 工作流与构建配置 |
| `release` | 发布流程与产物 |

### 示例

```
fix(cookies): macOS 上解析失败 EEXIST
feat(deps): 缺依赖时弹一键下载引导
refactor(download): 拆分直链与 yt-dlp 两条路径
```

**破坏性变更**：在 type 后加 `!`，并在正文用 `BREAKING CHANGE:` 说明影响与迁移方式。这类改动同时要求 `MAJOR` 版本号（见 [发布流程](./release.md#版本语义)）。

### 协作提交署名

每次协作提交（含发版提交）都在中文正文之后追加以下固定页脚。
生成署名与 Git trailers 之间保留空行，四条 `Co-Authored-By` 连续写在末尾。
维护者使用公开的 GitHub noreply 地址，不使用个人邮箱。

```text
🤖 Generated with [Zeroth](https://zeroth.yxxbc.bid)

Co-Authored-By: Black Cat <203426472+yxxbc@users.noreply.github.com>
Co-Authored-By: Codex <codex@openai.com>
Co-Authored-By: Claude Code <noreply@anthropic.com>
Co-Authored-By: Zeroth <275372757+zerothbot@users.noreply.github.com>
```

## 3. PR 流程

1. **开 PR 前先自查**

   ```bash
   (cd app && gofmt -l . && go vet ./... && go test ./...)
   (cd backend && gofmt -l . && go vet ./... && go test ./...)
   pnpm --dir app/frontend check
   pnpm test
   pnpm deps:manifest:check
   ```

2. **PR 描述**填全：改动说明、改动类型、测试方式、关联 Issue
3. **CI 通过**：类型检查、Go 测试、打包校验、CodeQL、依赖审查。**首次向仓库引入新工作流时**，注意 CodeQL / Dependency Review 只在 GitHub 侧运行，需要先在 Actions 页面确认结果
4. **评审**：`.github/CODEOWNERS` 中列出的路径会**自动请求**对应维护者评审。这只是提醒机制，不阻断合入
5. **合入方式**：维护者可 squash merge 或直接推 `main`；外部 PR 请保持 commit 标题符合 Conventional Commits

### 评审要点

- 是否碰到 [§5 改动落点清单](#5-改动落点清单) 中的"多处必须同步"？
- 是否改变用户可见行为？需要的话有没有更新 CHANGELOG 与文档？
- 是否引入新的运行时依赖？新增依赖需说明理由与替代方案
- 是否影响已发布客户端的升级能力？（产物命名、清单格式、仓库地址）

## 4. Issue 处理

### 标签体系

| 标签 | 含义 |
| --- | --- |
| `bug` | 确认的缺陷 |
| `enhancement` | 功能请求 |
| `parse-error` | 平台解析失败（模板：`parse_error.yml`） |
| `setup` | 安装/环境问题（模板：`setup_issue.yml`） |
| `deps` | 运行依赖相关（探测/下载失败） |
| `updater` | 更新相关 |
| `needs-info` | 等待提问者补充信息 |
| `good first issue` | 适合新贡献者 |
| `duplicate` / `wontfix` | 关闭原因 |

### 处理约定

- **先复现再定性**：解析类问题必须拿到原始链接（可要求私下提供）
- **必须索取日志**：`userData/downvid.log` 是诊断打包应用问题最快的途径，`bug_report.yml` 已内置该提示
- **依赖类问题**先让用户去「设置 → 运行依赖」点重新检测——界面会显示探测到的路径与来源
- 超过 14 天无回复且缺 `needs-info` 信息的，可关闭并标注
- 关闭时说明原因与替代方案，不要静默关闭

## 5. 改动落点清单

**这是最容易出错的部分**：以下几个地方是手工维护的多处同步，漏改会静默失败（不报错、功能不生效）。

### 新增前端可调用的后端能力

三处必须同时改，否则静默失败：

| # | 文件 | 改动 |
| --- | --- | --- |
| 1 | `crates/downvid-shell/src/main.rs` 或对应模块 | `#[tauri::command]` 命令并在 `generate_handler!` 注册；业务规则在 `crates/downvid-core` |
| 2 | `app/frontend/src/lib/backend.ts` | 适配成前端要的形状（唯一调用入口） |
| 3 | `app/frontend/src/lib/types.ts` | 与 Rust 结构体的 serde 字段 **逐字一致** |

> 组件里**不要**直接调 Tauri 命令（`__TAURI_INTERNALS__.invoke`）：浏览器预览没有 Tauri 运行时，会直接报错。

### 新增广播事件（Rust → 前端）

1. Rust 侧 `app.emit("event", data)`（`crates/downvid-shell/src/main.rs` 或对应模块）
2. `app/frontend/src/lib/backend.ts` 订阅并返回 unsubscribe 闭包
3. 事件名与 payload 形状写进 `app/frontend/src/lib/types.ts`
4. 订阅方必须在组件卸载时调用 unsubscribe

### 改用户设置形状

设置存在 `<dataDir>/settings.json`；桌面端唯一入口是 `crates/downvid-core/src/settings.rs`，Go 侧（CLI / 无头服务）唯一入口是 `app/internal/settings/settings.go`：

1. 新字段只许新增，读取时用默认值补齐
2. 删除或重命名字段属于 **MAJOR** 变更（见 [发布流程](./release.md)）
3. 前端映射同步更新 `app/frontend/src/lib/settings.ts` 与 `app/frontend/src/components/SettingsView.svelte`
4. `app/frontend/scripts/check-settings-write.mjs` 会拦住绕过入口直接写设置

### 改运行依赖（yt-dlp / ffmpeg / ffprobe / aria2c）

1. 新增依赖种类 → `backend/internal/runtime`（`Kinds`、`Optional`、候选路径）与 `shared/acceleration.ts` 的 `DEP_KINDS`
2. 改下载源或版本 → **只改** `scripts/gen-deps-manifest.mjs` 的资产表，然后 `pnpm deps:manifest` 生成清单
3. 若新增平台，需同时补：清单资产表、`crates/downvid-shell/build.sh` 的目标列表、`release.yml` 的构建矩阵

### 改发布产物

见 [发布流程 · 产物命名契约](./release.md#产物命名契约)。**产物名一旦发布即不可更改**，改名会让存量用户无法自动更新。

### 改产品官网

`website/` 是 **index.html + styles.css + app.js 三个本地文件**（无构建、零依赖），由 Cloudflare Pages 的
Git 集成从 `main` 直接发布，中间没有构建步骤。引用的仓库资源、中英词条、配色都是手抄/硬写的，
改完必须跑 `pnpm lint:website`。
详见 [`website/README.md`](../website/README.md)。**不要**恢复 `pages.yml`（仓库未启用 Pages）。

### 触碰更新逻辑

更新逻辑在 `crates/downvid-core/src/update.rs`（检查 / 下载）与 `crates/downvid-shell/src/updater.rs`（安装），
受 CODEOWNERS 保护。改动前请确认：

- 老版本客户端还能读到 Release 产物列表吗？
- 校验值（`sha512` / GitHub `digest`）还和实际文件一致吗？
- macOS 替换 `.app`、Windows 静默安装、Linux 替换 AppImage 三条路径是否都还成立？

## 5.1 跨平台构建的三个坑

Windows runner 与 macOS/Linux 的默认环境差异很大，以下三点都已真实踩过：

1. **`process.platform` 不是 `GOOS`**。Node 用 `win32`，Go 用 `windows`，
   直接透传会报 `unsupported GOOS/GOARCH pair win32/amd64`。
   macOS/Linux 只是两个名字恰好一致，因此本地与 CI 的 ubuntu/macos job 都发现不了。
2. **默认 shell 不同**。Windows 上是 PowerShell：`/tmp` 会被解析成 `D:\tmp`，
   `test ! -s` 等 POSIX 断言不成立。需要 POSIX 语义的步骤显式声明 `shell: bash`。
3. **换行符**。Windows 默认 `core.autocrlf=true`，检出源码会变成 CRLF，
   而 CRLF 不是 `gofmt` 的输出格式——`gofmt -l` 会把**每个** Go 文件都判为未格式化。
   已由仓库根部的 `.gitattributes`（`* text=auto eol=lf`）统一，不要删除该文件。

**因此：CI 里任何新增的构建/检查步骤，必须先在本地以"非宿主平台"的语义复现一遍**
（例如交叉编译到 `win32`、用 `core.autocrlf=true` 检出），不能只核对 YAML 语法。

## 6. 废弃（deprecation）流程

移除用户可见的能力必须分步，不能一步到位：

1. **标记废弃**（`MINOR`）：文档与界面标注"将于 x.y 移除"，保留功能
2. **发警告**（`MINOR`）：运行时/日志给出替代方案的提示
3. **移除**（`MAJOR`）：CHANGELOG 的 `### 移除` 段落写明替代方案

例：移除 `pnpm download-deps` 脚本时，先把它替换为提示信息，再在下个 MAJOR 移除。

## 7. 文档要求

改动以下内容时**必须**同步文档：

| 改动 | 需更新的文档 |
| --- | --- |
| 新增/修改后端绑定方法或广播事件 | `docs/architecture.html` |
| 改依赖来源或解析顺序 | `AGENTS.md`、`CLAUDE.md`、`docs/troubleshooting.md` |
| 改构建/发布步骤 | `docs/release.md`、`docs/build-from-source.md`、`README.md` |
| 新增设置项 | `README.md` 的常见问题、`docs/faq.md` |
| 用户可见的行为变化 | `CHANGELOG.md` 的 `## [Unreleased]` |

> `AGENTS.md`（中文速查）与 `CLAUDE.md`（英文对应版）是**同一份知识的两个语言版本**，改动其一时必须同步另一份。

## 8. 依赖引入原则

- 优先标准库与已有依赖；新增运行时依赖需在 PR 中说明体积与替代方案
- 前端依赖打进 `dist/`，体积直接影响安装包——避免为了单个工具函数引入整个库
- 必须通过 `dependency-review`（高危拦截、许可证白名单：MIT / ISC / Apache-2.0 / BSD / 0BSD / Unlicense / CC0 / Python-2.0 / MPL-2.0）
- Go 侧车**刻意只用标准库**：它会被交叉编译成 5 个平台的二进制打进安装包，引入第三方库会显著影响可审计性

## 9. 代码风格

- 前端：TypeScript 严格模式（`strict` + `noUnusedLocals` + `noUnusedParameters`，未使用的 import / 参数会让构建失败）
- Go：`gofmt`（CI 会检查）+ `go vet`
- 没有 ESLint / Prettier。**不要引入**——格式化差异会污染历史 diff

### 测试范围

| 层次 | 手段 |
| --- | --- |
| Go 核心纯逻辑 | `app/internal/*/**_test.go`，`go test ./...` |
| Go 侧车纯逻辑 | `backend/internal/*/**_test.go`，`go test ./...` |
| 前端纯逻辑 | `app/frontend/src/lib/*.test.ts`，`pnpm --dir app/frontend test` |
| 契约与脚本 | `tests/*.test.ts`，`pnpm test` |
| 架构边界 | `pnpm lint:boundaries`（internal 包之间零依赖） |
| 官网静态约束 | `pnpm lint:website`（引用资源、中英词条、配色、产物名） |
| 跨模块类型一致 | `pnpm --dir app/frontend check`（svelte-check） |
| 真实行为 | 手工验证（下载、更新、依赖安装） |

`pnpm test` 刻意只覆盖**纯函数**：格式去重、进度行解析、yt-dlp 参数组装、更新源降级、
官网分发逻辑。依赖 DOM 或需要真的起子进程的部分不在这一层——那类问题靠
svelte-check、契约校验与真机验证来拦。

新增测试请**针对曾经出过问题的分支各留一个用例**，而不是追求覆盖率数字。
写完请做一次变异验证（把被测逻辑改坏，确认用例会失败）——不会失败的测试等于没有测试。

- UI 文案、注释、commit body **一律中文**，与现有风格一致
- Svelte 组件用 `<script lang="ts">` + runes
- 注释解释**为什么**，不复述代码在做什么
