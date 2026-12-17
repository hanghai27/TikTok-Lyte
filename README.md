# TikTok-Lyte

A lightweight, native desktop client for TikTok built with **Tauri v2 + Rust + TypeScript**.
It wraps the live TikTok web runtime in a hardened WebView2/WebKitGTK/WKWebView shell — no
re-implemented private API, ultra-low memory footprint, and hybrid H.264/FFmpeg media downloading.

Not affiliated with, endorsed by, or sponsored by TikTok Ltd. or ByteDance Ltd.

## Features

- **Live TikTok web runtime** — the site itself, not a clone. TikTok frontend updates ship
  to the app automatically on reload.
- **Single-instance & multi-window** — enforces one background instance (`tauri-plugin-single-instance`)
  with a single shared System Tray icon while letting you open, restore, and manage multiple
  independent TikTok windows (`main`, `window-*`).
- **H.264 (AVC) preview guard** — shields WebView2 from unsupported HEVC/AV1 black-screen stalls
  during playback while keeping raw TikTok feed metadata intact so the downloader can still
  access high-resolution/HEVC/AV1 formats.
- **Lyte Glass-Cyber HUD** — a floating stage-anchored pill that tracks the active post in the
  viewport and opens the native downloader (`Ctrl+Shift+D` shortcut also supported).
- **Native downloader window (`downloader.html`)** — original-resolution MP4, M4A audio (direct
  `music.playUrl` when available, otherwise FFmpeg AAC stream-copy), photo carousels
  (`JPG`/`WEBP`/`PNG`/`AVIF`/`HEIC`), and full-post bundles with `caption.txt` + `metadata.json`
  saved in `Downloads/TikTok-Lyte/`. Animated GIF export is intentionally not supported.
- **Ad & tracker filtering** — same-origin feed JSON scrubbing, sponsored-card DOM sweep,
  and cosmetic CSS hiding. Toggleable in Settings.
- **System tray** — show/hide all windows, open new window, always-on-top, feed shortcuts
  (For You / Following / Explore / Live / Messages / Upload), playback controls, media downloader,
  clear cache, quit.
- **Ultra-low memory & GPU buffer saver** —
  - Strips background Chromium/WebView2 overhead (`Translate`, telemetry, background networking).
  - Flushes detached & distant offscreen HTTP/HTTPS `<video>` decoder buffers (`preload='none'`
    + `load()` cleanup, preserving active MSE `blob:` streams) and releases decoded preview images.
  - On Windows, hiding windows to the tray pauses/mutes Core Audio sessions (with a crash-safe
    mute flag), suspends WebView2 (`TrySuspend`/`Resume`), and trims process-tree working sets
    (`EmptyWorkingSet`) when all TikTok windows are hidden.
- **Settings window** (`Ctrl+,` or tray menu) — zoom, always-on-top, close-to-tray, keep-awake,
  adblock, download folder, launch-at-startup, sync & update channels.
- **Sync & update checks** — optional remote manifest (`syncEnabled`) for forced reloads /
  minimum-version gates, plus an electron-updater-style `latest.yml` feed check.
- **OAuth popup handling** — Google/Apple/Facebook/Microsoft sign-in flows open in a dedicated
  popup window that closes automatically once login completes.

## Run

```bash
npm install
npm run tauri:dev      # dev build with Vite frontend build
npm run build          # typecheck + frontend + inject bundles
cargo build --manifest-path src-tauri/Cargo.toml   # debug binary
```

Requires **Node.js 20+** (CI runs Node 26), **Rust stable** (MSRV `1.77.2`), and the Tauri v2
system prerequisites for your OS (WebView2 is preinstalled on Windows 10/11). Windows installers
and the portable ZIP bundle FFmpeg (`GyanD/codexffmpeg` stable essentials); on macOS/Linux,
install FFmpeg on `PATH`. A standalone M4A `music.playUrl` can be saved directly without FFmpeg.

## Release

Releases are built by `.github/workflows/release.yml` on `v*.*.*` tags (or manual dispatch) across
three platforms:

- **Windows (`x86_64`)**: NSIS `-setup.exe`, `.msi` installer, standalone `-portable.exe`, and
  `-portable.zip` (bundled with `resources/ffmpeg.exe` from **GyanD/codexffmpeg** stable). Bare
  portable `.exe` uses FFmpeg beside the executable or on `PATH`.
- **macOS (Universal)**: Universal binary (`x86_64-apple-darwin` + `aarch64-apple-darwin` via `lipo`).
- **Linux (`x86_64`)**: Standalone binary built on Ubuntu 22.04 (GTK3 + WebKit2GTK 4.1).

All builds publish SHA-256 checksums (`checksums.txt`). FFmpeg is spawned directly by the Rust
backend (`std::process::Command`), so no broad Tauri shell-plugin permission is required.

Local packaging: `npm run tauri:build`.

## Project layout

