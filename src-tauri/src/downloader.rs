// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// TikTok-Lyte — High-performance desktop client for TikTok (https://github.com/benedictusrey/TikTok-Lyte)
// Licensed under the MIT License.

use std::{
    collections::HashSet,
    env,
    ffi::OsStr,
    fs,
    io::{Read, Seek, SeekFrom, Write},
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

mod auth;
pub use auth::*;
use auth::escape_curl_config_header;
mod metadata;
pub use metadata::*;
mod ffmpeg;
pub use ffmpeg::*;
use ffmpeg::read_file_head;
mod inspect;
pub use inspect::*;
mod transport;
pub use transport::*;
mod urls;
pub use urls::*;
use urls::{sanitize_header_value, sanitize_media_url};
mod models;
pub use models::*;

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

/// Live byte-progress sink for the downloader window. Registered by
/// `download_post_selection`/`download_media_url` for single-file modes;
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
        *PROGRESS_SINK
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some((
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
        let mut slot = PROGRESS_SINK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|(token, _)| *token == self.token) {
            *slot = None;
        }
    }
}

fn emit_byte_progress(sink: &DownloadProgressSink, done: u64, speed_bps: f64) {
    if let Some(win) = sink.app.get_webview_window(&sink.window_label) {
        let _ = win.emit(
            "downloader-progress",
            serde_json::json!({
                "phase": "bytes",
                "done": done,
                "speedBps": (speed_bps.max(0.0)) as u64,
            }),
        );
    }
}

const DEFAULT_UA: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

#[allow(dead_code)]
pub fn default_user_agent() -> &'static str {
    DEFAULT_UA
}

/// Hide child console windows on Windows when spawning `curl.exe` or `ffmpeg.exe`.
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
    iso.chars().take(10).filter(|c| c.is_ascii_digit()).collect()
}

pub fn unique_temp_media_path(tag: &str, ext: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    env::temp_dir().join(format!("ttnow-{tag}-{ts}-{seq}.{ext}"))
}

pub fn unique_temp_media_path_near(target: &Path, tag: &str, ext: &str) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(env::temp_dir);
    dir.join(format!(".ttnow-{tag}-{ts}-{seq}.{ext}"))
}

pub fn replace_file_atomically(temp_path: &Path, target_path: &Path) -> Result<(), String> {
    if fs::rename(temp_path, target_path).is_ok() {
        return Ok(());
    }
    let backup = unique_temp_media_path_near(target_path, "bak", "tmp");
    let had_backup = target_path.exists() && fs::rename(target_path, &backup).is_ok();
    let res = match fs::rename(temp_path, target_path) {
        Ok(()) => Ok(()),
        Err(rename_err) => match fs::copy(temp_path, target_path) {
            Ok(_) => Ok(()),
            Err(copy_err) => Err(format!(
                "Failed to replace destination file ({rename_err}; {copy_err})"
            )),
        },
    };
    let _ = fs::remove_file(temp_path);
    if res.is_ok() {
        if had_backup {
            let _ = fs::remove_file(&backup);
        }
    } else if had_backup {
        let _ = fs::rename(&backup, target_path);
    }
    res
}

fn media_extension(media_type: &str) -> &'static str {
    if media_type.eq_ignore_ascii_case("video") {
        "mp4"
    } else if media_type.eq_ignore_ascii_case("gif") {
        "gif"
    } else if media_type.eq_ignore_ascii_case("audio")
        || media_type.eq_ignore_ascii_case("audio-m4a")
        || media_type.eq_ignore_ascii_case("m4a")
    {
        "m4a"
    } else if media_type.eq_ignore_ascii_case("mp3") || media_type.eq_ignore_ascii_case("audio-mp3")
    {
        "mp3"
    } else if media_type.eq_ignore_ascii_case("text")
        || media_type.eq_ignore_ascii_case("caption")
        || media_type.eq_ignore_ascii_case("txt")
    {
        "txt"
    } else if media_type.eq_ignore_ascii_case("json") {
        "json"
    } else {
        "jpg"
    }
}

