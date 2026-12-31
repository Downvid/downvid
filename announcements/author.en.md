---
title: DownVid 2.0.0 is out — a new engine for the last day of 2026
date: 2026-12-31
signature: Black Cat
---

Today is the last day of 2026, and DownVid 2.0.0 is out.

This is an engine-swap release: the desktop shell moved from Wails (Go) to Tauri (Rust), and the backend core moved to Rust as well. Your interface and habits are unchanged — everything you know is still where it was.

## A few numbers you can follow

- **0**: settings, download history and the managed dependency directory keep the exact same paths. After upgrading it looks like your old setup — no reconfiguration, not a single history entry lost.
- **3**: three small helpers stay as they were (Go child processes): dependency detection and download, built-in Douyin / Kuaishou parsing (with local headless-browser fallback), and the plugin host. What already works well is not rewritten.
- **16**: 16 core modules rewritten in Rust (about 15k lines with the shell, 244 unit tests), plus 7 cross-check suites that force both implementations to answer the same question identically.
- **1024**: the repository now has 1024 automated tests (244 Rust + 415 Go + 226 frontend + 139 scripts) — every change has to keep them green.
- **398**: all 398 Chinese / English UI strings stay paired, not one missing.
- **38 MB**: the macOS installer, one dmg for both Apple silicon and Intel.
- **1**: upgrading from 1.15 takes a single manual download: check for updates → open the download page → install.

## What actually changed

- **The shell is now Tauri (Rust)**, and the backend core (parsing, downloads, history, settings, update check and download) is Rust too, aligned with the old behaviour.
- **Plugins, dependency downloads, update download and install** work in the new shell as before.
- **Bilingual changelog** — the app shows it in your language.
- **Cleaner update checks**: dead mirrors are gone; only the GitHub static manifest is read, one doomed request fewer.
- Platforms: macOS (.dmg), Windows (.zip), Linux (.tar.gz / .deb); Linux arm64 is not available in this release yet — we are working on it.

## This time we deliberately left auto-update off

Swapping engines is a big move, so we hand the choice back to you: 2.0.0 only shows "new version → open the download page", and you install it whenever it suits you. Once 2.0.0 is installed, auto-updates return for the releases after it.

The year went by fast. Thank you to everyone who used DownVid, reported issues, wrote plugins or sent PRs — even a single issue or a typo fix. If DownVid kept a video or two you wanted to keep for you in 2026, it did its job.

See you in 2027.

[GitHub](https://github.com/Downvid/downvid) · [Telegram group](https://t.me/downvidchat)
