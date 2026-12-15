use super::*;

/// True only for a TikTok-hosted direct MP3 URL.
pub fn direct_audio_extension(raw: &str) -> Option<&'static str> {
    let clean = raw.trim();
    if !is_tiktok_media_url(clean) { return None; }
    let path = clean.split('?').next().unwrap_or(clean).to_ascii_lowercase();
    if path.ends_with(".mp3") { Some("mp3") }
    else if path.ends_with(".m4a") { Some("m4a") }
    else { None }
}

pub fn is_direct_mp3_url(raw: &str) -> bool {
    direct_audio_extension(raw) == Some("mp3")
}

pub fn is_direct_audio_url(raw: &str) -> bool {
    direct_audio_extension(raw).is_some()
}

/// Build a collision-resistant temporary path in the supplied directory.
/// The near-target variant uses a hidden filename so atomic renames stay on the
/// same filesystem without exposing intermediate files in normal directory views.
fn unique_temp_media_path_in(dir: PathBuf, tag: &str, ext: &str, hidden: bool) -> PathBuf {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let sequence = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let prefix = if hidden { ".ttnow" } else { "ttnow" };
    dir.join(format!("{prefix}-{tag}-{ts}-{sequence}.{ext}"))
}

pub fn unique_temp_media_path(tag: &str, ext: &str) -> PathBuf {
    unique_temp_media_path_in(env::temp_dir(), tag, ext, false)
}

pub fn unique_temp_media_path_near(target: &Path, tag: &str, ext: &str) -> PathBuf {
    let dir = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(env::temp_dir);
    unique_temp_media_path_in(dir, tag, ext, true)
}

/// Write bytes to a unique temporary file beside the destination.
/// A failed write removes the partial file before returning the error.
pub(super) fn write_bytes_to_temp_near(
    target: &Path,
    tag: &str,
    ext: &str,
    data: &[u8],
) -> Result<PathBuf, String> {
    let temp_path = unique_temp_media_path_near(target, tag, ext);
    if let Err(error) = fs::write(&temp_path, data) {
        let _ = fs::remove_file(&temp_path);
        return Err(error.to_string());
    }
    Ok(temp_path)
}

pub fn replace_file_atomically(temp_path: &Path, target_path: &Path) -> Result<(), String> {
    if fs::rename(temp_path, target_path).is_ok() {
        return Ok(());
    }

    let target_exists = match fs::symlink_metadata(target_path) {
        Ok(_) => true,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => {
            return Err(format!(
                "Không thể kiểm tra tệp đích trước khi thay thế: {error}"
            ));
        }
    };

    let backup = unique_temp_media_path_near(target_path, "bak", "tmp");
    if target_exists {
        fs::rename(target_path, &backup).map_err(|error| {
            format!("Không thể sao lưu tệp đích; giữ nguyên tệp hiện tại và hủy thay thế: {error}")
        })?;
    }

    let replace_result = match fs::rename(temp_path, target_path) {
        Ok(()) => Ok(()),
        Err(rename_error) => match fs::copy(temp_path, target_path) {
            Ok(_) => Ok(()),
            Err(copy_error) => Err(format!(
                "Không thể thay thế tệp đích ({rename_error}; {copy_error})"
            )),
        },
    };

    let _ = fs::remove_file(temp_path);
    match replace_result {
        Ok(()) => {
            if target_exists {
                let _ = fs::remove_file(&backup);
            }
            Ok(())
        }
        Err(replace_error) => {
            // Remove only the partial replacement. The original is already
            // preserved at the backup path whenever a destination existed.
            let cleanup_error = fs::remove_file(target_path).err();
            if target_exists {
                match fs::rename(&backup, target_path) {
                    Ok(()) => Err(replace_error),
                    Err(restore_error) => Err(format!(
                        "{replace_error}. Không thể khôi phục bản sao lưu tại {}: {restore_error}",
                        backup.display()
                    )),
                }
            } else if let Some(cleanup_error) = cleanup_error {
                Err(format!(
                    "{replace_error}. Không thể dọn tệp thay thế chưa hoàn chỉnh: {cleanup_error}"
                ))
            } else {
                Err(replace_error)
            }
        }
    }
}