pub fn prepare_download_folder(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .download_dir()
        .map_err(|e| e.to_string())?
        .join("TikTok-Lyte");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn open_downloads_folder(app: &AppHandle) -> Result<(), String> {
    let dir = prepare_download_folder(app)?;
    open::that(&dir).map_err(|e| e.to_string())
}

fn target_path_in_downloads(
    app: &AppHandle,
    ext: &str,
    subfolder: Option<&str>,
    file_stem: Option<&str>,
    allow_overwrite: bool,
) -> Result<PathBuf, String> {
    let mut dir = prepare_download_folder(app)?;
    if let Some(sub) = subfolder
        .map(sanitize_path_segment)
        .filter(|s| !s.is_empty())
    {
        dir = dir.join(sub);
    }
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = file_stem
        .map(sanitize_path_segment)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0);
            format!("TikTok-Lyte-{ts}")
        });
    let clean_ext = ext.trim_start_matches('.');
    let mut candidate = dir.join(format!("{stem}.{clean_ext}"));
    if !allow_overwrite && candidate.exists() {
        let mut n = 2u32;
        while candidate.exists() && n < 1000 {
            candidate = dir.join(format!("{stem}-{n}.{clean_ext}"));
            n += 1;
        }
    }
    Ok(candidate)
}

fn validate_or_remove_video_input(path: &Path, allow_webm: bool) -> Result<(), String> {
    let head = read_file_head(path, 64).inspect_err(|_| {
        let _ = fs::remove_file(path);
    })?;
    if !is_valid_download_video_header(&head, allow_webm) {
        let _ = fs::remove_file(path);
        return Err(
            "TikTok returned an invalid video stream (media fragment or HTML error page)."
                .to_string(),
        );
    }
    Ok(())
}

fn validate_or_remove_mp4(path: &Path) -> Result<(), String> {
    validate_or_remove_video_input(path, false)
}

fn validate_or_remove_image(path: &Path) -> Result<(), String> {
    let head = read_file_head(path, 64).inspect_err(|_| {
        let _ = fs::remove_file(path);
    })?;
    if !is_valid_image_header(&head) {
        let _ = fs::remove_file(path);
        return Err(
            "TikTok returned a non-image response (expired link or HTML error page).".to_string(),
        );
    }
    Ok(())
}

fn collect_item_fallback_candidates(item: &MediaItem, primary_url: &str) -> Vec<(String, Option<String>)> {
    let mut list = Vec::new();
    for fmt in &item.formats {
        if fmt.ext == "gif" {
            continue;
        }
        if fmt.video_url != primary_url {
            list.push((fmt.video_url.clone(), fmt.audio_url.clone()));
        }
        for fb in &fmt.fallback_urls {
            if fb != primary_url && !list.iter().any(|(u, _)| u == fb) {
                list.push((fb.clone(), fmt.audio_url.clone()));
            }
        }
    }
    list
}

fn select_fallback_audio(
    formats: &[MediaFormat],
    chosen_audio: Option<&str>,
    music_url: Option<&str>,
) -> Option<String> {
    formats
        .iter()
        .filter_map(|f| f.audio_url.as_deref())
        .chain(music_url)
        .map(str::trim)
        .find(|fb| !fb.is_empty() && chosen_audio != Some(*fb))
        .map(str::to_string)
}

