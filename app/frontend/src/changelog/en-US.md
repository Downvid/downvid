# Changelog

DownVid release notes.
New entries are maintained in both `CHANGELOG.md` (Chinese) and this file (English).
Older versions without an English translation fall back to Chinese in the app.
The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [2.0.0] - 2026-12-31

A framework-migration release: the desktop shell moves from Wails (Go) to Tauri (Rust) and the backend core moves to Rust, while the UI stays on the existing Svelte code. Go remains only in three child processes shipped with the app: runtime-dependency detection/download, built-in platform parsing with cookie handling, and the plugin host.

### Migration notes

**2.0.0 can only be installed by manual download — it will not auto-update.** This is intentional: old clients have "how to install" compiled in, and auto-installing a new-architecture package that way has not been verified on real machines. So this release only offers "new version → open the download page". Automatic updates resume from the release after 2.0.0 (update checking, verified downloads and installing a downloaded update are all implemented in the new shell).

- Settings, download history and the managed dependency directory keep the same paths and survive the upgrade.
- Which package to get: `.dmg` on macOS, `.zip` on Windows, `.tar.gz` or `.deb` on Linux (Linux arm64 is not available in this release).
- Upgrading from 1.15.x: open the app → check for updates → see 2.0.0 → open the download page and install manually.

### Changed

- **The desktop shell is now Tauri (Rust).** The backend core (parse pipeline, downloads, history, settings, update check and download) moved to Rust; the UI reuses the existing Svelte 5 frontend without a rewrite.
- **Three Go pieces remain as standalone child processes**: the dependency sidecar `downvid-deps`, built-in platform parsing (Douyin / Kuaishou + headless-browser fallback) with automatic cookie mode `downvid-parse`, and the plugin host `downvid-plugins`.
- **Artifact names drop the `Wails-` prefix**: `DownVid-mac-universal-<version>.dmg`, `DownVid-windows-x64-<version>.zip`, `DownVid-linux-x64-<version>.tar.gz` / `.deb`.
- **Removed the Gitee update source.** Only the GitHub static manifest remains (website domain → repo raw, in order); users who picked an old source are switched back to Auto.

### Added

- **Bilingual changelog with frontend parsing.** Added `CHANGELOG.en.md`; the app picks the changelog language from the current locale, and older untranslated versions fall back to Chinese. Parsing now happens in the frontend instead of a backend command.

## [1.15.0] - 2026-12-08

This release replaces the entire update-check pipeline; the rest are small fixes.

### Fixed

- **No more false "up to date" when one mirror responds first.** Automatic checks now compare the GitHub / Gitee / CNB sources in parallel; when some sources fail, the result is honestly reported as "could not confirm" and can be retried, instead of treating the earliest reply as the conclusion.
- **"Download update" uses the version that was just checked.** Previously the button checked for the latest version again; under network jitter it could find a newer version and download a package that did not match the prompt. It now locks onto the result of the same check and verifies SHA-256.
- **Progress events are no longer dropped during concurrent downloads.** With multiple tasks running, states such as "merging audio and video" could be lost, leaving the progress bar stuck on the final seconds.
- Versions that require manual installation (for example when the artifact form cannot self-replace) now give a direct download entry instead of doing nothing when clicked.

### Changed

- **Update checks no longer call the GitHub API.** All sources read the static manifest committed with releases: one normal HTTPS request, no longer consuming the unauthenticated GitHub API's 60 requests/hour quota (easy to hit behind a shared exit IP, after which it degrades to "could not confirm"), and checks are faster.
- **The website moved to downvid.yxxbc.bid** (Cloudflare Pages). The update manifest is read from the same domain, making it noticeably more reliable on networks in China; the old address remains as a fallback, and a check only fails when both are unreachable.

### Added

- Added the Telegram group entry to the About page and README.

### Migration notes

This release is a **required prerequisite** for the next (framework migration) release: it embeds the new artifact naming rules and static manifest in the client. If you skip it and install the next release directly, automatic updates will no longer work.

## [1.14.1] - 2026-12-06

This release does one thing: **a new computer with no development environment can install and use the app right away.**

### Fixed

