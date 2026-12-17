use super::*;
use std::sync::Arc;

type BundleItemResult = (usize, Result<(PathBuf, Option<String>), String>);

fn pick_item_format<'a>(item: &'a MediaItem, format_id: Option<&str>) -> Option<&'a MediaFormat> {
    format_id
        .and_then(|id| item.formats.iter().find(|f| f.id == id))
        .or_else(|| item.formats.first())
}

fn pick_item_format_with_ffmpeg<'a>(
    item: &'a MediaItem,
    format_id: Option<&str>,
    has_ffmpeg: bool,
) -> Option<&'a MediaFormat> {
    let chosen = pick_item_format(item, format_id)?;
    if chosen.requires_mux && !has_ffmpeg {
        return item
            .formats
            .iter()
            .find(|f| !f.requires_mux)
            .or(Some(chosen));
    }
    Some(chosen)
}

fn selected_item(post: &InspectedPost, item_index: usize) -> Option<&MediaItem> {
    post.items.get(item_index).or_else(|| post.items.first())
}

fn item_file_stem(post: &InspectedPost, item: &MediaItem) -> String {
    let base = build_source_filename_stem(&post.username, &post.created_at, &post.video_id);
    item_slide_stem(&base, item.index, post.items.len())
}

fn media_kind_and_ext(item: &MediaItem, fmt: &MediaFormat) -> (String, String) {
    (
        item.kind.clone(),
        if item.kind == "video" {
            "mp4".into()
        } else {
            fmt.ext.clone()
        },
    )
}

fn resolve_fallback_audio_url(
    chosen: &MediaFormat,
    post: &InspectedPost,
    has_ffmpeg: bool,
) -> Option<String> {
    if !has_ffmpeg {
        return None;
    }
    chosen.audio_url.clone().or_else(|| post.music_url.clone())
}

fn emit_bundle_progress(
    app: &AppHandle,
    downloader_window_label: Option<&str>,
    completed: usize,
    total: usize,
) {
    if let Some(label) = downloader_window_label {
        emit_downloader_json(
            app,
            label,
            serde_json::json!({ "completed": completed, "total": total }),
        );
    }
}