#[allow(clippy::too_many_arguments)]
fn fetch_media_to_path(
    url: &str,
    media_type: &str,
    target_ext: &str,
    audio_url: Option<&str>,
    fallback_audio_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
) -> Result<(PathBuf, Option<String>), String> {
    let clean_audio = audio_url.map(str::trim).filter(|s| is_safe_http_url(s));
    let clean_fallback = fallback_audio_url
        .map(str::trim)
        .filter(|s| is_safe_http_url(s));

    if media_type.eq_ignore_ascii_case("gif") || target_ext.eq_ignore_ascii_case("gif") {
        let ffmpeg = find_ffmpeg_binary()
            .ok_or_else(|| "FFmpeg is required to export Animated GIF (.gif) files.".to_string())?;
        let temp_v = unique_temp_media_path("gif-src", "bin");
        if url.contains(".m3u8") {
            download_hls_to_mp4_ffmpeg(&ffmpeg, url, &temp_v)?;
        } else if let Err(err) = curl_download_file(url, referer, ua, cookie_header, &temp_v) {
            let _ = fs::remove_file(&temp_v);
            return Err(err);
        }
        validate_or_remove_video_input(&temp_v, true)?;
        let res = convert_mp4_to_gif_ffmpeg(&ffmpeg, &temp_v, target_path);
        let _ = fs::remove_file(&temp_v);
        res?;
        return Ok((target_path.to_path_buf(), None));
    }

    if media_type.eq_ignore_ascii_case("video") {
        let ffmpeg = find_ffmpeg_binary();
        if url.contains(".m3u8") {
            let ff = ffmpeg
                .ok_or_else(|| "FFmpeg is required to download HLS video streams.".to_string())?;
            download_hls_to_mp4_ffmpeg(&ff, url, target_path)?;
            validate_or_remove_mp4(target_path)?;
            return Ok((target_path.to_path_buf(), None));
        }
        if let Some(a_url) = clean_audio {
            if let Some(ref ff) = ffmpeg {
                let temp_v = unique_temp_media_path("video", "bin");
                let temp_a = unique_temp_media_path("audio", "bin");
                curl_download_file(url, referer, ua, cookie_header, &temp_v)?;
                validate_or_remove_video_input(&temp_v, true)?;
                let audio_ok = curl_download_file(a_url, referer, ua, cookie_header, &temp_a);
                let mux_ok = if audio_ok.is_ok() {
                    mux_video_audio_ffmpeg(ff, &temp_v, &temp_a, target_path)
                } else {
                    Err("Audio stream download failed".to_string())
                };
                let _ = fs::remove_file(&temp_a);
                if mux_ok.is_ok() {
                    let _ = fs::remove_file(&temp_v);
                    validate_or_remove_mp4(target_path)?;
                    return Ok((target_path.to_path_buf(), None));
                }
                let mut temp_fb: Option<PathBuf> = None;
                if let Some(fb_url) = clean_fallback.filter(|fb| *fb != a_url) {
                    let candidate = unique_temp_media_path("fallback-audio", "bin");
                    if curl_download_file(fb_url, referer, ua, cookie_header, &candidate).is_ok() {
                        temp_fb = Some(candidate);
                    } else {
                        let _ = fs::remove_file(&candidate);
                    }
                }
                let norm_res = normalize_video_mp4(ff, &temp_v, temp_fb.as_deref(), target_path);
                let _ = fs::remove_file(&temp_v);
                if let Some(ref p) = temp_fb {
                    let _ = fs::remove_file(p);
                }
                let warn = norm_res?;
                validate_or_remove_mp4(target_path)?;
                return Ok((
                    target_path.to_path_buf(),
                    warn.map(|_| {
                        "Saved .mp4 video stream only; DASH audio muxing failed.".to_string()
                    }),
                ));
            }
            curl_download_file(url, referer, ua, cookie_header, target_path)?;
            validate_or_remove_mp4(target_path)?;
            return Ok((
                target_path.to_path_buf(),
                Some(
                    "Saved .mp4 video stream only; install ffmpeg to combine DASH audio."
                        .to_string(),
                ),
            ));
        }

        if let Some(ref ff) = ffmpeg {
            let temp_v = unique_temp_media_path("video", "bin");
            if let Err(err) = curl_download_file(url, referer, ua, cookie_header, &temp_v) {
                let _ = fs::remove_file(&temp_v);
                return Err(err);
            }
            validate_or_remove_video_input(&temp_v, true)?;
            let mut temp_fb: Option<PathBuf> = None;
            let preprobed = if let Some(fb_url) = clean_fallback {
                let streams = probe_media_streams(ff, &temp_v);
                if streams.audio_state == Mp4AudioState::Missing {
                    let candidate = unique_temp_media_path("fallback-audio", "bin");
                    if curl_download_file(fb_url, referer, ua, cookie_header, &candidate).is_ok() {
                        temp_fb = Some(candidate);
                    } else {
                        let _ = fs::remove_file(&candidate);
                    }
                }
                Some(streams)
            } else {
                None
            };
            let ensure_res = normalize_video_mp4_with_streams(
                ff,
                &temp_v,
                temp_fb.as_deref(),
                target_path,
                preprobed.as_ref(),
            );
            let _ = fs::remove_file(&temp_v);
            if let Some(ref p) = temp_fb {
                let _ = fs::remove_file(p);
            }
            let warn = ensure_res?;
            validate_or_remove_mp4(target_path)?;
            return Ok((target_path.to_path_buf(), warn));
        }

        curl_download_file(url, referer, ua, cookie_header, target_path)?;
        validate_or_remove_mp4(target_path)?;
        return Ok((target_path.to_path_buf(), None));
    }

    if media_type.eq_ignore_ascii_case("image") {
        let temp_img = unique_temp_media_path_near(target_path, "imgdl", "tmp");
        if let Err(err) = curl_download_file(url, referer, ua, cookie_header, &temp_img) {
            let _ = fs::remove_file(&temp_img);
            return Err(err);
        }
        validate_or_remove_image(&temp_img)?;
        let res = normalize_image_file(find_ffmpeg_binary().as_deref(), &temp_img, target_path);
        let _ = fs::remove_file(&temp_img);
        let final_path = res?;
        return Ok((final_path, None));
    }

    curl_download_file(url, referer, ua, cookie_header, target_path)?;
    Ok((target_path.to_path_buf(), None))
}

