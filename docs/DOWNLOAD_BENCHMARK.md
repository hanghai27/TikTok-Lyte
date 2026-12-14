# Downloader benchmark

This benchmark measures the production `curl_download_file` helper, including the same URL validation, curl options, retry policy, response checks, and temporary-file write path used by the desktop app.

It is opt-in because it requires a reachable direct media URL and network access. It is deliberately excluded from normal CI so builds remain deterministic and do not depend on TikTok or a third-party CDN.

## Run

PowerShell:

```powershell
$env:TIKTOK_LYTE_BENCH_URL = "https://your-direct-media-url"
$env:TIKTOK_LYTE_BENCH_ROUNDS = "3"
cargo test --manifest-path src-tauri/Cargo.toml --test download_benchmark -- --ignored --nocapture
```

Bash:

```bash
export TIKTOK_LYTE_BENCH_URL="https://your-direct-media-url"
export TIKTOK_LYTE_BENCH_ROUNDS=3
cargo test --manifest-path src-tauri/Cargo.toml --test download_benchmark -- --ignored --nocapture
```

Optional environment variables:

- `TIKTOK_LYTE_BENCH_REFERER`: override the default TikTok referer.
- `TIKTOK_LYTE_BENCH_USER_AGENT`: override the app user-agent.
- `TIKTOK_LYTE_BENCH_COOKIE`: cookie header for endpoints that are allowed to receive TikTok authentication.
- `TIKTOK_LYTE_BENCH_ROUNDS`: number of runs, clamped to 1–10 (default 3).

## Compare changes

Use the exact same media URL, machine, network, referer, user-agent, and round count before and after a change. Run at least three rounds and compare the median MiB/s, not a single fastest run. Avoid comparing different CDN hosts or different media sizes.

The benchmark measures direct download throughput only. It does not measure TikTok page inspection, FFmpeg muxing/transcoding, bundle concurrency, UI responsiveness, or peak memory. Those need separate workload-specific measurements. Do not claim a speed improvement unless repeated runs show a repeatable gain without regressions in file validation or download success.
