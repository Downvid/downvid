# CLAUDE.md — DownVid developer quick reference

For anyone (or any AI) changing code in this repo. **This is an index, not a manual**:
details live in `docs/`, and only what would make you change the wrong thing is here.

How these docs are written: [`docs/doc-standards.md`](docs/doc-standards.md).

## Scope

Stay inside this repository: read the code, make the change, run the checks.
Do not expand a task into open-ended research.

When external information is genuinely required, say what you need and why first,
then consult the smallest source that answers the question.

## Before you call it done (the most important section)

**Passing the checks is not the same as getting it right.** Answer these three
questions first, then run the commands:

1. **What did I add?** Elements, buttons, decoration that were not there before?
2. **What did I miss?** Did I compare item by item against the original, or just
   glance at a screenshot?
3. **Where did I cut corners?** A generic widget standing in for a hand-built one,
   emoji standing in for icons, a hard-coded value standing in for something
   responsive?

For interface work the acceptance bar is **every element of the original, one by one** —
not "the screenshot looks about right".

## Quick start

Architecture: Rust core (`crates/downvid-core`) + Tauri desktop shell (`crates/downvid-shell`) + Svelte 5 frontend;
Go remains in three child processes (dependency sidecar `backend/`, built-in parser `app/cmd/downvid-parse`,
plugin host `app/cmd/downvid-plugins`), plus the CLI (`app/cmd/downvid`) / headless server
(`app/cmd/downvid-server`) entry points and the 14 `app/internal/*` packages.
The 1.x Wails shell and the migrated Go packages were deleted in 2.0.

```bash
pnpm install
pnpm --dir app/frontend install   # a separate package, not in the root workspace
bash crates/downvid-shell/build.sh # Tauri end-to-end build (three Go sidecars -> bundle)
```

Requires Node ≥ 22, pnpm ≥ 8, Go ≥ 1.27.3, Rust ≥ 1.85; the Tauri CLI comes from the `@tauri-apps/cli` devDependency.
yt-dlp / ffmpeg / deno need **no** pre-install; see [`docs/dev/runtime-deps.md`](docs/dev/runtime-deps.md).

Dependency detection, built-in parsing and the plugin host run as Go child processes (`crates/downvid-shell/build.sh` bundles them
as sidecars); without them the shell falls back to degraded paths and the UI says "detection program missing".

## Verification commands

```bash
(cd app && gofmt -l . && go vet ./... && go test -shuffle=on ./...)
(cd backend && gofmt -l . && go vet ./... && go test -shuffle=on ./...)
pnpm --dir app/frontend check        # svelte-check
pnpm --dir app/frontend test         # frontend pure-logic tests
pnpm test                            # root tests
pnpm --dir app/frontend check:dedupe # click-level dedupe QA (needs dev server)
pnpm --dir app/frontend check:progress # progress events QA (needs dev server)
pnpm --dir app/frontend check:quality  # filename disambiguation QA (needs dev server)
pnpm lint:i18n:app
pnpm lint:boundaries                 # G1: app/internal packages must not import each other
pnpm lint:docs                       # this file <-> AGENTS.md <-> code
pnpm lint:appicon                    # appicon.png is still ours (don't lose or replace the icon source)
cargo fmt --all -- --check && cargo clippy -p downvid-shell --all-targets -- -D warnings
cargo test -p downvid-core -p downvid-shell
```

Four test layers: Rust core, Tauri shell, Go child processes, frontend pure logic. Details in
[`docs/dev/testing.md`](docs/dev/testing.md).

**Mutate the code after writing a test**: break the logic under test and confirm the
test fails. A test that only checks one point often survives mutation — every branch
needs an input that can fail.

## Project layout

| Path | Contents |
| --- | --- |
| `app/internal/*` | Go core, 14 packages, **zero dependencies on each other** (shared by the CLI / headless server / three child processes) |
| `app/cmd/*` | CLI (`downvid`), headless server (`downvid-server`) and the three sidecar entry points (`downvid-plugins` / `downvid-parse`) |
| `app/frontend/` | Svelte 5 frontend, embedded into the binary |
| `backend/` | Dependency sidecar (detects + downloads yt-dlp/ffmpeg/aria2/deno) |
| `shared/` | Contracts shared by the frontend and the scripts |
| `website/` | Product landing page |
| `scripts/` | Validation / generation / release scripts |
| `crates/` | Rust core (`downvid-core`) + Tauri shell (`downvid-shell`); the shipping implementation since 2.0, see [`docs/dev/rust-migration.md`](docs/dev/rust-migration.md) |

`app/internal/*` packages must not import each other (`pnpm lint:boundaries` checks it).
That is the property worth protecting: every package tests and replaces on its own.

## Change checklist

The parts that fail silently. Each points at the detail doc.

### Adding a backend capability / broadcast event

The frontend may call backend code **only** through `app/frontend/src/lib/backend.ts`;
do not invoke Tauri commands directly inside components. Field names are a literal contract:
`app/frontend/src/lib/types.ts` and the Rust serde fields must match.
Commands are registered in the command layer under `crates/downvid-shell/src` and forwarded to `crates/downvid-core`.
See [`docs/dev/frontend.md`](docs/dev/frontend.md).