#[allow(clippy::too_many_arguments)]
fn fetch_media_with_fallbacks(
    primary_url: &str,
    fallback_candidates: &[(String, Option<String>)],
    media_type: &str,
    target_ext: &str,
    audio_url: Option<&str>,
    fallback_audio_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
) -> Result<(PathBuf, Option<String>), String> {
    let primary = fetch_media_to_path(
        primary_url,
        media_type,
        target_ext,
        audio_url,
        fallback_audio_url,
        referer,
        ua,
        cookie_header,
        target_path,
    );
    if primary.is_ok() {
        return primary;
    }
    for (alt_url, alt_audio) in fallback_candidates {
        let _ = fs::remove_file(target_path);
        let alt_fb_audio = alt_audio.as_deref().or(fallback_audio_url);
        if let Ok(outcome) = fetch_media_to_path(
            alt_url,
            media_type,
            target_ext,
            alt_audio.as_deref(),
            alt_fb_audio,
            referer,
            ua,
            cookie_header,
            target_path,
        ) {
            return Ok(outcome);
        }
    }
    primary
}

fn fetch_audio_only_to_path(
    video_url: Option<&str>,
    audio_url: Option<&str>,
    music_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
) -> Result<(), String> {
    let ffmpeg = find_ffmpeg_binary()
        .ok_or_else(|| "FFmpeg is required to extract Audio Only (.m4a) files.".to_string())?;

    for candidate in [audio_url, music_url].into_iter().flatten() {
        let clean = candidate.trim();
        if !is_safe_http_url(clean) {
            continue;
        }
        let temp_a = unique_temp_media_path("audio-src", "bin");
        if curl_download_file(clean, referer, ua, cookie_header, &temp_a).is_ok() {
            let ext_res = extract_audio_aac_m4a_ffmpeg(&ffmpeg, &temp_a, target_path);
            let _ = fs::remove_file(&temp_a);
            if ext_res.is_ok() {
                validate_or_remove_mp4(target_path)?;
                return Ok(());
            }
        } else {
            let _ = fs::remove_file(&temp_a);
        }
    }

    let Some(v_url) = video_url.map(str::trim).filter(|s| is_safe_http_url(s)) else {
        return Err("No downloadable audio or video source found for .m4a extraction.".to_string());
    };
    let temp_v = unique_temp_media_path("audio-vid", "bin");
    if v_url.contains(".m3u8") {
        download_hls_to_mp4_ffmpeg(&ffmpeg, v_url, &temp_v)?;
    } else {
        curl_download_file(v_url, referer, ua, cookie_header, &temp_v)?;
    }
    validate_or_remove_video_input(&temp_v, true)?;
    let streams = probe_media_streams(&ffmpeg, &temp_v);
    if streams.audio_state == Mp4AudioState::Missing {
        let _ = fs::remove_file(&temp_v);
        return Err("This TikTok video stream has no audio track to extract.".to_string());
    }
    let res =
        extract_audio_aac_m4a_ffmpeg_with_streams(&ffmpeg, &temp_v, target_path, Some(&streams));
    let _ = fs::remove_file(&temp_v);
    res?;
    validate_or_remove_mp4(target_path)?;
    Ok(())
}

