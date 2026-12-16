use super::*;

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
    valid: impl FnOnce(&[u8]) -> bool,
    message: &str,
) -> Result<(), String> {
    let head = read_file_head(path, 64).inspect_err(|_| {
        let _ = fs::remove_file(path);
    })?;
    if valid(&head) {
        return Ok(());
    }
    let _ = fs::remove_file(path);
    Err(message.to_string())
}

pub(super) fn validate_or_remove_video_input(path: &Path) -> Result<(), String> {
    validate_file_header_or_remove(
        path,
        is_valid_download_video_header,
        "TikTok returned an invalid MP4 stream or HTML error page.",
    )
}

pub(super) fn validate_or_remove_mp4(path: &Path, ffmpeg: Option<&Path>) -> Result<(), String> {
    // Always reject HTML/error payloads and malformed MP4 headers. FFmpeg is
    // an optional deep validator, never a prerequisite for saving progressive MP4.
    validate_or_remove_video_input(path)?;
    let Some(ffmpeg) = ffmpeg else {
        return Ok(());
    };
    if !ffmpeg_has_video_stream(ffmpeg, path) {
        let _ = fs::remove_file(path);
        return Err(
            "MP4 tải về không có video track hợp lệ (0:v:0); nguồn có thể là DASH audio-only."
                .to_string(),
        );
    }
    Ok(())
}

pub(super) fn validate_or_remove_image(path: &Path) -> Result<(), String> {
    validate_file_header_or_remove(
        path,
        is_valid_image_header,
        "TikTok returned a non-image response (expired link or HTML error page).",
    )
}

pub(super) fn collect_item_fallback_candidates(item: &MediaItem, primary_url: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let ffmpeg_available = find_ffmpeg_binary().is_some();
    for format in &item.formats {
        // Never fall back from a progressive MP4 to a video-only DASH stream
        // when no local FFmpeg exists to mux its separate audio track.
        if format.requires_mux && !ffmpeg_available {
            continue;
        }
        if format.video_url != primary_url && !urls.contains(&format.video_url) {
            urls.push(format.video_url.clone());
        }
        for url in &format.fallback_urls {
            if url != primary_url && !urls.contains(url) {
                urls.push(url.clone());
            }
        }
    }
    urls
}

/// If TikTok supplied a separate music.playUrl and the MP4 has no audio,
/// mux that stream into the MP4 using lossless stream copy. A mux failure does
/// not discard the original video download.
fn mux_missing_video_audio(
    video_path: &Path,
    music_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    ffmpeg_override: Option<&Path>,
) -> Option<String> {
    let music_url = music_url.filter(|url| is_tiktok_media_url(url))?;
    let Some(ffmpeg) = ffmpeg_override
        .map(Path::to_path_buf)
        .or_else(find_ffmpeg_binary)
    else {
        return Some(
            "Không tìm thấy FFmpeg để ghép DASH audio vào MP4; video track được giữ riêng."
                .to_string(),
        );
    };
    if ffmpeg_has_audio_stream(&ffmpeg, video_path) {
        return None;
    }

    let temp_audio = unique_temp_media_path_near(video_path, "music", "audio");
    if let Err(error) = curl_download_file(music_url, referer, ua, cookie_header, &temp_audio) {
        let _ = fs::remove_file(&temp_audio);
        return Some(format!("Không thể tải luồng nhạc để ghép vào MP4: {error}"));
    }
    let head = read_file_head(&temp_audio, 64).unwrap_or_default();
    if !is_valid_audio_header(&head) {
        let _ = fs::remove_file(&temp_audio);
        return Some("TikTok trả về luồng nhạc không hợp lệ; video gốc vẫn được giữ.".to_string());
    }

    let temp_mp4 = unique_temp_media_path_near(video_path, "muxed", "mp4");
    let result = mux_video_audio_ffmpeg(&ffmpeg, video_path, &temp_audio, &temp_mp4)
        .and_then(|_| replace_file_atomically(&temp_mp4, video_path));
    let _ = fs::remove_file(&temp_audio);
    let _ = fs::remove_file(&temp_mp4);
    result
        .err()
        .map(|error| format!("Không thể ghép âm thanh vào MP4; video gốc vẫn được giữ: {error}"))
}

