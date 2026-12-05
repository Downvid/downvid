---
title: v1.14.0 is out — Douyin short links, progress and dedupe all fixed
date: 2026-12-06
signature: Black Cat
---

## What changed in this release

v1.14.0 is mostly about clearing long-standing bugs that kept being reported:

- **Douyin share links no longer need cookies**: parsing now uses a temporary session of your local Chrome / Edge, so pasting a share message just works.
- **Progress no longer sticks at 99%**: video and audio streams advance as one overall percentage, and speed / ETA no longer freeze.
- **Formats that share a resolution no longer collapse into one file**: 144P and 144P 60fps are named separately.
- **Dedupe is keyed on video ID + variant**: short links to the same video are no longer treated as two, and picking another quality still works.
- **Re-downloading no longer gets slower each time**: history and task restore files no longer embed hundreds of KB of cover images.

## Feel free to open an Issue or PR

If you run into parsing errors, download issues, want support for a new site, or have ideas to make DownVid better, please open an **Issue** or **PR** on GitHub — I've been actively maintaining the repo with quick turnaround lately and will follow up promptly.

- Report bugs or request features: [GitHub Issues](https://github.com/Downvid/downvid/issues)
- Contribute code or fixes: [GitHub Pull Requests](https://github.com/Downvid/downvid/pulls)

## Writing a plugin

DownVid also supports an isolated plugin system — a few dozen lines of JavaScript can add support for a new site while resume, concurrent chunks, and progress tracking continue to work natively. See the guide:

[Plugin development guide](https://github.com/Downvid/downvid/blob/main/docs/dev/plugins.md)
