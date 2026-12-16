use super::*;

/// RAII guard that removes a temporary file on drop unless disarmed after commit.
pub(super) struct TempFileGuard(Option<PathBuf>);

impl TempFileGuard {
    pub(super) fn new(path: PathBuf) -> Self {
        Self(Some(path))
    }

    pub(super) fn path(&self) -> &Path {
        self.0.as_deref().unwrap_or_else(|| Path::new(""))
    }

    pub(super) fn disarm(mut self) -> Option<PathBuf> {
        self.0.take()
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            let _ = fs::remove_file(path);
        }
    }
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

pub(super) fn resolve_download_dir_with_custom(
    default_downloads: PathBuf,
    custom_dir: Option<&str>,
) -> Result<PathBuf, String> {
    if let Some(raw) = custom_dir.map(str::trim).filter(|s| !s.is_empty()) {
        return crate::settings::validate_custom_download_dir(raw).ok_or_else(|| {
            "Thư mục tải xuống tùy chỉnh không hợp lệ (cần đường dẫn tuyệt đối, không chứa '..')."
                .to_string()
        });
    }
    Ok(default_downloads.join("TikTok-Lyte"))
}

fn prepare_download_folder(app: &AppHandle) -> Result<PathBuf, String> {
    let custom_dir = app
        .try_state::<crate::settings::SettingsState>()
        .and_then(|state| {
            state.0.lock().ok().and_then(|map| {
                map.get("downloadDir")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
            })
        });
    let default_downloads = app.path().download_dir().map_err(|e| e.to_string())?;
    let dir = resolve_download_dir_with_custom(default_downloads, custom_dir.as_deref())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn open_downloads_folder(app: &AppHandle) -> Result<(), String> {
    let dir = prepare_download_folder(app)?;
    open::that(&dir).map_err(|e| e.to_string())
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct MediaCandidate {
    pub url: String,
    pub requires_mux: bool,
    pub audio_url: Option<String>,
}

pub(super) fn collect_item_fallback_candidates(
    item: &MediaItem,
    chosen: &MediaFormat,
    ffmpeg_available: bool,
    fallback_music_url: Option<&str>,
) -> Vec<MediaCandidate> {
    let mut candidates = Vec::new();
    let mut seen_urls = HashSet::new();
    seen_urls.insert(chosen.video_url.clone());

    let push_candidate = |list: &mut Vec<MediaCandidate>,
                          seen: &mut HashSet<String>,
                          url: &str,
                          requires_mux: bool,
                          audio_url: Option<String>| {
        if url.trim().is_empty() || !seen.insert(url.to_string()) {
            return;
        }
        list.push(MediaCandidate {
            url: url.to_string(),
            requires_mux,
            audio_url,
        });
    };

    if !chosen.requires_mux || ffmpeg_available {
        let chosen_audio = chosen
            .audio_url
            .clone()
            .or_else(|| fallback_music_url.map(str::to_string));
        for url in &chosen.fallback_urls {
            push_candidate(
                &mut candidates,
                &mut seen_urls,
                url,
                chosen.requires_mux,
                chosen_audio.clone(),
            );
        }
    }

    for format in &item.formats {
        if format.requires_mux && !ffmpeg_available {
            continue;
        }
        let fmt_audio = format
            .audio_url
            .clone()
            .or_else(|| fallback_music_url.map(str::to_string));
        push_candidate(
            &mut candidates,
            &mut seen_urls,
            &format.video_url,
            format.requires_mux,
            fmt_audio.clone(),
        );
        for url in &format.fallback_urls {
            push_candidate(
                &mut candidates,
                &mut seen_urls,
                url,
                format.requires_mux,
                fmt_audio.clone(),
            );
        }
    }
    candidates
}

fn download_validated_audio_temp(
    ffmpeg: &Path,
    video_path: &Path,
    audio_url: &str,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
) -> Result<(TempFileGuard, ProbedMediaStreams), String> {
    let temp_audio = TempFileGuard::new(unique_temp_media_path_near(video_path, "music", "audio"));
    curl_download_file(audio_url, referer, ua, cookie_header, temp_audio.path())
        .map_err(|error| format!("Không thể tải luồng audio để ghép vào MP4: {error}"))?;
    let head = read_file_head(temp_audio.path(), 64).unwrap_or_default();
    if !is_valid_audio_header(&head) {
        return Err("TikTok trả về luồng audio không hợp lệ để ghép vào MP4.".to_string());
    }
    let audio_probe = probe_media_streams_ffmpeg(ffmpeg, temp_audio.path())?;
    if !audio_probe.has_audio() {
        return Err("Luồng audio tải về không chứa track âm thanh hợp lệ.".to_string());
    }
    Ok((temp_audio, audio_probe))
}

fn emit_mp4_finalize_status(video_probe: &ProbedMediaStreams, merging_external_audio: bool) {
    if !video_probe.is_h264_video() {
        emit_processing_progress(
            "Đang chuyển mã video sang H.264 + AAC bằng FFmpeg để tương thích mọi thiết bị...",
        );
    } else if merging_external_audio {
        emit_processing_progress("Đang ghép âm thanh AAC (-c:v copy +faststart)...");
    } else if !video_probe.is_aac_audio() && video_probe.has_audio() {
        emit_processing_progress("Đang chuẩn hóa âm thanh AAC (-c:v copy +faststart)...");
    } else {
        emit_processing_progress("Đang đóng gói H.264 + AAC (-c:v copy +faststart)...");
    }
}

fn verify_finalized_mp4(
    ffmpeg: &Path,
    video_path: &Path,
    require_audio: bool,
) -> Result<(), String> {
    let verified = probe_media_streams_ffmpeg(ffmpeg, video_path)?;
    if !verified.has_video() || (require_audio && !verified.has_audio()) {
        return Err("FFmpeg xử lý xong nhưng tệp MP4 thiếu track hình hoặc tiếng.".to_string());
    }
    Ok(())
}

/// Probe the downloaded video stream and either stream-copy H.264+AAC (`+faststart`)
/// or transcode HEVC/AV1/VP9 into H.264+AAC before saving the final MP4.
#[allow(clippy::too_many_arguments)]
fn finalize_downloaded_mp4(
    ffmpeg: &Path,
    video_path: &Path,
    requires_mux: bool,
    fallback_audio_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
) -> Result<Option<String>, String> {
    let video_probe = probe_media_streams_ffmpeg(ffmpeg, video_path).map_err(|error| {
        format!(
            "MP4 tải về không có video track hợp lệ (0:v:0); nguồn có thể là DASH audio-only. \
             ({error})"
        )
    })?;
    if !video_probe.has_video() {
        return Err(
            "MP4 tải về không có video track hợp lệ (0:v:0); nguồn có thể là DASH audio-only."
                .to_string(),
        );
    }

    if !video_probe.has_audio() {
        if requires_mux {
            let audio_url = fallback_audio_url
                .filter(|url| is_tiktok_media_url(url))
                .ok_or_else(|| {
                    "Luồng DASH chỉ có video nhưng thiếu URL audio hợp lệ; đã hủy để không lưu \
                     MP4 mất tiếng."
                        .to_string()
                })?;
            let (temp_audio, audio_probe) = download_validated_audio_temp(
                ffmpeg,
                video_path,
                audio_url,
                referer,
                ua,
                cookie_header,
            )?;
            emit_mp4_finalize_status(&video_probe, true);
            finalize_mp4_ffmpeg(
                ffmpeg,
                video_path,
                Some(temp_audio.path()),
                &video_probe,
                Some(&audio_probe),
                video_path,
            )?;
            verify_finalized_mp4(ffmpeg, video_path, true)?;
            return Ok(None);
        }

        let mut warning = None;
        if let Some(music_url) = fallback_audio_url.filter(|url| is_tiktok_media_url(url)) {
            match download_validated_audio_temp(
                ffmpeg,
                video_path,
                music_url,
                referer,
                ua,
                cookie_header,
            ) {
                Ok((temp_audio, audio_probe)) => {
                    emit_mp4_finalize_status(&video_probe, true);
                    match finalize_mp4_ffmpeg(
                        ffmpeg,
                        video_path,
                        Some(temp_audio.path()),
                        &video_probe,
                        Some(&audio_probe),
                        video_path,
                    ) {
                        Ok(()) => {
                            verify_finalized_mp4(ffmpeg, video_path, true)?;
                            return Ok(None);
                        }
                        Err(error) => {
                            warning = Some(format!(
                                "Không thể ghép âm thanh vào MP4; video gốc vẫn được giữ: {error}"
                            ));
                        }
                    }
                }
                Err(error) => {
                    warning = Some(format!(
                        "Không thể ghép âm thanh vào MP4; video gốc vẫn được giữ: {error}"
                    ));
                }
            }
        }

        emit_mp4_finalize_status(&video_probe, false);
        finalize_mp4_ffmpeg(ffmpeg, video_path, None, &video_probe, None, video_path)?;
        verify_finalized_mp4(ffmpeg, video_path, false)?;
        return Ok(warning);
    }

    emit_mp4_finalize_status(&video_probe, false);
    finalize_mp4_ffmpeg(ffmpeg, video_path, None, &video_probe, None, video_path)?;
    verify_finalized_mp4(ffmpeg, video_path, true)?;
    Ok(None)
}

fn is_valid_audio_only_m4a(path: &Path, ffmpeg: Option<&Path>) -> bool {
    let head = read_file_head(path, 64).unwrap_or_default();
    if !is_valid_m4a_header(&head) {
        return false;
    }
    ffmpeg.map_or(true, |ff| {
        ffmpeg_has_aac_audio_stream(ff, path) && !ffmpeg_has_video_stream(ff, path)
    })
}

fn format_audio_source_errors(errors: &[String], label: &str) -> String {
    if errors.is_empty() {
        String::new()
    } else {
        format!(" {label}: {}", errors.join(" | "))
    }
}

fn try_direct_audio_source(
    url: &str,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
    ffmpeg_override: Option<&Path>,
) -> Result<(), String> {
    let temp_audio = TempFileGuard::new(unique_temp_media_path_near(
        target_path,
        "music-source",
        "audio",
    ));
    curl_download_file(url, referer, ua, cookie_header, temp_audio.path())
        .map_err(|error| format!("Không tải được nguồn audio {url}: {error}"))?;

    let ffmpeg = resolve_ffmpeg(ffmpeg_override);
    let head = read_file_head(temp_audio.path(), 64).unwrap_or_default();
    if is_valid_audio_only_m4a(temp_audio.path(), ffmpeg.as_deref())
        && replace_file_atomically(temp_audio.path(), target_path).is_ok()
    {
        let _ = temp_audio.disarm();
        return Ok(());
    }

    if !is_valid_audio_header(&head) {
        return Err(format!("Nguồn audio {url} trả về dữ liệu không hợp lệ."));
    }

    let Some(ffmpeg) = ffmpeg else {
        return Err("Không tìm thấy FFmpeg để đóng gói luồng audio thành M4A.".to_string());
    };
    extract_audio_aac_m4a_ffmpeg(&ffmpeg, temp_audio.path(), target_path)?;
    if is_valid_audio_only_m4a(target_path, Some(&ffmpeg)) {
        return Ok(());
    }
    let _ = fs::remove_file(target_path);
    Err("FFmpeg chạy xong nhưng đầu ra không phải M4A hợp lệ.".to_string())
}

fn extract_audio_from_mp4(
    video_url: &str,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
    ffmpeg: &Path,
) -> Result<(), String> {
    let temp_video = TempFileGuard::new(unique_temp_media_path_near(
        target_path,
        "audio-video",
        "mp4",
    ));
    curl_download_file(video_url, referer, ua, cookie_header, temp_video.path())?;
    validate_or_remove_mp4(temp_video.path(), Some(ffmpeg))?;
    extract_audio_aac_m4a_ffmpeg(ffmpeg, temp_video.path(), target_path)?;
    if !is_valid_audio_only_m4a(target_path, Some(ffmpeg)) {
        let _ = fs::remove_file(target_path);
        return Err("FFmpeg không tạo được tệp M4A chỉ chứa track AAC hợp lệ.".to_string());
    }
    Ok(())
}

/// Linear M4A resolution: `music.playUrl` -> DASH AAC -> MP4 extraction (`-vn -map 0:a:0 -c:a copy`).
#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_audio_only_to_path(
    video_urls: &[String],
    dash_audio_urls: &[String],
    music_url: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
    ffmpeg_override: Option<&Path>,
) -> Result<(), String> {
    let mut direct_errors = Vec::new();
    let mut tried_urls = Vec::new();
    for url in music_url
        .into_iter()
        .chain(dash_audio_urls.iter().map(String::as_str))
    {
        if !is_tiktok_media_url(url) || tried_urls.contains(&url) {
            continue;
        }
        tried_urls.push(url);
        match try_direct_audio_source(
            url,
            referer,
            ua,
            cookie_header,
            target_path,
            ffmpeg_override,
        ) {
            Ok(()) => return Ok(()),
            Err(error) => direct_errors.push(error),
        }
    }

    let valid_videos: Vec<&str> = video_urls
        .iter()
        .map(String::as_str)
        .filter(|url| is_tiktok_media_url(url) && !url.to_ascii_lowercase().contains(".m3u8"))
        .collect();
    if valid_videos.is_empty() {
        return Err(format!(
            "Không có music.playUrl hoặc luồng MP4 hợp lệ để trích xuất.{}",
            format_audio_source_errors(&direct_errors, "Chi tiết nguồn audio")
        ));
    }
    let ffmpeg = resolve_ffmpeg(ffmpeg_override).ok_or_else(|| {
        format!(
            "Không tìm thấy FFmpeg để trích xuất M4A.{}",
            format_audio_source_errors(&direct_errors, "Lỗi nguồn audio")
        )
    })?;

    let mut video_errors = Vec::new();
    for video_url in valid_videos {
        match extract_audio_from_mp4(video_url, referer, ua, cookie_header, target_path, &ffmpeg) {
            Ok(()) => return Ok(()),
            Err(error) => video_errors.push(error),
        }
    }

    Err(format!(
        "{}{}",
        video_errors.join(" | "),
        format_audio_source_errors(&direct_errors, "Lỗi nguồn audio")
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_media_to_path(
    url: &str,
    media_type: &str,
    requires_mux: bool,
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
        validate_or_remove_video_input(target_path)?;
        let Some(ffmpeg) = resolve_ffmpeg(ffmpeg_override) else {
            if requires_mux {
                let _ = fs::remove_file(target_path);
                return Err("Không tìm thấy FFmpeg để ghép DASH audio vào MP4.".to_string());
            }
            return Ok((target_path.to_path_buf(), None));
        };
        let warning = match finalize_downloaded_mp4(
            &ffmpeg,
            target_path,
            requires_mux,
            fallback_audio_url,
            referer,
            ua,
            cookie_header,
        ) {
            Ok(warning) => warning,
            Err(error) => {
                let _ = fs::remove_file(target_path);
                return Err(error);
            }
        };
        return Ok((target_path.to_path_buf(), warning));
    }

    if media_type.eq_ignore_ascii_case("image") {
        let temp = TempFileGuard::new(unique_temp_media_path_near(target_path, "imgdl", "tmp"));
        curl_download_file(url, referer, ua, cookie_header, temp.path())?;
        validate_or_remove_image(temp.path())?;
        replace_file_atomically(temp.path(), target_path)?;
        let _ = temp.disarm();
        return Ok((target_path.to_path_buf(), None));
    }

    Err("Loại nội dung không được hỗ trợ.".into())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_media_with_fallbacks(
    primary: &MediaCandidate,
    fallbacks: &[MediaCandidate],
    media_type: &str,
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

    for cand in std::iter::once(primary).chain(fallbacks.iter()) {
        let temp_file =
            TempFileGuard::new(unique_temp_media_path_near(target_path, "candidate", &ext));
        match fetch_media_to_path(
            &cand.url,
            media_type,
            cand.requires_mux,
            cand.audio_url.as_deref(),
            referer,
            ua,
            cookie_header,
            temp_file.path(),
            ffmpeg_override,
        ) {
            Ok((path, warning)) => {
                if let Err(error) = replace_file_atomically(&path, target_path) {
                    first_error.get_or_insert(error);
                    continue;
                }
                let _ = temp_file.disarm();
                return Ok((target_path.to_path_buf(), warning));
            }
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }

    Err(first_error.unwrap_or_else(|| "Không có nguồn tải xuống khả dụng.".into()))
}
