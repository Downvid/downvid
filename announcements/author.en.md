---
title: DownVid is moving to Tauri + Rust and needs contributors
date: 2026-12-15
signature: Black Cat
---

## We need your help

DownVid is migrating from Wails + Go to Tauri + Svelte + Rust while still improving Linux multi-architecture packaging, the plugin system, dependency installation, and auto-updates. The project needs new contributors to help finish this work — a small bug fix, a documentation update, or a single test makes a real difference.

## Areas where you can help

- **Rust migration**: move parsing, downloads, the plugin host, dependency management, and update installation into `crates/downvid-core`.
- **UI and UX**: Svelte frontend work, accessibility, i18n, and fixes to parsing and download flows.
- **Linux support**: packaging and verification for different distributions, architectures, and AppImage / deb / rpm / tar.gz builds.
- **Plugin ecosystem**: write site plugins, or improve the plugin host and developer documentation.
- **Docs and tests**: expand Chinese/English docs, reproduce issues, and add tests for existing logic.

## How to get started

You do not need to be a core maintainer first — pick up an Issue or open a PR on GitHub:

- Report issues or request features: [GitHub Issues](https://github.com/Downvid/downvid/issues)
- Contribute code or docs: [GitHub Pull Requests](https://github.com/Downvid/downvid/pulls)
- Read the development guide: [Development docs](https://github.com/Downvid/downvid/blob/main/docs/development.md)
- Write a site plugin: [Plugin development guide](https://github.com/Downvid/downvid/blob/main/docs/dev/plugins.md)

If you do not have time to write code, testing new releases, reporting bugs, improving docs, or sharing the project with others is equally valuable.
