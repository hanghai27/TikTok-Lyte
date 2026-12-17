// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// TikTok-Lyte — High-performance desktop client for TikTok (https://github.com/benedictusrey/TikTok-Lyte)
// Licensed under the MIT License.

use std::{
    collections::HashSet,
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

use serde_json::Value;
use tauri::{AppHandle, Emitter, Manager, Url};
use tokio::sync::oneshot;

mod auth;
use auth::escape_curl_config_header;
pub use auth::*;
mod operations;
pub use operations::*;
mod metadata;
pub use metadata::*;
mod ffmpeg;
pub use ffmpeg::*;
mod inspect;
pub use inspect::*;
mod storage;
pub use storage::*;
use storage::{
    collect_item_fallback_candidates, fetch_audio_only_to_path, fetch_media_with_fallbacks,
    media_extension, target_path_in_downloads, validate_or_remove_mp4, MediaCandidate,
    TempFileGuard,
};
mod transport;
pub use transport::*;
mod urls;
use urls::sanitize_media_url;
pub use urls::*;
mod models;
pub use models::*;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);
pub(super) const TIKTOK_REFERER: &str = "https://www.tiktok.com/";

pub(super) fn matches_codec_token(lower: &str, token: &str) -> bool {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

pub(super) fn is_avc_codec(codecs: &str) -> bool {
    let c = codecs.trim().to_ascii_lowercase();
    c.contains("avc1")
        || c.contains("avc3")
        || c.contains("h264")
        || c.contains("h.264")
        || matches_codec_token(&c, "libx264")
        || matches_codec_token(&c, "avc")
}

pub(super) fn is_aac_codec(codecs: &str) -> bool {
    let c = codecs.trim().to_ascii_lowercase();
    c.contains("mp4a") || matches_codec_token(&c, "aac")
}
pub(super) fn read_file_head(path: &Path, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = vec![0; max_bytes];
    let count = file.read(&mut bytes).map_err(|error| error.to_string())?;
    bytes.truncate(count);
    Ok(bytes)
}

pub fn looks_like_html_error(bytes: &[u8]) -> bool {
    let prefix = String::from_utf8_lossy(bytes)
        .trim_start()
        .to_ascii_lowercase();
    prefix.starts_with("<!doctype")
        || prefix.starts_with("<html")
        || prefix.starts_with("<head")
        || prefix.starts_with("<?xml")
}

pub fn is_valid_mp4_header(bytes: &[u8]) -> bool {
    bytes.len() >= 8
        && matches!(
            &bytes[4..8],
            b"ftyp" | b"styp" | b"wide" | b"free" | b"moov"
        )
}

pub fn is_valid_m4a_header(bytes: &[u8]) -> bool {
    is_valid_mp4_header(bytes) && !looks_like_html_error(bytes)
}

pub fn is_valid_audio_header(bytes: &[u8]) -> bool {
    if looks_like_html_error(bytes) {
        return false;
    }
    is_valid_m4a_header(bytes)
        || bytes.starts_with(b"ID3")
        || (bytes.len() >= 2 && bytes[0] == 0xff && (bytes[1] & 0xe0) == 0xe0)
}

pub fn is_valid_download_video_header(bytes: &[u8]) -> bool {
    !looks_like_html_error(bytes) && is_valid_mp4_header(bytes)
}

pub fn is_valid_image_header(bytes: &[u8]) -> bool {
    if looks_like_html_error(bytes) {
        return false;
    }

    let is_jpeg = bytes.len() >= 3 && bytes[..3] == [0xff, 0xd8, 0xff];
    let is_webp = bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP";
    let is_png = bytes.len() >= 8 && &bytes[..8] == b"\x89PNG\r\n\x1a\n";
    let is_iso_image = bytes.len() >= 12
        && &bytes[4..8] == b"ftyp"
        && (&bytes[8..12] == b"avif"
            || &bytes[8..12] == b"avis"
            || &bytes[8..12] == b"heic"
            || &bytes[8..12] == b"heix"
            || &bytes[8..12] == b"mif1"
            || &bytes[8..12] == b"msf1");

    is_jpeg || is_webp || is_png || is_iso_image
}

/// Live byte-progress sink for the downloader window. Registered by
/// `download_post_selection` for single-file modes;
/// `curl_download_file` polls the growing output file and emits
/// `downloader-progress` `{phase:"bytes", done, speedBps}` events (~4/s).
/// Bundle mode keeps its per-item counter instead — parallel curls would
/// interleave byte counts and produce nonsense.
#[derive(Clone)]
struct DownloadProgressSink {
    app: AppHandle,
    window_label: String,
}

static PROGRESS_SINK: Mutex<Option<(u64, DownloadProgressSink)>> = Mutex::new(None);
static PROGRESS_SINK_SEQ: AtomicU64 = AtomicU64::new(1);

/// RAII registration of the byte-progress sink; clears only its own registration.
struct ProgressSinkGuard {
    token: u64,
}

impl ProgressSinkGuard {
    fn register(app: &AppHandle, window_label: &str) -> Self {
        let token = PROGRESS_SINK_SEQ.fetch_add(1, Ordering::Relaxed);
        *PROGRESS_SINK.lock().unwrap_or_else(|e| e.into_inner()) = Some((
            token,
            DownloadProgressSink {
                app: app.clone(),
                window_label: window_label.to_string(),
            },
        ));
        Self { token }
    }
}

impl Drop for ProgressSinkGuard {
    fn drop(&mut self) {
        let mut slot = PROGRESS_SINK.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(token, _)| *token == self.token) {
            *slot = None;
        }
    }
}

