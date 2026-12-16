use super::*;

/// Pick the format for an item: explicit `format_id` first, then the first
fn pick_item_format<'a>(item: &'a MediaItem, format_id: Option<&str>) -> Option<&'a MediaFormat> {
    format_id
        .and_then(|id| item.formats.iter().find(|f| f.id == id))
        .or_else(|| item.formats.first())
}

/// Return the requested item, falling back to the first item when the index is stale.
fn selected_item(post: &InspectedPost, item_index: usize) -> Option<&MediaItem> {
    post.items.get(item_index).or_else(|| post.items.first())
}

/// Slide-aware file stem for one media item of a post.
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

/// Save raw bytes (video/image/text/json) into `Downloads/TikTok-Lyte/` with atomic write and byte validation.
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
        if media_type.eq_ignore_ascii_case("video") {
            if !is_valid_download_video_header(&data) {
                return Err("Dữ liệu tải xuống không phải MP4 hợp lệ.".to_string());
            }
            let temp_path = write_bytes_to_temp_near(&target_path, "vbytes", "mp4", &data)?;
            replace_file_atomically(&temp_path, &target_path)?;
            validate_or_remove_mp4(&target_path, ffmpeg_path.as_deref())?;
            return Ok(target_path.to_string_lossy().into_owned());
        }
        if media_type.eq_ignore_ascii_case("image") {
            if !is_valid_image_header(&data) {
                return Err(
                    "TikTok không trả về dữ liệu hình ảnh (liên kết có thể đã hết hạn hoặc máy chủ trả về trang lỗi HTML)."
                        .to_string(),
                );
            }
            let temp_path =
                write_bytes_to_temp_near(&target_path, "ibytes", "tmp", &data)?;
            replace_file_atomically(&temp_path, &target_path)?;
            return Ok(target_path.to_string_lossy().into_owned());
        }
        let temp_path = write_bytes_to_temp_near(&target_path, "bytes", ext, &data)?;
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

