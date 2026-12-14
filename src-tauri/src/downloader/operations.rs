use super::*;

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
    let target_path =
        target_path_in_downloads(app, ext, subfolder.as_deref(), file_stem.as_deref(), false)?;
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
    let allow_overwrite = subfolder.is_some() && matches!(ext, "txt" | "json");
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
            item.formats
                .iter()
                .find(|f| f.ext != "gif")
                .or_else(|| item.formats.first())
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