pub(super) fn emit_downloader_json(
    app: &AppHandle,
    window_label: &str,
    payload: serde_json::Value,
) {
    if let Some(win) = app.get_webview_window(window_label) {
        let _ = win.emit("downloader-progress", payload);
    }
}

fn emit_byte_progress(sink: &DownloadProgressSink, done: u64, speed_bps: f64) {
    emit_downloader_json(
        &sink.app,
        &sink.window_label,
        serde_json::json!({
            "phase": "bytes",
            "done": done,
            "speedBps": (speed_bps.max(0.0)) as u64,
        }),
    );
}

pub(super) fn current_progress_sink() -> Option<DownloadProgressSink> {
    PROGRESS_SINK
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(|(_, sink)| sink.clone())
}

pub(super) fn emit_processing_progress(message: &str) {
    if let Some(sink) = current_progress_sink() {
        emit_downloader_json(
            &sink.app,
            &sink.window_label,
            serde_json::json!({
                "phase": "processing",
                "message": message,
            }),
        );
    }
}

const DEFAULT_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

/// Hide child console windows on Windows when spawning curl.exe.
pub fn apply_no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Resolve the OS-native `curl` binary, avoiding third-party shims on Windows.
pub fn system_curl_bin() -> String {
    #[cfg(windows)]
    {
        let root = env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        format!("{root}\\System32\\curl.exe")
    }
    #[cfg(not(windows))]
    {
        let sys_curl = Path::new("/usr/bin/curl");
        if sys_curl.is_file() {
            return sys_curl.to_string_lossy().into_owned();
        }
        "curl".to_string()
    }
}

/// Return true if the base filename stem is a Windows reserved DOS device name.
pub fn is_windows_reserved_stem(raw: &str) -> bool {
    let base = raw.split('.').next().unwrap_or(raw).trim();
    matches!(
        base.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn format_unix_iso_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

fn format_unix_yyyymmdd_utc(secs: u64) -> String {
    let iso = format_unix_iso_utc(secs);
    iso.chars()
        .take(10)
        .filter(|c| c.is_ascii_digit())
        .collect()
}

#[cfg(test)]
#[path = "downloader/tests.rs"]
mod tests;