### Changing settings / UI copy

- Settings have one entry point, `app/internal/settings/settings.go`, persisted to
  `userData/settings.json`: **add only**; removing or changing a field is MAJOR
- Copy lives in `app/frontend/src/lib/i18n.svelte.ts`; Chinese and English must pair
- `t()` is reactive: **do not evaluate it at module top level**

### Changing runtime dependencies

Detection belongs to `backend/`; **do not write a second candidate-path table** in
`app/internal/deps`. To change a download source or version, edit only
`scripts/gen-deps-manifest.mjs`, then run `pnpm deps:manifest`.
See [`docs/dev/runtime-deps.md`](docs/dev/runtime-deps.md).

### Changing release artifacts

Artifact names start with `DownVid-` (e.g. `DownVid-mac-universal-<version>.dmg`) and appear in **four places**
(`release.yml`, `verify-release.mjs`, `website/app.js`, `gen-release-notes.mjs`); changing one means changing all.
`pnpm lint:website` compares the website side. 2.0 is the framework-migration release: the manifest is generated
with `--manual-only` and only dmg / zip / tar.gz / deb are produced.

### Changing repo coordinates

Single source of truth is `shared/app.ts`; `pnpm sync:repo` checks it.

### New or rewritten modules

A file with ≥15% (and ≥8 lines) taken verbatim from upstream Videdown must be listed in
`scripts/data/provenance/registry.json`, or `pnpm audit:provenance` fails.

## UI conventions

- `app/frontend` is a **separate package** (not in the root pnpm workspace): install with
  `pnpm --dir app/frontend install`, type-check with `pnpm --dir app/frontend check`
- All interface copy goes through `t('key')`; no literal Chinese in components
- **Tailwind v4** (CSS-first, no `tailwind.config.js`), semantic colour tokens in the
  `@theme` block of `app.css`
- **Use semantic tokens, never raw hex**
- Icons: general icons use `Icon.svelte` (Material Symbols font names);
  **brand icons get their own SVG component**, never a generic stand-in
- No router: `App.svelte` switches views by conditional rendering

## Download architecture essentials

- **Parse speed depends on the yt-dlp form**: zipapp 0.4s vs PyInstaller 10s;
  Linux/macOS use the zipapp
- **Two independent download paths**: `direct.go` (Douyin/Kuaishou direct URLs) and
  `run.go` (spawn yt-dlp)
- **Pause must kill the whole process tree**: `detached: true`, then signal `-pid`
- **The parse cache needs a record cap**: each entry holds a whole info JSON
- **Dedupe uses `videoId + variantKey`, never the URL**: the same video's short links
  and share URLs with `si` differ every time; the rule lives in
  `app/frontend/src/lib/identity.ts`, persisted in `internal/history.Record`.
  One copy per variant, but a different quality/mode/subtitle language must pass

See [`docs/dev/download.md`](docs/dev/download.md).

## Plugin system

- **A plugin answers "what is this", nothing more**: it returns metadata and a direct
  URL; bytes are still fetched by `internal/fetch` / `internal/download`, so resume,
  concurrency and progress need no rewrite
- **`app/internal/pluginhost` is the only package importing the third-party plugin
  runtime**, which keeps `internal` packages dependency-free of each other
- **`playback` must be `downvid-parser`**: the host uses it to tell this project's
  parser plugins from other MyGo ecosystem plugins (`stream`, different `resolve`)
- **Returning `null` means "not mine"** and is a normal path; throwing marks that one
  plugin as broken and must not affect the others
- **Results are validated**: empty title, no formats, or a non-http(s) direct URL is an
  error -- fail rather than guess

See [`docs/dev/plugins.md`](docs/dev/plugins.md).

## Cross-platform build traps

The three most common:

1. **`process.platform` is not `GOOS`** (`win32` vs `windows`)
2. **The Windows runner defaults to PowerShell**, so `/tmp` resolves to `D:\tmp`
3. **Line endings**: `.gitattributes` normalises to LF — **do not delete that file**

See [`docs/dev/cross-platform.md`](docs/dev/cross-platform.md).

## Notes

- Tauri's compile time (`tauri::generate_context!`) requires the `frontendDist` directory to exist.
  Run `bash app/scripts/prepare-embed-dir.sh` before `cargo` / `tauri` to create the placeholder
  directory (the `rust.yml` shell job does exactly this).
- `crates/downvid-shell/build.sh` must first compile the three Go child processes into
  `crates/downvid-shell/binaries/` so Tauri's `externalBin` can find them; version and build date
  are injected through `DOWNVID_APP_VERSION` / `DOWNVID_BUILD_DATE`.
- **All UI copy, comments and commit bodies are in Chinese**
- Branches `feat/…` `fix/…` `docs/…` `chore/…`, Conventional Commits
- Include the fixed credits and Zeroth footer in each collaborative commit; see
  [commit messages](docs/standards.md#2-提交信息).
- **Never reveal local privacy, sensitive information or network environment**
- With no release planned, keep `package.json` at the last released version and record
  changes under `[Unreleased]`