/// Download a direct media URL (video, image, or gif) into `Downloads/TikTok-Lyte/` with byte validation.
#[allow(clippy::too_many_arguments)]
pub async fn download_media_url(
    app: &AppHandle,
    url: String,
    media_type: String,
    referer: Option<String>,
    subfolder: Option<String>,
    file_stem: Option<String>,
    cookie_header: Option<String>,
    user_agent: Option<String>,
    audio_url: Option<String>,
) -> Result<String, String> {
    if !is_safe_http_url(&url) {
        return Err("TikTok did not provide a downloadable HTTP(S) media URL.".to_string());
    }
    let ext = media_extension(&media_type);
    let target_path = target_path_in_downloads(
        app,
        ext,
        subfolder.as_deref(),
        file_stem.as_deref(),
        false,
    )?;
    let clean_referer = referer
        .filter(|value| is_safe_http_url(value))
        .unwrap_or_else(|| "https://www.tiktok.com/".to_string());
    let ua = user_agent
        .map(|s| sanitize_header_value(&s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_UA.to_string());
    let _progress_guard = ProgressSinkGuard::register(app, "downloader");

    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let (final_path, _) = fetch_media_to_path(
            &url,
            &media_type,
            ext,
            audio_url.as_deref(),
            None,
            &clean_referer,
            &ua,
            cookie_header.as_deref(),
            &target_path,
        )?;
        Ok(final_path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Save raw bytes (video/image/text/json) into `Downloads/TikTok-Lyte/` with atomic write and byte validation.
pub async fn save_media_bytes(
    app: &AppHandle,
    data: Vec<u8>,
    media_type: String,
    subfolder: Option<String>,
    file_stem: Option<String>,
) -> Result<String, String> {
    if data.is_empty() {
        return Err("TikTok returned an empty media response.".to_string());
    }
    let ext = media_extension(&media_type);
    let allow_overwrite =
        subfolder.is_some() && matches!(ext, "txt" | "json");
    let target_path = target_path_in_downloads(
        app,
        ext,
        subfolder.as_deref(),
        file_stem.as_deref(),
        allow_overwrite,
    )?;

    tokio::task::spawn_blocking(move || -> Result<String, String> {
        if media_type.eq_ignore_ascii_case("video") {
            let ffmpeg = find_ffmpeg_binary();
            if !is_valid_download_video_header(&data, ffmpeg.is_some()) {
                return Err(
                    "The downloaded video was only a media fragment or invalid stream, not a complete MP4."
                        .to_string(),
                );
            }
            let temp_path = unique_temp_media_path_near(&target_path, "vbytes", "bin");
            if let Err(err) = fs::write(&temp_path, &data) {
                let _ = fs::remove_file(&temp_path);
                return Err(err.to_string());
            }
            let res = if let Some(ref ff) = ffmpeg {
                normalize_video_mp4(ff, &temp_path, None, &target_path).map(|_| ())
            } else {
                replace_file_atomically(&temp_path, &target_path)
            };
            let _ = fs::remove_file(&temp_path);
            res?;
            validate_or_remove_mp4(&target_path)?;
            return Ok(target_path.to_string_lossy().into_owned());
        }
        if media_type.eq_ignore_ascii_case("image") {
            if !is_valid_image_header(&data) {
                return Err(
                    "TikTok returned a non-image response (expired link or HTML error page)."
                        .to_string(),
                );
            }
            let temp_path = unique_temp_media_path_near(&target_path, "ibytes", "tmp");
            if let Err(err) = fs::write(&temp_path, &data) {
                let _ = fs::remove_file(&temp_path);
                return Err(err.to_string());
            }
            let res = normalize_image_file(find_ffmpeg_binary().as_deref(), &temp_path, &target_path);
            let _ = fs::remove_file(&temp_path);
            let final_path = res?;
            return Ok(final_path.to_string_lossy().into_owned());
        }
        let temp_path = unique_temp_media_path_near(&target_path, "bytes", ext);
        if let Err(err) = fs::write(&temp_path, &data) {
            let _ = fs::remove_file(&temp_path);
            return Err(err.to_string());
        }
        replace_file_atomically(&temp_path, &target_path)?;
        Ok(target_path.to_string_lossy().into_owned())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Save a formatted `caption.txt` / `post.txt` document for an inspected post.
pub async fn save_caption_file(
    app: &AppHandle,
    post: InspectedPost,
    custom_caption: Option<String>,
    subfolder: Option<String>,
    file_stem: Option<String>,
) -> Result<String, String> {
    let mut final_post = post;
    if let Some(cap) = custom_caption {
        final_post.caption = cap;
    }
    let stem = file_stem.unwrap_or_else(|| {
        build_source_filename_stem(
            &final_post.username,
            &final_post.created_at,
            &final_post.video_id,
        )
    });
    let doc = format_caption_document(&final_post);
    save_media_bytes(
        app,
        doc.into_bytes(),
        "text".to_string(),
        subfolder,
        Some(stem),
    )
    .await
}

/// Execute a user selection from the Downloader window (`single`, `audio`, `gif`, `caption`/`text`, or `bundle`).
#[allow(clippy::too_many_arguments)]
pub async fn download_post_selection(
    app: &AppHandle,
    post: InspectedPost,
    item_index: usize,
    format_id: Option<String>,
    mode: String,
    custom_caption: Option<String>,
    cookie_header: Option<String>,
    downloader_window_label: Option<&str>,
) -> Result<DownloadOutcome, String> {
    let mut final_post = post;
    if let Some(cap) = custom_caption {
        final_post.caption = cap;
    }
    if mode.eq_ignore_ascii_case("caption") || mode.eq_ignore_ascii_case("text") {
        let cap_path = save_caption_file(app, final_post, None, None, None).await?;
        return Ok(DownloadOutcome {
            saved_paths: Vec::new(),
            caption_path: Some(cap_path),
            metadata_path: None,
            subfolder: None,
            warning: None,
        });
    }

    if final_post.items.is_empty() && !mode.eq_ignore_ascii_case("audio") {
        return Err("No downloadable video or image items found for this post.".to_string());
    }

    // Byte-level download progress for single-file modes (single/audio/gif).
    // Bundle mode keeps its per-item counter — parallel curls would interleave
    // byte counts into nonsense. RAII guard clears the sink on every return.
    let _progress_guard = if mode.eq_ignore_ascii_case("bundle") {
        None
    } else {
        Some(ProgressSinkGuard::register(
            app,
            downloader_window_label.unwrap_or("downloader"),
        ))
    };

    let referer = if is_safe_http_url(&final_post.post_url) {
        final_post.post_url.clone()
    } else {
        "https://www.tiktok.com/".to_string()
    };
    let ua = DEFAULT_UA.to_string();

    if mode.eq_ignore_ascii_case("audio") {
        let item_opt = final_post
            .items
            .get(item_index)
            .or_else(|| final_post.items.first());
        let chosen_opt = item_opt.and_then(|item| {
            format_id
                .as_deref()
                .and_then(|id| item.formats.iter().find(|f| f.id == id))
                .or_else(|| item.formats.iter().find(|f| f.ext != "gif"))
                .or_else(|| item.formats.first())
        });
        let video_url = item_opt
            .filter(|i| i.kind == "video")
            .and_then(|_| chosen_opt.map(|c| c.video_url.clone()));
        let audio_candidate = chosen_opt
            .and_then(|c| c.audio_url.clone())
            .or_else(|| item_opt.and_then(|i| i.formats.iter().find_map(|f| f.audio_url.clone())));
        let music_url = final_post.music_url.clone();
        if video_url.is_none() && audio_candidate.is_none() && music_url.is_none() {
            return Err("No audio or video stream found for .m4a extraction.".to_string());
        }
        let base_stem = build_source_filename_stem(
            &final_post.username,
            &final_post.created_at,
            &final_post.video_id,
        );
        let stem = match item_opt {
            Some(it) => item_slide_stem(&base_stem, it.index, final_post.items.len()),
            None => base_stem,
        };
        let target_path = target_path_in_downloads(app, "m4a", None, Some(&stem), false)?;
        let target_str = target_path.to_string_lossy().into_owned();
        tokio::task::spawn_blocking(move || {
            fetch_audio_only_to_path(
                video_url.as_deref(),
                audio_candidate.as_deref(),
                music_url.as_deref(),
                &referer,
                &ua,
                cookie_header.as_deref(),
                &target_path,
            )
        })
        .await
        .map_err(|e| e.to_string())??;

        return Ok(DownloadOutcome {
            saved_paths: vec![target_str],
            caption_path: None,
            metadata_path: None,
            subfolder: None,
            warning: None,
        });
    }

    if mode.eq_ignore_ascii_case("gif") {
        let item = final_post
            .items
            .get(item_index)
            .or_else(|| final_post.items.first())
            .ok_or_else(|| "Selected media item not found.".to_string())?;
        if item.kind != "video" && item.kind != "gif" {
            return Err("Animated GIF export is only available for video items.".to_string());
        }
        let chosen = format_id
            .as_deref()
            .and_then(|id| item.formats.iter().find(|f| f.id == id))
            .or_else(|| item.formats.iter().find(|f| f.ext != "gif"))
            .or_else(|| item.formats.first())
            .ok_or_else(|| "No downloadable video format available for GIF export.".to_string())?;
        let base_stem = build_source_filename_stem(
            &final_post.username,
            &final_post.created_at,
            &final_post.video_id,
        );
        let stem = item_slide_stem(&base_stem, item.index, final_post.items.len());
        let target_path = target_path_in_downloads(app, "gif", None, Some(&stem), false)?;
        let video_url = chosen.video_url.clone();
        let fallback_candidates = collect_item_fallback_candidates(item, &video_url);
        let (final_path, warning) = tokio::task::spawn_blocking(move || {
            fetch_media_with_fallbacks(
                &video_url,
                &fallback_candidates,
                "gif",
                "gif",
                None,
                None,
                &referer,
                &ua,
                cookie_header.as_deref(),
                &target_path,
            )
        })
        .await
        .map_err(|e| e.to_string())??;

        return Ok(DownloadOutcome {
            saved_paths: vec![final_path.to_string_lossy().into_owned()],
            caption_path: None,
            metadata_path: None,
            subfolder: None,
            warning,
        });
    }

    if mode.eq_ignore_ascii_case("single") {
        let item = final_post
            .items
            .get(item_index)
            .or_else(|| final_post.items.first())
            .ok_or_else(|| "Selected media item not found.".to_string())?;
        let chosen = format_id
            .as_deref()
            .and_then(|id| item.formats.iter().find(|f| f.id == id))
            .or_else(|| item.formats.first())
            .ok_or_else(|| "No downloadable format available for this item.".to_string())?;

        let base_stem = build_source_filename_stem(
            &final_post.username,
            &final_post.created_at,
            &final_post.video_id,
        );
        let stem = item_slide_stem(&base_stem, item.index, final_post.items.len());
        let effective_kind = if chosen.ext == "gif" {
            "gif".to_string()
        } else {
            item.kind.clone()
        };
        let target_ext = if effective_kind == "gif" {
            "gif"
        } else if effective_kind == "video" {
            "mp4"
        } else {
            &chosen.ext
        };
        let target_path = target_path_in_downloads(app, target_ext, None, Some(&stem), false)?;
        let video_url = chosen.video_url.clone();
        let audio_url = chosen.audio_url.clone();
        let fallback_audio = select_fallback_audio(
            &item.formats,
            audio_url.as_deref(),
            final_post.music_url.as_deref(),
        );
        let fallback_candidates = collect_item_fallback_candidates(item, &video_url);
        let ext_owned = target_ext.to_string();
        let (final_path, warning) = tokio::task::spawn_blocking(move || {
            fetch_media_with_fallbacks(
                &video_url,
                &fallback_candidates,
                &effective_kind,
                &ext_owned,
                audio_url.as_deref(),
                fallback_audio.as_deref(),
                &referer,
                &ua,
                cookie_header.as_deref(),
                &target_path,
            )
        })
        .await
        .map_err(|e| e.to_string())??;

        return Ok(DownloadOutcome {
            saved_paths: vec![final_path.to_string_lossy().into_owned()],
            caption_path: None,
            metadata_path: None,
            subfolder: None,
            warning,
        });
    }

    // Full post bundle mode: Downloads/TikTok-Lyte/<stem>/ with media + caption.txt + metadata.json.
    let post_stem = build_source_filename_stem(
        &final_post.username,
        &final_post.created_at,
        &final_post.video_id,
    );
    let subfolder = post_stem.clone();
    type BundleItemResult = (usize, Result<(PathBuf, Option<String>), String>);
    let item_count = final_post.items.len();
    let mut indexed_results: Vec<BundleItemResult> = Vec::with_capacity(item_count);
    let mut join_set = tokio::task::JoinSet::new();
    let emit_progress = |completed: usize| {
        if let Some(label) = downloader_window_label {
            if let Some(dl_win) = app.get_webview_window(label) {
                let _ = dl_win.emit(
                    "downloader-progress",
                    serde_json::json!({ "completed": completed, "total": item_count }),
                );
            }
        }
    };

    for (idx, item) in final_post.items.iter().enumerate() {
        let chosen = if idx == item_index {
            format_id
                .as_deref()
                .and_then(|id| item.formats.iter().find(|f| f.id == id))
                .or_else(|| item.formats.first())
        } else {
            item.formats.iter().find(|f| f.ext != "gif").or_else(|| item.formats.first())
        };
        let Some(fmt) = chosen else {
            continue;
        };
        let stem = item_slide_stem(&post_stem, idx, item_count);
        let effective_kind = if fmt.ext == "gif" {
            "gif".to_string()
        } else {
            item.kind.clone()
        };
        let target_ext = if effective_kind == "gif" {
            "gif"
        } else if effective_kind == "video" {
            "mp4"
        } else {
            &fmt.ext
        };
        let target_path =
            target_path_in_downloads(app, target_ext, Some(&subfolder), Some(&stem), false)?;
        let v_url = fmt.video_url.clone();
        let a_url = fmt.audio_url.clone();
        let fb_audio = select_fallback_audio(
            &item.formats,
            a_url.as_deref(),
            final_post.music_url.as_deref(),
        );
        let fallback_candidates = collect_item_fallback_candidates(item, &v_url);
        let ext_owned = target_ext.to_string();
        let ref_clone = referer.clone();
        let ua_clone = ua.clone();
        let cookie_clone = cookie_header.clone();

        while join_set.len() >= 6 {
            if let Some(joined) = join_set.join_next().await {
                indexed_results.push(joined.map_err(|e| e.to_string())?);
                emit_progress(indexed_results.len());
            }
        }

        join_set.spawn_blocking(move || {
            let res = fetch_media_with_fallbacks(
                &v_url,
                &fallback_candidates,
                &effective_kind,
                &ext_owned,
                a_url.as_deref(),
                fb_audio.as_deref(),
                &ref_clone,
                &ua_clone,
                cookie_clone.as_deref(),
                &target_path,
            );
            (idx, res)
        });
    }

    while let Some(joined) = join_set.join_next().await {
        indexed_results.push(joined.map_err(|e| e.to_string())?);
        emit_progress(indexed_results.len());
    }

    indexed_results.sort_by_key(|(idx, _)| *idx);
    let mut saved_paths = Vec::new();
    let mut first_warning = None;
    let mut failed_slides = Vec::new();
    for (idx, res) in indexed_results {
        match res {
            Ok((final_path, warn_opt)) => {
                saved_paths.push(final_path.to_string_lossy().into_owned());
                if first_warning.is_none() {
                    first_warning = warn_opt;
                }
            }
            Err(err) => {
                failed_slides.push((idx + 1).to_string());
                if first_warning.is_none() {
                    first_warning = Some(err);
                }
            }
        }
    }
    if !failed_slides.is_empty() {
        let slide_list = failed_slides.join(", ");
        let detail = first_warning.take().unwrap_or_default();
        first_warning = Some(if detail.is_empty() {
            format!("Items [{slide_list}] could not be downloaded.")
        } else {
            format!("Items [{slide_list}] failed ({detail}).")
        });
    }

    let caption_path = save_caption_file(
        app,
        final_post.clone(),
        None,
        Some(subfolder.clone()),
        Some("caption".to_string()),
    )
    .await
    .ok();

    let metadata_path = match build_metadata_json(&final_post) {
        Ok(meta_json) => save_media_bytes(
            app,
            meta_json.into_bytes(),
            "json".to_string(),
            Some(subfolder.clone()),
            Some("metadata".to_string()),
        )
        .await
        .ok(),
        Err(_) => None,
    };

    if saved_paths.is_empty() && caption_path.is_none() {
        return Err(first_warning.unwrap_or_else(|| "Post download failed.".to_string()));
    }

    Ok(DownloadOutcome {
        saved_paths,
        caption_path,
        metadata_path,
        subfolder: Some(subfolder),
        warning: first_warning,
    })
}

#[cfg(test)]
#[path = "downloader/tests.rs"]
mod tests;