/// Execute a user selection: MP4/image, caption, or full-post bundle.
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

    // Bundle mode tracks progress per item; other modes report byte progress.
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
        let item = final_post
            .items
            .get(item_index)
            .filter(|item| item.kind == "video")
            .or_else(|| final_post.items.iter().find(|item| item.kind == "video"));
        let selected_format = item.and_then(|item| pick_item_format(item, format_id.as_deref()));
        let video_url = selected_format.map(|format| format.video_url.clone());
        let dash_audio_url = selected_format.and_then(|format| format.audio_url.clone());
        let music_url = final_post.music_url.clone();
        if video_url.is_none() && music_url.is_none() {
            return Err(
                "Bài đăng không có music.playUrl hoặc luồng MP4 để trích xuất âm thanh."
                    .to_string(),
            );
        }
        let stem = item
            .map(|item| item_file_stem(&final_post, item))
            .unwrap_or_else(|| {
                build_source_filename_stem(
                    &final_post.username,
                    &final_post.created_at,
                    &final_post.video_id,
                )
            });
        let target_path = target_path_in_downloads(app, "m4a", None, Some(&stem), false)?;
        let saved_path = target_path.to_string_lossy().into_owned();
        tokio::task::spawn_blocking(move || {
            fetch_audio_only_to_path(
                video_url.as_deref(),
                dash_audio_url.as_deref(),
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
        return Ok(DownloadOutcome {
            saved_paths: vec![saved_path],
            caption_path: None,
            metadata_path: None,
            subfolder: None,
            warning: None,
        });
    }

    if mode.eq_ignore_ascii_case("single") {
        let item = selected_item(&final_post, item_index)
            .ok_or_else(|| "Không tìm thấy mục nội dung đã chọn.".to_string())?;
        let chosen = pick_item_format(item, format_id.as_deref())
            .ok_or_else(|| "Không có định dạng tải xuống phù hợp cho mục này.".to_string())?;
        if chosen.requires_mux && ffmpeg_path.is_none() {
            return Err(
                "Định dạng DASH này chỉ chứa video track riêng. Không có FFmpeg để ghép audio; hãy chọn luồng MP4 progressive có sẵn hình và tiếng."
                    .to_string(),
            );
        }

        let stem = item_file_stem(&final_post, item);
        let (effective_kind, target_ext) = media_kind_and_ext(item, chosen);
        let target_path = target_path_in_downloads(app, &target_ext, None, Some(&stem), false)?;
        let video_url = chosen.video_url.clone();
        let fallback_candidates =
            collect_item_fallback_candidates(item, &video_url, ffmpeg_path.is_some());
        let fallback_audio_url = if ffmpeg_path.is_some() {
            chosen
                .audio_url
                .clone()
                .or_else(|| final_post.music_url.clone())
        } else {
            None
        };
        let ext_owned = target_ext;
        let (final_path, warning) = tokio::task::spawn_blocking(move || {
            fetch_media_with_fallbacks(
                &video_url,
                &fallback_candidates,
                &effective_kind,
                &ext_owned,
                fallback_audio_url.as_deref(),
                &referer,
                &ua,
                cookie_header.as_deref(),
                &target_path,
                ffmpeg_path.as_deref(),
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

    // completed_items đếm cả item skip để progress đạt 100% (bug #1).
    let mut completed_items = 0usize;
    for (idx, item) in final_post.items.iter().enumerate() {
        // The user-picked item honors `format_id` (same rule as `single`);
        // every other item takes its first available format.
        let chosen = if idx == item_index {
            pick_item_format(item, format_id.as_deref())
        } else {
            pick_item_format(item, None)
        };
        let Some(fmt) = chosen else {
            completed_items += 1;
            emit_progress(completed_items);
            continue;
        };
        if fmt.requires_mux && ffmpeg_path.is_none() {
            indexed_results.push((
                idx,
                Err("Bỏ qua luồng DASH video-only vì không có FFmpeg để ghép audio; không lưu MP4 bị mất tiếng.".to_string()),
            ));
            completed_items += 1;
            emit_progress(completed_items);
            continue;
        }
        let stem = item_slide_stem(&post_stem, idx, item_count);
        let (effective_kind, target_ext) = media_kind_and_ext(item, fmt);
        let target_path =
            target_path_in_downloads(app, &target_ext, Some(&subfolder), Some(&stem), false)?;
        let v_url = fmt.video_url.clone();
        let fallback_candidates =
            collect_item_fallback_candidates(item, &v_url, ffmpeg_path.is_some());
        let fallback_audio_url = if ffmpeg_path.is_some() {
            fmt.audio_url
                .clone()
                .or_else(|| final_post.music_url.clone())
        } else {
            None
        };
        let ffmpeg_clone = ffmpeg_path.clone();
        let ext_owned = target_ext;
        let ref_clone = referer.clone();
        let ua_clone = ua.clone();
        let cookie_clone = cookie_header.clone();

        while join_set.len() >= 6 {
            if let Some(joined) = join_set.join_next().await {
                indexed_results.push(joined.map_err(|e| e.to_string())?);
                completed_items += 1;
                emit_progress(completed_items);
            }
        }

        join_set.spawn_blocking(move || {
            let res = fetch_media_with_fallbacks(
                &v_url,
                &fallback_candidates,
                &effective_kind,
                &ext_owned,
                fallback_audio_url.as_deref(),
                &ref_clone,
                &ua_clone,
                cookie_clone.as_deref(),
                &target_path,
                ffmpeg_clone.as_deref(),
            );
            (idx, res)
        });
    }

    while let Some(joined) = join_set.join_next().await {
        indexed_results.push(joined.map_err(|e| e.to_string())?);
        completed_items += 1;
        emit_progress(completed_items);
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
            format!("Không thể tải xuống các mục [{slide_list}].")
        } else {
            format!("Các mục [{slide_list}] tải xuống thất bại ({detail}).")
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
        return Err(first_warning.unwrap_or_else(|| "Tải bài đăng thất bại.".to_string()));
    }

    Ok(DownloadOutcome {
        saved_paths,
        caption_path,
        metadata_path,
        subfolder: Some(subfolder),
        warning: first_warning,
    })
}