- **Parsing YouTube on a new computer no longer asks users to install Node themselves.** On a fresh macOS install (no Homebrew, no Node), parsing YouTube showed "Node.js 22+ / Deno 2.3+ required", and nothing under "Runtime dependencies" could resolve it — effectively locking users out (#107). Deno is now in the dependency manifest: click it once under "Settings → Runtime dependencies" to download it, and it takes effect immediately; machines that already have Node keep the same behavior.
- **Missing dependencies no longer just show an English error.** If parsing fails because yt-dlp or Deno is missing, the error page now offers a "Download runtime dependencies" button; retry after installation. Before downloading, ffmpeg is also checked, and when merging tracks or converting audio to MP3 is required it likewise offers one-click installation instead of showing yt-dlp's `ffmpeg is not installed` verbatim. Missing-Deno parse errors now carry both the "missing dependency" and "runtime-unavailable" markers, so the guidance no longer points at "check cookies".
- **Downloading dependencies can no longer stick at "which package to choose".** On a macOS install without command-line tools, `python3 --version` opens the "install developer tools" dialog and waits forever; the probe had no timeout, so the UI stayed frozen. Now if no result arrives within 3 seconds, Python is treated as unavailable and it falls back to the yt-dlp package with its bundled interpreter.
- **Updated the runtime dependency manifest to yt-dlp 2026.12.06.003813.** The new version contains YouTube site fixes; if an older version is installed, click "Update" on that item in "Settings → Runtime dependencies".

### Changed

- Rewrote the installation docs to match the current probing rules: dependencies are only recognized in DownVid's managed directory or at manually specified paths, "system installation" is no longer shown, and Deno is documented.

## [1.14.0] - 2026-12-05

### Fixed

- **Douyin share links now parse without configured cookies.** Previously a short link redirected by the platform to the homepage immediately reported "login required"; now a temporary session in the local Chrome / Edge opens the same link and reads the playback URL after the platform performs its own redirect. The previously reported "[Douyin] Fresh cookies are needed" (#104) belonged to this category and now parses normally.
- **Download progress no longer gets stuck.** When video and audio download as two streams, the progress bar advances by overall progress; it no longer shows "video finished, stuck at 99%, audio has no progress, then suddenly complete". Switching streams and merging clear the previous stream's speed and remaining time; streams with unknown total size show downloaded bytes instead of 0%, and "connecting…" is shown between clicking download and the first byte.
- **Different formats at the same resolution no longer produce only one file.** 144P and 144P 60fps, or different codecs at the same resolution, previously computed the same filename; the platform treated it as "already exists" and reported success while only one file was kept. Filenames now include frame rate or format id.
- **Share links for the same video are deduplicated by video ID + artifact.** Short links and links with tracking parameters are no longer treated as two videos; changing quality, audio, or subtitle language still allows another download. Deduplication, history size, and media type remain correct after restart.
- **Re-downloading no longer gets slower over time.** Task resume files and history no longer store hundreds of KB of embedded thumbnails; a single write drops from about 350 KB to a few hundred bytes. Thumbnails in old history are compressed automatically on first open, shrinking the history file from nearly 1 MB to a few KB.
- **Pre-parse and pre-download waits are noticeably shorter.** Browser cookie snapshots were never generated because the cleanup order was reversed, causing the browser cookie database to be decrypted every time; snapshots are now generated normally, and parsing results from history are reused for 20 minutes (saving 6–10 seconds on YouTube).
- **Download acceleration is more stable.** YouTube connections are capped at 8: higher values are not faster and only trigger throttling, showing up as "speed drops after a few seconds and ETA jumps around". Speed and ETA also distinguish "not sampled yet" from "actually stopped" instead of showing stale values.
- Selecting the CNB update source in settings is no longer silently reverted to "Auto"; the dependency mirror allowlist now matches the real mirror table.
- Corrupt history files and settings write failures now show explicit warnings (including backup paths) instead of appearing as "the list is empty" or "settings were not saved".

### Changed

- "Author note" is now one-way synced from the repository root `announcements/` to the embedded copy, with `pnpm sync:announcements --check`. Previously the two copies drifted apart: the root stayed at an older version while remote took priority, so users always saw the old announcement.
- Reworked the README: live badges, feature overview, per-architecture download table, and current UI screenshots.
- Release body simplified to "What's Changed + badges + architecture download table"; mirror entries are now provided inside the app.
- Reorganized the About page to fit on one screen and stopped showing historical changelogs there; simplified the home screen and grouped download activity by 30 / 90 / 365 days.