/// Save raw bytes (video/image/text/json) into `Downloads/TikTok-Lyte/`.
async fn save_media_bytes(
    app: &AppHandle,
    data: Vec<u8>,
    media_type: String,
    subfolder: Option<String>,
    file_stem: Option<String>,
) -> Result<String, String> {
    if data.is_empty() {
        return Err("TikTok trả về dữ liệu nội dung trống.".to_string());
    }
    let ext = media_extension(&media_type);
    let allow_overwrite = subfolder.is_some() && matches!(ext, "txt" | "json");
    let target_path = target_path_in_downloads(
        app,
        ext,
        subfolder.as_deref(),
        file_stem.as_deref(),
        allow_overwrite,
    )?;

    let ffmpeg_path = find_ffmpeg_binary_with_app(app);
    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let is_video = media_type.eq_ignore_ascii_case("video");
        let is_image = media_type.eq_ignore_ascii_case("image");
        if is_video && !is_valid_download_video_header(&data) {
            return Err("Dữ liệu tải xuống không phải MP4 hợp lệ.".to_string());
        }
        if is_image && !is_valid_image_header(&data) {
            return Err(
                "TikTok không trả về dữ liệu hình ảnh (liên kết có thể đã hết hạn hoặc máy chủ \
                 trả về trang lỗi HTML)."
                    .to_string(),
            );
        }

        let (tag, tmp_ext) = if is_video {
            ("vbytes", "mp4")
        } else if is_image {
            ("ibytes", "tmp")
        } else {
            ("bytes", ext)
        };
        let temp_path =
            TempFileGuard::new(write_bytes_to_temp_near(&target_path, tag, tmp_ext, &data)?);
        replace_file_atomically(temp_path.path(), &target_path)?;
        let _ = temp_path.disarm();
        if is_video {
            validate_or_remove_mp4(&target_path, ffmpeg_path.as_deref())?;
        }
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

fn collect_audio_extraction_sources(
    item: Option<&MediaItem>,
    selected_format: Option<&MediaFormat>,
) -> (Vec<String>, Vec<String>) {
    let mut dash_audio_urls = Vec::new();
    let mut seen_audio = HashSet::new();
    let push_audio = |list: &mut Vec<String>, seen: &mut HashSet<String>, url: Option<&str>| {
        if let Some(clean) = url.map(str::trim).filter(|u| !u.is_empty()) {
            if seen.insert(clean.to_string()) {
                list.push(clean.to_string());
            }
        }
    };
    if let Some(fmt) = selected_format {
        push_audio(
            &mut dash_audio_urls,
            &mut seen_audio,
            fmt.audio_url.as_deref(),
        );
    }
    if let Some(it) = item {
        for fmt in &it.formats {
            push_audio(
                &mut dash_audio_urls,
                &mut seen_audio,
                fmt.audio_url.as_deref(),
            );
        }
    }

    let mut video_urls = Vec::new();
    let mut seen_video = HashSet::new();
    let push_video = |list: &mut Vec<String>, seen: &mut HashSet<String>, url: &str| {
        let clean = url.trim();
        if !clean.is_empty() && seen.insert(clean.to_string()) {
            list.push(clean.to_string());
        }
    };

    if let Some(it) = item {
        // Prefer progressive MP4s first since they always bundle audio + video.
        for fmt in it.formats.iter().filter(|f| !f.requires_mux) {
            push_video(&mut video_urls, &mut seen_video, &fmt.video_url);
            for fb in &fmt.fallback_urls {
                push_video(&mut video_urls, &mut seen_video, fb);
            }
        }
    }
    if let Some(fmt) = selected_format {
        push_video(&mut video_urls, &mut seen_video, &fmt.video_url);
        for fb in &fmt.fallback_urls {
            push_video(&mut video_urls, &mut seen_video, fb);
        }
    }
    if let Some(it) = item {
        for fmt in &it.formats {
            push_video(&mut video_urls, &mut seen_video, &fmt.video_url);
            for fb in &fmt.fallback_urls {
                push_video(&mut video_urls, &mut seen_video, fb);
            }
        }
    }

    (video_urls, dash_audio_urls)
}

#[allow(clippy::too_many_arguments)]
async fn download_audio_mode(
    app: &AppHandle,
    post: &InspectedPost,
    item_index: usize,
    format_id: Option<&str>,
    referer: String,
    ua: String,
    cookie_header: Option<String>,
    ffmpeg_path: Option<PathBuf>,
) -> Result<DownloadOutcome, String> {
    let item = post
        .items
        .get(item_index)
        .filter(|item| item.kind == "video")
        .or_else(|| post.items.iter().find(|item| item.kind == "video"));
    let selected_format = item.and_then(|item| pick_item_format(item, format_id));
    let (video_urls, dash_audio_urls) = collect_audio_extraction_sources(item, selected_format);
    let music_url = post.music_url.clone();
    if video_urls.is_empty() && dash_audio_urls.is_empty() && music_url.is_none() {
        return Err(
            "Bài đăng không có music.playUrl hoặc luồng MP4 để trích xuất âm thanh.".to_string(),
        );
    }

    let stem = item
        .map(|item| item_file_stem(post, item))
        .unwrap_or_else(|| {
            build_source_filename_stem(&post.username, &post.created_at, &post.video_id)
        });
    let target_path = target_path_in_downloads(app, "m4a", None, Some(&stem), false)?;
    let saved_path = target_path.to_string_lossy().into_owned();
    tokio::task::spawn_blocking(move || {
        fetch_audio_only_to_path(
            &video_urls,
            &dash_audio_urls,
            music_url.as_deref(),
            &referer,
            &ua,
            cookie_header.as_deref(),
            &target_path,
            ffmpeg_path.as_deref(),
        )
    })
    .await
    .map_err(|error| error.to_string())??;

    Ok(DownloadOutcome {
        saved_paths: vec![saved_path],
        caption_path: None,
        metadata_path: None,
        subfolder: None,
        warning: None,
    })
}

#[allow(clippy::too_many_arguments)]
async fn download_single_mode(
    app: &AppHandle,
    post: &InspectedPost,
    item_index: usize,
    format_id: Option<&str>,
    referer: String,
    ua: String,
    cookie_header: Option<String>,
    ffmpeg_path: Option<PathBuf>,
) -> Result<DownloadOutcome, String> {
    let item = selected_item(post, item_index)
        .ok_or_else(|| "Không tìm thấy mục nội dung đã chọn.".to_string())?;
    let chosen = pick_item_format_with_ffmpeg(item, format_id, ffmpeg_path.is_some())
        .ok_or_else(|| "Không có định dạng tải xuống phù hợp cho mục này.".to_string())?;
    if chosen.requires_mux && ffmpeg_path.is_none() {
        return Err(
            "Định dạng DASH này chỉ chứa video track riêng. Không có FFmpeg để ghép audio và \
             bài đăng không có luồng MP4 progressive dự phòng."
                .to_string(),
        );
    }

    let stem = item_file_stem(post, item);
    let (effective_kind, target_ext) = media_kind_and_ext(item, chosen);
    let target_path = target_path_in_downloads(app, &target_ext, None, Some(&stem), false)?;
    let primary = MediaCandidate {
        url: chosen.video_url.clone(),
        requires_mux: chosen.requires_mux,
        audio_url: resolve_fallback_audio_url(chosen, post, ffmpeg_path.is_some()),
    };
    let fallback_candidates = collect_item_fallback_candidates(
        item,
        chosen,
        ffmpeg_path.is_some(),
        post.music_url.as_deref(),
    );

    let (final_path, warning) = tokio::task::spawn_blocking(move || {
        fetch_media_with_fallbacks(
            &primary,
            &fallback_candidates,
            &effective_kind,
            &referer,
            &ua,
            cookie_header.as_deref(),
            &target_path,
            ffmpeg_path.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    Ok(DownloadOutcome {
        saved_paths: vec![final_path.to_string_lossy().into_owned()],
        caption_path: None,
        metadata_path: None,
        subfolder: None,
        warning,
    })
}

fn summarize_bundle_results(
    mut indexed_results: Vec<BundleItemResult>,
) -> (Vec<String>, Option<String>) {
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
            format!("Không thể tải xuống các mục [{slide_list}].")
        } else {
            format!("Các mục [{slide_list}] tải xuống thất bại ({detail}).")
        });
    }
    (saved_paths, first_warning)
}

#[allow(clippy::too_many_arguments)]
async fn download_bundle_mode(
    app: &AppHandle,
    post: &InspectedPost,
    item_index: usize,
    format_id: Option<&str>,
    referer: &str,
    ua: &str,
    cookie_header: Option<&str>,
    ffmpeg_path: Option<PathBuf>,
    downloader_window_label: Option<&str>,
) -> Result<DownloadOutcome, String> {
    let post_stem = build_source_filename_stem(&post.username, &post.created_at, &post.video_id);
    let subfolder = post_stem.clone();
    let item_count = post.items.len();
    let mut indexed_results: Vec<BundleItemResult> = Vec::with_capacity(item_count);
    let mut join_set = tokio::task::JoinSet::new();
    let mut completed_items = 0usize;
    let shared_ffmpeg: Arc<Option<PathBuf>> = Arc::new(ffmpeg_path);
    let shared_referer: Arc<str> = Arc::from(referer);
    let shared_ua: Arc<str> = Arc::from(ua);
    let shared_cookie: Option<Arc<str>> = cookie_header.map(Arc::from);
    let has_ffmpeg = shared_ffmpeg.is_some();

    for (idx, item) in post.items.iter().enumerate() {
        let chosen = if idx == item_index {
            pick_item_format_with_ffmpeg(item, format_id, has_ffmpeg)
        } else {
            pick_item_format_with_ffmpeg(item, None, has_ffmpeg)
        };
        let Some(fmt) = chosen else {
            completed_items += 1;
            emit_bundle_progress(app, downloader_window_label, completed_items, item_count);
            continue;
        };
        if fmt.requires_mux && !has_ffmpeg {
            indexed_results.push((
                idx,
                Err(
                    "Bỏ qua luồng DASH video-only vì không có FFmpeg để ghép audio và không có \
                     luồng MP4 progressive dự phòng."
                        .to_string(),
                ),
            ));
            completed_items += 1;
            emit_bundle_progress(app, downloader_window_label, completed_items, item_count);
            continue;
        }

        let stem = item_slide_stem(&post_stem, idx, item_count);
        let (effective_kind, target_ext) = media_kind_and_ext(item, fmt);
        let target_path =
            target_path_in_downloads(app, &target_ext, Some(&subfolder), Some(&stem), false)?;
        let primary = MediaCandidate {
            url: fmt.video_url.clone(),
            requires_mux: fmt.requires_mux,
            audio_url: resolve_fallback_audio_url(fmt, post, has_ffmpeg),
        };
        let fallback_candidates = collect_item_fallback_candidates(
            item,
            fmt,
            has_ffmpeg,
            post.music_url.as_deref(),
        );
        let ffmpeg_ref = Arc::clone(&shared_ffmpeg);
        let ref_ref = Arc::clone(&shared_referer);
        let ua_ref = Arc::clone(&shared_ua);
        let cookie_ref = shared_cookie.as_ref().map(Arc::clone);

        while join_set.len() >= 6 {
            if let Some(joined) = join_set.join_next().await {
                indexed_results.push(joined.map_err(|e| e.to_string())?);
                completed_items += 1;
                emit_bundle_progress(app, downloader_window_label, completed_items, item_count);
            }
        }

        join_set.spawn_blocking(move || {
            let res = fetch_media_with_fallbacks(
                &primary,
                &fallback_candidates,
                &effective_kind,
                &ref_ref,
                &ua_ref,
                cookie_ref.as_deref(),
                &target_path,
                ffmpeg_ref.as_deref(),
            );
            (idx, res)
        });
    }

    while let Some(joined) = join_set.join_next().await {
        indexed_results.push(joined.map_err(|e| e.to_string())?);
        completed_items += 1;
        emit_bundle_progress(app, downloader_window_label, completed_items, item_count);
    }

    let (saved_paths, warning) = summarize_bundle_results(indexed_results);
    let caption_path = save_caption_file(
        app,
        post.clone(),
        None,
        Some(subfolder.clone()),
        Some("caption".to_string()),
    )
    .await
    .ok();
    let metadata_path = match build_metadata_json(post) {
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
        return Err(warning.unwrap_or_else(|| "Tải bài đăng thất bại.".to_string()));
    }

    Ok(DownloadOutcome {
        saved_paths,
        caption_path,
        metadata_path,
        subfolder: Some(subfolder),
        warning,
    })
}

/// Execute a user selection: MP4/image, audio-only M4A, caption, or full-post bundle.
#[allow(clippy::too_many_arguments)]
pub async fn download_post_selection(
    app: &AppHandle,
    post: InspectedPost,
    item_index: usize,
    format_id: Option<String>,
    mode: String,
    custom_caption: Option<String>,
    cookie_header: Option<String>,
    user_agent: Option<String>,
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

    if !mode.eq_ignore_ascii_case("single")
        && !mode.eq_ignore_ascii_case("audio")
        && !mode.eq_ignore_ascii_case("bundle")
    {
        return Err("Chế độ tải xuống không được hỗ trợ.".to_string());
    }
    if final_post.items.is_empty() && !mode.eq_ignore_ascii_case("audio") {
        return Err(
            "Không tìm thấy video hoặc hình ảnh có thể tải xuống trong bài đăng này.".to_string(),
        );
    }

    let _progress_guard = if mode.eq_ignore_ascii_case("bundle") {
        None
    } else {
        Some(ProgressSinkGuard::register(
            app,
            downloader_window_label.unwrap_or("downloader"),
        ))
    };
    let referer = "https://www.tiktok.com/".to_string();
    let ffmpeg_path = find_ffmpeg_binary_with_app(app);
    let ua = user_agent
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "Không nhận được User-Agent của WebView đang hoạt động.".to_string())?;

    if mode.eq_ignore_ascii_case("audio") {
        return download_audio_mode(
            app,
            &final_post,
            item_index,
            format_id.as_deref(),
            referer,
            ua,
            cookie_header,
            ffmpeg_path,
        )
        .await;
    }
    if mode.eq_ignore_ascii_case("single") {
        return download_single_mode(
            app,
            &final_post,
            item_index,
            format_id.as_deref(),
            referer,
            ua,
            cookie_header,
            ffmpeg_path,
        )
        .await;
    }
    download_bundle_mode(
        app,
        &final_post,
        item_index,
        format_id.as_deref(),
        &referer,
        &ua,
        cookie_header.as_deref(),
        ffmpeg_path,
        downloader_window_label,
    )
    .await
}
