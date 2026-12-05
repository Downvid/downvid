---
title: v1.14.0 已发布：抖音短链、下载进度与判重都修好了
date: 2026-12-06
signature: Black Cat
---

## 这一版修了什么

v1.14.0 是一次以「把旧账清干净」为主的更新，几个长期被反馈的问题都处理了：

- **抖音分享短链不再要求配 Cookie**：改用本机 Chrome / Edge 的临时会话完成解析，直接粘分享文案就能下。
- **下载进度不再卡在 99%**：视频与音频两条流按整体推进，速度与剩余时间也不会再冻住。
- **同分辨率的不同格式不再只出一个文件**：144P 与 144P 60fps 会分别命名。
- **判重按「视频 ID + 产物」**：同一条视频的短链不再被当成两条，换清晰度仍可继续下。
- **重新下载不再越点越慢**：历史与任务恢复文件不再内嵌几百 KB 的封面。

## 有问题欢迎随时提 Issue 或 PR

使用过程中如果遇到解析失败、下载异常、新站点支持需求，或者有体验上的改进建议，欢迎直接去仓库提交 **Issue** 或 **PR**——我最近维护响应都很快的，看到就会第一时间跟进处理。

- 提交问题或建议：[GitHub Issues](https://github.com/Downvid/downvid/issues)
- 贡献代码或插件：[GitHub Pull Requests](https://github.com/Downvid/downvid/pulls)

## 也欢迎自己写插件

站点解析已经支持独立插件系统，几十行 JavaScript 就能让 DownVid 认识新站点；断点续传、并发分块与进度显示仍由主程序统一负责。详细协议与示例见：

[插件开发指南](https://github.com/Downvid/downvid/blob/main/docs/dev/plugins.md)