pub(super) fn media_extension(media_type: &str) -> &'static str {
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

fn prepare_download_folder(app: &AppHandle) -> Result<PathBuf, String> {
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

/// Pick a non-existing `stem.ext` path inside `dir`, suffixing `-2`, `-3`, …
/// until a free name is found. When every numeric suffix up to 999 is taken,
/// falls back to a millisecond-timestamp suffix so the result never points at
/// an existing file (unless `allow_overwrite` is set, which intentionally
/// returns the base path even when it exists).
pub(super) fn allocate_unique_file_path(
    dir: &Path,
    stem: &str,
    ext: &str,
    allow_overwrite: bool,
) -> Result<PathBuf, String> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    allocate_unique_file_path_with_ts(dir, stem, ext, allow_overwrite, ts)
}

pub(super) fn allocate_unique_file_path_with_ts(
    dir: &Path,
    stem: &str,
    ext: &str,
    allow_overwrite: bool,
    ts: u64,
) -> Result<PathBuf, String> {
    let clean_ext = ext.trim_start_matches('.');
    let mut candidate = dir.join(format!("{stem}.{clean_ext}"));
    if allow_overwrite || !candidate.exists() {
        return Ok(candidate);
    }
    let mut n = 2u32;
    while candidate.exists() && n < 1000 {
        candidate = dir.join(format!("{stem}-{n}.{clean_ext}"));
        n += 1;
    }
    if !candidate.exists() {
        return Ok(candidate);
    }
    // All -2..-999 suffixes are taken: fall back to a timestamp suffix and
    // keep probing so we never hand back a path that already exists.
    let mut k = 0u32;
    loop {
        let suffix = if k == 0 {
            format!("{ts}")
        } else {
            format!("{ts}-{k}")
        };
        candidate = dir.join(format!("{stem}-{suffix}.{clean_ext}"));
        if !candidate.exists() || k >= 999 {
            break;
        }
        k += 1;
    }
    if candidate.exists() {
        return Err(format!(
            "Could not allocate a unique file name for {stem}.{clean_ext}."
        ));
    }
    Ok(candidate)
}

pub(super) fn target_path_in_downloads(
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
    allocate_unique_file_path(&dir, &stem, ext, allow_overwrite)
}

/// Validate a temporary media file and remove it whenever reading or validation fails.
fn validate_file_header_or_remove(
    path: &Path,
    is_valid: impl FnOnce(&[u8]) -> bool,
    invalid_message: &str,
) -> Result<(), String> {
    let head = read_file_head(path, 64).map_err(|error| {
        let _ = fs::remove_file(path);
        error.to_string()
    })?;
    if is_valid(&head) {
        return Ok(());
    }
    let _ = fs::remove_file(path);
    Err(invalid_message.to_string())
}

pub(super) fn validate_or_remove_video_input(path: &Path, allow_webm: bool) -> Result<(), String> {
    validate_file_header_or_remove(
        path,
        |head| is_valid_download_video_header(head, allow_webm),
        "TikTok returned an invalid video stream (media fragment or HTML error page).",
    )
}

pub(super) fn validate_or_remove_mp3(path: &Path) -> Result<(), String> {
    validate_file_header_or_remove(
        path,
        is_valid_mp3_header,
        "Âm thanh trích xuất không phải luồng MP3 hợp lệ.",
    )
}

pub(super) fn validate_or_remove_mp4(path: &Path) -> Result<(), String> {
    validate_or_remove_video_input(path, false)
}

pub(super) fn validate_or_remove_image(path: &Path) -> Result<(), String> {
    validate_file_header_or_remove(
        path,
        is_valid_image_header,
        "TikTok returned a non-image response (expired link or HTML error page).",
    )
}

