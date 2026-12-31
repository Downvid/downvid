# 状态管理

> 从 `AGENTS.md` 拆出，已随 2.0 清理同步。

| 状态 | 位置 |
|------|------|
| 应用状态（解析结果 / 任务队列 / 弹窗） | `app/frontend/src/lib/store.svelte.ts`（Svelte 5 runes 单例） |
| 用户设置 | `userData/settings.json`；桌面端入口 `crates/downvid-core/src/settings.rs`，Go 侧（CLI / 无头服务）入口 `app/internal/settings/settings.go`；前端映射在 `app/frontend/src/lib/settings.ts` |
| 下载历史 | 桌面端 `crates/downvid-core/src/history.rs`，Go 侧 `app/internal/history` → `~/.downvid/download-history.json`（原子写） |
| 运行依赖 | 桌面端经 `crates/downvid-shell/src/deps.rs` 走 `downvid-deps` 边车；Go 侧是 `app/internal/deps` |
| 更新 | `crates/downvid-shell/src/updater.rs`（检查 / 下载纯逻辑在 `crates/downvid-core/src/update.rs`） |

**所有后端调用必须经 `app/frontend/src/lib/backend.ts`**：浏览器预览没有 Tauri 运行时，
直接调 `__TAURI_INTERNALS__.invoke` 会抛错，换传输层时也只需要改这一处。

## 更新源

检查与下载的纯逻辑在 `crates/downvid-core/src/update.rs`；各平台的安装（自替换 / 静默安装）
在 `crates/downvid-shell/src/updater.rs`。1.x 的 `app/internal/update`（wmlUpdate 发现 / 下载 +
原生安装）已随 2.0 清理删除。

- 更新只走 **GitHub**：读取 static 清单，比较当前平台可用的版本。源不可用且没有发现新版时，
  返回「无法确认」，不报「已是最新」。
- 不调 API：客户端只发普通 HTTPS GET 读清单，再按清单里的直链下载。
  不消耗 GitHub 未认证 API 的 60 次/小时配额，也不会因为 403 退化成「无法确认」。
- 检查结果和下载计划只保存在当前进程。下载使用同一次检查选定的产物；过期或已使用的计划需要重新检查。
- GitHub：`Downvid/downvid`；`website/updates/manifest.github.json` 提交在仓库里，
  `release.yml` 用本地产物算哈希后生成。客户端按 **域名 → 本仓库 raw → 个人号 raw** 三条地址
  顺序回退（第三条为仓库迁移预留）。
- **Gitee 已移除**（1.15.1）：附件配额 1GB 被旧 Release 占满，资产传不上去，清单停在 1.12.0。
- **CNB 已移除**：不再上传资产、不再同步源码，也不再有 `manifest.cnb.json`。
- 旧的 `auto / cnb / gitee / jsdelivr / ghproxy / website` 源已移除；`NormalizeSource`
  把旧设置值统一回退 `github`。

---