```
src/
  adblock.ts             Page-world ad filtering and feed payload validation
  download-button.ts     Floating download HUD and viewport media targeting
  inject.ts              Main TikTok page injection entry point
ui/
  index.html             Splash screen entry
  settings.html          Settings window entry
  downloader.html        Standalone downloader window entry
  src/
    tools.ts             TikTok page engine, H.264 preview guard, media buffer lifecycle, React-fiber extraction
    downloader.ts        Native downloader page workflow & preview zoom/pan controller
    settings.ts          Settings window UI & persistence bridge
    splash.ts            Splash startup view
    global.d.ts          Typed contracts for browser globals and the Tauri bridge
  assets/brand.svg       Shared vector app mark
  css/                   Splash, Settings, and shared UI styles
src-tauri/
  src/lib.rs             Window lifecycle, WebView2 flags, navigation policy & IPC handlers
  src/main.rs            Desktop entry point
  src/error.rs           Error types
  src/commands/          Tauri command modules (`auth.rs`, `navigation.rs`, `mod.rs`)
  src/downloader.rs      Stable public facade and re-exports for downloader operations
  src/downloader/
    models.rs            Shared downloader data types
    urls.rs              URL parsing and TikTok CDN/host validation
    inspect.rs           Page payload and media inspection (zero-alloc HTML scan)
    ffmpeg.rs            FFmpeg path caching, codec probing, stream-copy muxing/extraction
    transport.rs         HTTP/curl process lifecycle and transfer progress
    metadata.rs          Caption and metadata sidecars
    auth.rs              Authenticated request cookie isolation
    storage.rs           Download paths and atomic file operations
    operations.rs        Public download orchestration & bundle mode
    tests.rs             Downloader regression tests
  src/audio.rs           Windows Core Audio mute/branding & process-tree PID enumeration
  src/webview_sleep.rs   WebView2 suspend/resume & OS working-set trimming (Windows)
  src/settings.rs        Validated settings storage
  src/sync.rs            Remote sync manifest and update feed checks
  src/tray.rs            System tray menu & shared window actions
  src/geometry.rs        Per-window clamping and DWM work-area calculations
  icons/                 `icon.png` and `icon.ico` (regenerate from `ui/assets/brand.svg` with `npm run icons`)
frontend/                Generated by `npm run build:app` (gitignored)
src-tauri/inject.js      Generated page-injection bundle from `npm run build:inject` (gitignored)
```

Keep source files grouped by responsibility. Do not split a module just to reduce line count, and do not merge modules with unrelated responsibilities just to reduce the raw file count. Remove a file only after checking static imports, dynamic imports, build inputs, Tauri configuration, capabilities, generated ACL references and runtime entry points.

## Maintaining compatibility with TikTok

TikTok's website and internal page data are controlled by TikTok and may change without notice. The app uses the live website rather than maintaining a private copy of TikTok's API, so compatibility work should be isolated at the page-data boundary:

1. Treat page globals, network payloads and React internals as untrusted, undocumented input. Keep them typed as `unknown` until validated with type guards.
2. Keep selectors, payload-shape fallbacks and extraction logic in the TikTok page engine; do not duplicate those checks in the downloader UI or Rust transport layer.
3. When an upstream change breaks extraction, capture a minimal sanitized fixture, add a regression test, and update only the affected adapter.
4. Run `npm ci`, `npm run build`, `cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check`, `cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets -- -D warnings` and `cargo test --manifest-path src-tauri/Cargo.toml --locked` before merging.
5. Run `npm run icons` only when `ui/assets/brand.svg` changes (and keep only `src-tauri/icons/icon.png` and `icon.ico`).
6. Review Tauri API/CLI/Rust version alignment with `npm run check:tauri-versions` before upgrading Tauri dependencies.

TikTok website changes cannot be guaranteed to self-repair automatically. Keep the compatibility boundary small and regression-tested so a future fix can be localized instead of changing the downloader, UI and native transport together.

## Security notes

- Remote navigation is allowlist-only: TikTok hosts, auth providers (Google/Apple/Facebook/
  Microsoft), and local schemes stay in-app; everything else opens in the OS browser.
- Non-HTTP(S) schemes (`file:`, `javascript:`, custom) can never navigate inside the webview.
- `settings_set` accepts a fixed key whitelist with per-key validation — the tiktok.com origin
  cannot plant arbitrary config.
- Local pages ship a strict CSP; media URLs are validated against TikTok CDN allowlists
  before any shell command runs.
- No telemetry. Diagnostics are opt-in (`diag!` logs in debug builds only).

## Legal Disclaimer

⚠️ **Legal Disclaimer:** TikTok-Lyte is an independent, unofficial open-source desktop client authored by [@hanghai27](https://github.com/hanghai27). It is not affiliated with, sponsored by, or endorsed by TikTok Ltd. or ByteDance Ltd. TikTok is a registered trademark of its respective owner.

The application is provided "as is" without warranty of any kind. Use it responsibly and in compliance with the TikTok Terms of Service and applicable laws in your jurisdiction. Downloading or redistributing TikTok content may be restricted by those terms; the authors accept no liability for how the software is used.

## License

MIT. TikTok is a trademark of its owner; this project ships no TikTok code.