pub(super) fn collect_item_fallback_candidates(
    item: &MediaItem,
    primary_url: &str,
) -> Vec<(String, Option<String>)> {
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

pub(super) fn select_fallback_audio(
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
pub(super) fn fetch_media_to_path(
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
    let clean_audio = audio_url.map(str::trim).filter(|s| is_tiktok_media_url(s));
    let clean_fallback = fallback_audio_url
        .map(str::trim)
        .filter(|s| is_tiktok_media_url(s));

    if media_type.eq_ignore_ascii_case("gif") || target_ext.eq_ignore_ascii_case("gif") {
        let ffmpeg = find_ffmpeg_binary()
            .ok_or_else(|| "FFmpeg is required to export Animated GIF (.gif) files.".to_string())?;
        let temp_v = unique_temp_media_path("gif-src", "bin");
        if url.contains(".m3u8") {
            if let Err(err) = download_hls_to_mp4_ffmpeg(&ffmpeg, url, &temp_v) {
                let _ = fs::remove_file(&temp_v);
                return Err(err);
            }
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
            let ff = ffmpeg.ok_or_else(|| "Cần có FFmpeg để tải luồng video HLS.".to_string())?;
            download_hls_to_mp4_ffmpeg(&ff, url, target_path)?;
            validate_or_remove_mp4(target_path)?;
            return Ok((target_path.to_path_buf(), None));
        }
        if let Some(a_url) = clean_audio {
            if let Some(ref ff) = ffmpeg {
                let temp_v = unique_temp_media_path("video", "bin");
                let temp_a = unique_temp_media_path("audio", "bin");
                if let Err(err) = curl_download_file(url, referer, ua, cookie_header, &temp_v) {
                    let _ = fs::remove_file(&temp_v);
                    let _ = fs::remove_file(&temp_a);
                    return Err(err);
                }
                validate_or_remove_video_input(&temp_v, true)?;
                let audio_ok = curl_download_file(a_url, referer, ua, cookie_header, &temp_a);
                let mux_ok = if audio_ok.is_ok() {
                    mux_video_audio_ffmpeg(ff, &temp_v, &temp_a, target_path)
                } else {
                    Err("Tải luồng âm thanh thất bại".to_string())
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
pub(super) fn fetch_media_with_fallbacks(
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
    // Every candidate is downloaded to a sibling temporary path. The existing
    // destination is replaced only after a candidate has completed successfully.
    let temp_ext = target_path
        .extension()
        .map(|ext| ext.to_string_lossy().into_owned())
        .filter(|ext| !ext.is_empty())
        .unwrap_or_else(|| "tmp".to_string());
    let candidates = std::iter::once((primary_url, audio_url, fallback_audio_url)).chain(
        fallback_candidates.iter().map(|(url, candidate_audio)| {
            (
                url.as_str(),
                candidate_audio.as_deref(),
                candidate_audio.as_deref().or(fallback_audio_url),
            )
        }),
    );

    let mut first_error = None;
    for (url, candidate_audio, candidate_fallback_audio) in candidates {
        let candidate_path = unique_temp_media_path_near(target_path, "candidate", &temp_ext);
        match fetch_media_to_path(
            url,
            media_type,
            target_ext,
            candidate_audio,
            candidate_fallback_audio,
            referer,
            ua,
            cookie_header,
            &candidate_path,
        ) {
            Ok((completed_path, warning)) => {
                if let Err(error) = replace_file_atomically(&completed_path, target_path) {
                    let _ = fs::remove_file(&completed_path);
                    let _ = fs::remove_file(&candidate_path);
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                    continue;
                }
                return Ok((target_path.to_path_buf(), warning));
            }
            Err(error) => {
                let _ = fs::remove_file(&candidate_path);
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
    }

    Err(first_error.unwrap_or_else(|| "Không có nguồn tải xuống khả dụng.".to_string()))
}

pub(super) fn fetch_audio_only_to_path(
    video_url: Option<&str>,
    audio_url: Option<&str>,
    music_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
) -> Result<(), String> {
    let Some(ffmpeg) = find_ffmpeg_binary() else {
        // TikTok's music.playUrl is commonly a standalone MP3. Preserve the
        // original stream when FFmpeg is unavailable instead of disabling
        // music downloads entirely.
        let mut last_error: Option<String> = None;
        let mut attempted = false;
        for candidate in [audio_url, music_url].into_iter().flatten() {
            let direct_url = candidate.trim();
            let Some(extension) = direct_audio_extension(direct_url) else { continue; };
            attempted = true;
            let temp_audio = unique_temp_media_path("music-src", extension);
            if let Err(error) =
                curl_download_file(direct_url, referer, ua, cookie_header, &temp_audio)
            {
                let _ = fs::remove_file(&temp_audio);
                last_error = Some(error);
                continue;
            }
            let validation = if extension == "mp3" {
                validate_file_header_or_remove(&temp_audio, is_valid_mp3_header,
                    "TikTok returned an invalid MP3 stream or an HTML error page.")
            } else {
                validate_file_header_or_remove(&temp_audio, is_valid_mp4_header,
                    "TikTok returned an invalid M4A stream or an HTML error page.")
            };
            if let Err(error) = validation {
                last_error = Some(error);
                continue;
            }
            replace_file_atomically(&temp_audio, target_path)?;
            return Ok(());
        }
        if let Some(error) = last_error {
            return Err(error);
        }
        return Err(if attempted {
            "TikTok did not provide a usable direct MP3/M4A audio stream.".to_string()
        } else {
            "FFmpeg is unavailable and TikTok did not provide a direct MP3/M4A audio stream."
                .to_string()
        });
    };

    // Try each distinct TikTok audio URL. Keep the last error instead of
    // silently swallowing 403/expired-signature failures; a different music
    // URL or the video's embedded audio may still work.
    let mut last_audio_error: Option<String> = None;
    let mut attempted_audio_urls = std::collections::HashSet::new();
    for candidate in [audio_url, music_url].into_iter().flatten() {
        let clean = candidate.trim();
        if !is_tiktok_media_url(clean) || !attempted_audio_urls.insert(clean.to_string()) {
            continue;
        }
        let temp_a = unique_temp_media_path("audio-src", "bin");
        match curl_download_file(clean, referer, ua, cookie_header, &temp_a) {
            Ok(_) => {
                let ext_res = extract_audio_mp3_ffmpeg(&ffmpeg, &temp_a, target_path);
                let _ = fs::remove_file(&temp_a);
                match ext_res {
                    Ok(()) => {
                        validate_or_remove_mp3(target_path)?;
                        return Ok(());
                    }
                    Err(error) => last_audio_error = Some(error),
                }
            }
            Err(error) => {
                let _ = fs::remove_file(&temp_a);
                last_audio_error = Some(error);
            }
        }
    }

    let Some(v_url) = video_url.map(str::trim).filter(|s| is_safe_http_url(s)) else {
        return Err(last_audio_error.unwrap_or_else(|| {
            "Không tìm thấy nguồn âm thanh hoặc video có thể tải để trích xuất MP3.".to_string()
        }));
    };
    let temp_v = unique_temp_media_path("audio-vid", "bin");
    let download_result = if v_url.contains(".m3u8") {
        download_hls_to_mp4_ffmpeg(&ffmpeg, v_url, &temp_v)
    } else {
        curl_download_file(v_url, referer, ua, cookie_header, &temp_v).map(|_| ())
    };
    if let Err(error) = download_result {
        let _ = fs::remove_file(&temp_v);
        return Err(error);
    }
    validate_or_remove_video_input(&temp_v, true)?;
    let streams = probe_media_streams(&ffmpeg, &temp_v);
    if streams.audio_state == Mp4AudioState::Missing {
        let _ = fs::remove_file(&temp_v);
        return Err("Luồng video TikTok này không có track âm thanh để trích xuất.".to_string());
    }
    let res = extract_audio_mp3_ffmpeg_with_streams(&ffmpeg, &temp_v, target_path, Some(&streams));
    let _ = fs::remove_file(&temp_v);
    res?;
    validate_or_remove_mp3(target_path)?;
    Ok(())
}
