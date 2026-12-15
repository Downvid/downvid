---
title: DownVid 正在迁移到 Tauri + Rust，需要贡献者
date: 2026-12-15
signature: Black Cat
---

## 我们需要你

DownVid 正在从 Wails + Go 迁移到 Tauri + Svelte + Rust，同时还在补齐 Linux 多架构打包、插件系统、依赖安装与自动更新等能力。项目目前非常需要新的贡献者一起把这些事情做完，哪怕只是一次小修复、一篇文档或一个测试都很有帮助。

## 可以参与的方向

- **Rust 迁移**：把解析、下载、插件宿主、依赖管理与更新安装等能力迁到 `crates/downvid-core`。
- **界面与体验**：Svelte 前端适配、无障碍、i18n，以及下载与解析流程的问题修复。
- **Linux 支持**：不同发行版、架构与 AppImage / deb / rpm / tar.gz 的打包与验证。
- **插件生态**：编写站点解析插件，或完善插件宿主与开发文档。
- **文档与测试**：补充中英文文档、复现问题、为已有逻辑补测试。

## 如何开始

不需要先成为核心维护者，直接来仓库认领 Issue 或提交 PR 即可：

- 查看问题与需求：[GitHub Issues](https://github.com/Downvid/downvid/issues)
- 提交代码或文档：[GitHub Pull Requests](https://github.com/Downvid/downvid/pulls)
- 阅读开发指南：[开发文档](https://github.com/Downvid/downvid/blob/main/docs/development.md)
- 编写站点插件：[插件开发指南](https://github.com/Downvid/downvid/blob/main/docs/dev/plugins.md)

如果暂时没时间写代码，也欢迎帮忙测试新版本、反馈问题、改进文档或推荐给需要的朋友。
