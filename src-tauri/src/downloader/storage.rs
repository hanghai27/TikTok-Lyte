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
    let head = read_file_head(path, 64).map_err(|error| {
        let _ = fs::remove_file(path);
        error
    })?;
    if valid(&head) {
        return Ok(());
    }
    let _ = fs::remove_file(path);
    Err(message.to_string())
}

pub(super) fn validate_or_remove_video_input(
    path: &Path,
    _allow_webm: bool,
) -> Result<(), String> {
    validate_file_header_or_remove(
        path,
        |head| is_valid_download_video_header(head, false),
        "TikTok returned an invalid MP4 stream or HTML error page.",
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
) -> Vec<String> {
    let mut urls = Vec::new();
    for format in &item.formats {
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

#[allow(clippy::too_many_arguments)]
pub(super) fn fetch_media_to_path(
    url: &str,
    media_type: &str,
    _target_ext: &str,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
) -> Result<(PathBuf, Option<String>), String> {
    if !is_tiktok_media_url(url) {
        return Err("URL media không thuộc CDN TikTok hợp lệ.".into());
    }

    if media_type.eq_ignore_ascii_case("video") {
        if url.to_ascii_lowercase().contains(".m3u8") {
            return Err("Nguồn này là HLS; chỉ hỗ trợ tải video MP4 trực tiếp.".into());
        }
        curl_download_file(url, referer, ua, cookie_header, target_path)?;
        validate_or_remove_mp4(target_path)?;
        return Ok((target_path.to_path_buf(), None));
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
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    target_path: &Path,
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
            referer,
            ua,
            cookie_header,
            &candidate,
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