/// Save a standalone TikTok music stream directly when it is already M4A.
/// Other supported audio containers are remuxed to M4A with stream copy. If
/// music.playUrl is unavailable or fails, extract AAC from the selected MP4.
#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_audio_only_to_path(
    video_url: Option<&str>,
    dash_audio_url: Option<&str>,
    music_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
    ffmpeg_override: Option<&Path>,
) -> Result<(), String> {
    let mut direct_errors = Vec::new();
    let mut tried_urls = Vec::new();
    for url in [music_url, dash_audio_url].into_iter().flatten() {
        if !is_tiktok_media_url(url) || tried_urls.contains(&url) {
            continue;
        }
        tried_urls.push(url);
        let temp_audio = unique_temp_media_path_near(target_path, "music-source", "audio");
        match curl_download_file(url, referer, ua, cookie_header, &temp_audio) {
            Ok(_) => {
                let head = read_file_head(&temp_audio, 64).unwrap_or_default();
                if is_valid_m4a_header(&head) {
                    let is_audio_only = ffmpeg_override
                        .map(Path::to_path_buf)
                        .or_else(find_ffmpeg_binary)
                        .map_or(true, |ffmpeg| {
                            ffmpeg_has_aac_audio_stream(&ffmpeg, &temp_audio)
                                && !ffmpeg_has_video_stream(&ffmpeg, &temp_audio)
                        });
                    if is_audio_only && replace_file_atomically(&temp_audio, target_path).is_ok() {
                        return Ok(());
                    }
                }
                if is_valid_audio_header(&head) {
                    if let Some(ffmpeg) = ffmpeg_override
                        .map(Path::to_path_buf)
                        .or_else(find_ffmpeg_binary)
                    {
                        match extract_audio_aac_m4a_ffmpeg(&ffmpeg, &temp_audio, target_path) {
                            Ok(()) => {
                                let output_head =
                                    read_file_head(target_path, 64).unwrap_or_default();
                                if is_valid_m4a_header(&output_head)
                                    && ffmpeg_has_aac_audio_stream(&ffmpeg, target_path)
                                    && !ffmpeg_has_video_stream(&ffmpeg, target_path)
                                {
                                    let _ = fs::remove_file(&temp_audio);
                                    return Ok(());
                                }
                                direct_errors.push(
                                    "FFmpeg chạy xong nhưng đầu ra không phải M4A hợp lệ."
                                        .to_string(),
                                );
                            }
                            Err(error) => direct_errors.push(error),
                        }
                    } else {
                        direct_errors.push(
                            "Không tìm thấy FFmpeg để đóng gói luồng audio thành M4A.".to_string(),
                        );
                    }
                } else {
                    direct_errors.push(format!("Nguồn audio {url} trả về dữ liệu không hợp lệ."));
                }
            }
            Err(error) => direct_errors.push(format!("Không tải được nguồn audio {url}: {error}")),
        }
        let _ = fs::remove_file(&temp_audio);
    }

    let video_url = video_url
        .filter(|url| is_tiktok_media_url(url))
        .ok_or_else(|| {
            let detail = if direct_errors.is_empty() {
                String::new()
            } else {
                format!(" Chi tiết nguồn audio: {}", direct_errors.join(" | "))
            };
            format!("Không có music.playUrl hoặc luồng MP4 hợp lệ để trích xuất.{detail}")
        })?;
    let ffmpeg = ffmpeg_override
        .map(Path::to_path_buf)
        .or_else(find_ffmpeg_binary)
        .ok_or_else(|| {
            let detail = if direct_errors.is_empty() {
                String::new()
            } else {
                format!(" Lỗi nguồn audio: {}", direct_errors.join(" | "))
            };
            format!("Không tìm thấy FFmpeg để trích xuất M4A.{detail}")
        })?;
    let temp_video = unique_temp_media_path_near(target_path, "audio-video", "mp4");
    let download_result = curl_download_file(video_url, referer, ua, cookie_header, &temp_video);
    if let Err(error) = download_result {
        let _ = fs::remove_file(&temp_video);
        let detail = if direct_errors.is_empty() {
            String::new()
        } else {
            format!(" Lỗi nguồn audio: {}", direct_errors.join(" | "))
        };
        return Err(format!("{error}{detail}"));
    }
    let validation = validate_or_remove_mp4(&temp_video, Some(&ffmpeg));
    if let Err(error) = validation {
        let _ = fs::remove_file(&temp_video);
        let detail = if direct_errors.is_empty() {
            String::new()
        } else {
            format!(" Lỗi nguồn audio: {}", direct_errors.join(" | "))
        };
        return Err(format!("{error}{detail}"));
    }
    let extraction = extract_audio_aac_m4a_ffmpeg(&ffmpeg, &temp_video, target_path);
    let _ = fs::remove_file(&temp_video);
    if let Err(error) = extraction {
        let detail = if direct_errors.is_empty() {
            String::new()
        } else {
            format!(" Lỗi nguồn audio: {}", direct_errors.join(" | "))
        };
        return Err(format!("{error}{detail}"));
    }
    let head = read_file_head(target_path, 64).unwrap_or_default();
    if !is_valid_m4a_header(&head)
        || !ffmpeg_has_aac_audio_stream(&ffmpeg, target_path)
        || ffmpeg_has_video_stream(&ffmpeg, target_path)
    {
        let _ = fs::remove_file(target_path);
        return Err("FFmpeg không tạo được tệp M4A chỉ chứa track AAC hợp lệ.".to_string());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_media_to_path(
    url: &str,
    media_type: &str,
    _target_ext: &str,
    fallback_audio_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
    ffmpeg_override: Option<&Path>,
) -> Result<(PathBuf, Option<String>), String> {
    if !is_tiktok_media_url(url) {
        return Err("URL media không thuộc CDN TikTok hợp lệ.".into());
    }

    if media_type.eq_ignore_ascii_case("video") {
        if url.to_ascii_lowercase().contains(".m3u8") {
            return Err("Nguồn này là HLS; chỉ hỗ trợ tải video MP4 trực tiếp.".into());
        }
        curl_download_file(url, referer, ua, cookie_header, target_path)?;
        validate_or_remove_mp4(target_path, ffmpeg_override)?;
        let warning = mux_missing_video_audio(
            target_path,
            fallback_audio_url,
            referer,
            ua,
            cookie_header,
            ffmpeg_override,
        );
        return Ok((target_path.to_path_buf(), warning));
    }

    if media_type.eq_ignore_ascii_case("image") {
        let temp = unique_temp_media_path_near(target_path, "imgdl", "tmp");
        if let Err(error) = curl_download_file(url, referer, ua, cookie_header, &temp) {
            let _ = fs::remove_file(&temp);
            return Err(error);
        }
        validate_or_remove_image(&temp)?;
        replace_file_atomically(&temp, target_path)?;
        return Ok((target_path.to_path_buf(), None));
    }

    Err("Loại nội dung không được hỗ trợ.".into())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_media_with_fallbacks(
    primary_url: &str,
    fallbacks: &[String],
    media_type: &str,
    target_ext: &str,
    fallback_audio_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
    ffmpeg_override: Option<&Path>,
) -> Result<(PathBuf, Option<String>), String> {
    let ext = target_path
        .extension()
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "tmp".to_string());
    let mut first_error = None;

    for url in std::iter::once(primary_url).chain(fallbacks.iter().map(String::as_str)) {
        let candidate = unique_temp_media_path_near(target_path, "candidate", &ext);
        match fetch_media_to_path(
            url,
            media_type,
            target_ext,
            fallback_audio_url,
            referer,
            ua,
            cookie_header,
            &candidate,
            ffmpeg_override,
        ) {
            Ok((path, warning)) => {
                if let Err(error) = replace_file_atomically(&path, target_path) {
                    let _ = fs::remove_file(path);
                    first_error.get_or_insert(error);
                    continue;
                }
                return Ok((target_path.to_path_buf(), warning));
            }
            Err(error) => {
                let _ = fs::remove_file(&candidate);
                first_error.get_or_insert(error);
            }
        }
    }

    Err(first_error.unwrap_or_else(|| "Không có nguồn tải xuống khả dụng.".into()))
}
