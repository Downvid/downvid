# Project memory — /Users/mac/Projects/downvid

## Conventions

## Decisions
- [a] 更新通道自 65e40f4 起全部走 static 清单（GitHub/Gitee/CNB），客户端不再调 api.github.com；GitHub 清单 website/updates/manifest.github.json 必须由 release.yml 用本地产物生成并提交，不能手改。

## Pitfalls
- [a] Go 绑定测试里不要真的发起异步下载（StartDownload 成功即起 goroutine 写 OutputDir），TempDir 清理会竞态，Linux CI 报 directory not empty。

## Commands
- [a] 发版前必须先 `node scripts/gen-deps-manifest.mjs`：`pnpm deps:manifest:check` 会因 yt-dlp nightly 落后而让 release gate 失败。

## Notes
