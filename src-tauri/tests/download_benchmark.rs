use app_lib::downloader::{curl_download_file, default_user_agent, unique_temp_media_path};
use std::env;
use std::fs;
use std::time::Instant;

/// Manual network benchmark for the exact curl download helper used by the app.
///
/// Example:
/// TIKTOK_LYTE_BENCH_URL=https://... cargo test --manifest-path src-tauri/Cargo.toml --features download-benchmark --test download_benchmark -- --ignored --nocapture
#[test]
#[ignore = "requires a reachable media URL; set TIKTOK_LYTE_BENCH_URL"]
fn benchmark_direct_media_download() {
    let url = env::var("TIKTOK_LYTE_BENCH_URL")
        .expect("set TIKTOK_LYTE_BENCH_URL to a direct HTTP(S) media URL");
    let referer = env::var("TIKTOK_LYTE_BENCH_REFERER")
        .unwrap_or_else(|_| "https://www.tiktok.com/".to_string());
    let user_agent = env::var("TIKTOK_LYTE_BENCH_USER_AGENT")
        .unwrap_or_else(|_| default_user_agent().to_string());
    let cookie_header = env::var("TIKTOK_LYTE_BENCH_COOKIE").ok();
    let rounds = env::var("TIKTOK_LYTE_BENCH_ROUNDS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(3)
        .clamp(1, 10);

    let mut samples = Vec::with_capacity(rounds);
    for round in 1..=rounds {
        let target = unique_temp_media_path("download-benchmark", "bin");
        let started = Instant::now();
        let bytes = curl_download_file(
            &url,
            &referer,
            &user_agent,
            cookie_header.as_deref(),
            &target,
        )
        .unwrap_or_else(|error| panic!("benchmark round {round} failed: {error}"));
        let elapsed = started.elapsed().as_secs_f64().max(f64::EPSILON);
        let bytes_per_second = bytes as f64 / elapsed;
        samples.push(bytes_per_second);
        println!(
            "round={round} bytes={bytes} elapsed_seconds={elapsed:.3} throughput_mib_s={:.2}",
            bytes_per_second / (1024.0 * 1024.0)
        );
        let _ = fs::remove_file(target);
    }

    samples.sort_by(f64::total_cmp);
    let median = samples[samples.len() / 2];
    println!(
        "benchmark_summary rounds={} median_mib_s={:.2} min_mib_s={:.2} max_mib_s={:.2}",
        samples.len(),
        median / (1024.0 * 1024.0),
        samples[0] / (1024.0 * 1024.0),
        samples[samples.len() - 1] / (1024.0 * 1024.0)
    );
}
