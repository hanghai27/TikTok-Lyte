use super::*;

fn read_xml_attr(tag: &str, name: &str) -> Option<String> {
    let lower_tag = tag.to_ascii_lowercase();
    let needle = format!("{}=", name.to_ascii_lowercase());
    let mut offset = 0;
    while let Some(pos) = lower_tag[offset..].find(&needle) {
        let abs = offset + pos;
        let prev_ok = abs == 0
            || lower_tag.as_bytes()[abs - 1].is_ascii_whitespace()
            || lower_tag.as_bytes()[abs - 1] == b'<';
        let after = &tag[abs + needle.len()..];
        offset = abs + needle.len();
        if !prev_ok {
            continue;
        }
        let quote = after.chars().next()?;
        if quote != '"' && quote != '\'' {
            continue;
        }
        let value = &after[quote.len_utf8()..];
        if let Some(end) = value.find(quote) {
            return Some(unescape_url(&value[..end]));
        }
    }
    None
}

/// Byte offset just past the closing `>` of the tag opening at `from`,
/// ignoring `>` inside single/double quoted attribute values. Returns None
/// when the tag is unterminated. `self_closing` reports a trailing `/`.
fn xml_tag_end(source: &str, from: usize) -> Option<(usize, bool)> {
    let bytes = source.as_bytes();
    let mut i = from;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => {
                let self_closing = i > from && bytes[i - 1] == b'/';
                return Some((i + 1, self_closing));
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn tag_blocks<'a>(source: &'a str, tag: &str) -> Vec<&'a str> {
    let open_prefix = format!("<{}", tag.to_ascii_lowercase());
    let close_tag = format!("</{}>", tag.to_ascii_lowercase());
    let lower = source.to_ascii_lowercase();
    let mut blocks = Vec::new();
    let mut pos = 0;
    while let Some(start) = lower[pos..].find(&open_prefix) {
        let abs_start = pos + start;
        let next_char = lower.as_bytes().get(abs_start + open_prefix.len()).copied();
        if !matches!(next_char, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')) {
            pos = abs_start + open_prefix.len();
            continue;
        }
        let Some((open_end, self_closing)) = xml_tag_end(source, abs_start) else {
            break;
        };
        if self_closing {
            // `<Tag ... />` carries no inner content — skip so it cannot
            // swallow the closing tag of a later sibling.
            pos = open_end;
            continue;
        }
        if let Some(end_rel) = lower[open_end..].find(&close_tag) {
            let abs_end = open_end + end_rel + close_tag.len();
            blocks.push(&source[abs_start..abs_end]);
            pos = abs_end;
        } else {
            break;
        }
    }
    blocks
}

fn extract_tag_inner(block: &str, tag: &str) -> Option<String> {
    let lower = block.to_ascii_lowercase();
    let open = format!("<{}", tag.to_ascii_lowercase());
    let close = format!("</{}>", tag.to_ascii_lowercase());
    let start = lower.find(&open)?;
    let gt = xml_tag_end(block, start)?.0;
    let end = lower[gt..].find(&close)? + gt;
    Some(block[gt..end].trim().to_string())
}

pub fn video_codec_rank(codecs: &str) -> u8 {
    let c = codecs.trim().to_ascii_lowercase();
    if c.is_empty() {
        return 2;
    }
    if c.contains("avc1") || c.contains("avc3") || c.contains("h264") {
        4
    } else if c.contains("hev1")
        || c.contains("hvc1")
        || c.contains("hevc")
        || c.contains("h265")
        || c.contains("bytevc1")
    {
        3
    } else if c.contains("vp09") || c.contains("vp9") || c.contains("vp8") {
        1
    } else if c.contains("av01") || c.contains("av1") {
        0
    } else {
        2
    }
}

pub fn audio_codec_rank(codecs: &str) -> u8 {
    let c = codecs.trim().to_ascii_lowercase();
    if c.is_empty() {
        return 2;
    }
    if c.contains("mp4a") || c.contains("aac") {
        3
    } else if c.contains("opus") {
        0
    } else {
        1
    }
}

pub fn parse_dash_manifest(xml: &str) -> (Vec<DashTrack>, Vec<DashTrack>) {
    if xml.trim().is_empty() || !xml.to_ascii_lowercase().contains("<baseurl") {
        return (Vec::new(), Vec::new());
    }
    let mut videos = Vec::new();
    let mut audios = Vec::new();
    let sets = tag_blocks(xml, "AdaptationSet");
    let containers = if sets.is_empty() { vec![xml] } else { sets };

    for set in containers {
        let set_head = set.split('>').next().unwrap_or("");
        let set_mime = read_xml_attr(set_head, "mimeType")
            .or_else(|| read_xml_attr(set_head, "contentType"))
            .unwrap_or_default()
            .to_ascii_lowercase();

        for rep in tag_blocks(set, "Representation") {
            let rep_head = rep.split('>').next().unwrap_or("");
            let rep_mime = read_xml_attr(rep_head, "mimeType").unwrap_or_else(|| set_mime.clone());
            let codecs = read_xml_attr(rep_head, "codecs").unwrap_or_default();
            let width = read_xml_attr(rep_head, "width")
                .or_else(|| read_xml_attr(set_head, "width"))
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let height = read_xml_attr(rep_head, "height")
                .or_else(|| read_xml_attr(set_head, "height"))
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let bandwidth = read_xml_attr(rep_head, "bandwidth")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            let Some(raw_url) = extract_tag_inner(rep, "BaseURL") else {
                continue;
            };
            let Some(url) = sanitize_media_url(&raw_url) else {
                continue;
            };
            let lower_codecs = codecs.to_ascii_lowercase();
            let is_audio = rep_mime.contains("audio")
                || lower_codecs.starts_with("mp4a")
                || lower_codecs.contains("opus")
                || (width == 0
                    && height == 0
                    && (set_mime.contains("audio")
                        || rep_head.to_ascii_lowercase().contains("audiosamplingrate")));
            let track = DashTrack {
                url,
                width,
                height,
                bandwidth,
                codecs,
                is_audio,
            };
            if is_audio {
                audios.push(track);
            } else {
                videos.push(track);
            }
        }
    }

    videos.sort_by(|a, b| {
        let area_a = (a.width as u64) * (a.height as u64);
        let area_b = (b.width as u64) * (b.height as u64);
        area_b
            .cmp(&area_a)
            .then_with(|| video_codec_rank(&b.codecs).cmp(&video_codec_rank(&a.codecs)))
            .then_with(|| b.bandwidth.cmp(&a.bandwidth))
    });
    audios.sort_by(|a, b| {
        audio_codec_rank(&b.codecs)
            .cmp(&audio_codec_rank(&a.codecs))
            .then_with(|| b.bandwidth.cmp(&a.bandwidth))
    });
    (videos, audios)
}

fn format_resolution_label(width: u32, height: u32, bitrate: u64, codecs: &str, suffix: &str) -> String {
    let codec_tag = {
        let c = codecs.trim().to_ascii_lowercase();
        if c.contains("avc") || c.contains("h264") {
            " H.264"
        } else if c.contains("hev") || c.contains("hvc") || c.contains("hevc") || c.contains("h265") || c.contains("bytevc1") {
            " HEVC"
        } else {
            ""
        }
    };
    let kbps = if bitrate >= 1000 {
        format!(" · {} kbps", bitrate / 1000)
    } else {
        String::new()
    };
    let short_side = width.min(height);
    if short_side > 0 {
        format!("{short_side}p MP4{codec_tag}{kbps}{suffix}")
    } else if width > 0 && height > 0 {
        format!("{width}x{height} MP4{codec_tag}{kbps}{suffix}")
    } else {
        format!("MP4{codec_tag}{kbps}{suffix}")
    }
}

fn push_unique_format(list: &mut Vec<MediaFormat>, candidate: MediaFormat) {
    if let Some(existing) = list
        .iter_mut()
        .find(|f| f.video_url == candidate.video_url && f.ext == candidate.ext)
    {
        for fb in candidate.fallback_urls {
            if !existing.fallback_urls.contains(&fb) && existing.video_url != fb {
                existing.fallback_urls.push(fb);
            }
        }
        return;
    }
    list.push(candidate);
}

fn url_list_from_addr(val: Option<&Value>) -> (Vec<String>, u32, u32) {
    let Some(v) = val else {
        return (Vec::new(), 0, 0);
    };
    if let Some(s) = v.as_str() {
        return (
            sanitize_media_url(s).into_iter().collect(),
            0,
            0,
        );
    }
    let width = v
        .get("Width")
        .or_else(|| v.get("width"))
        .and_then(|n| n.as_u64())
        .unwrap_or(0) as u32;
    let height = v
        .get("Height")
        .or_else(|| v.get("height"))
        .and_then(|n| n.as_u64())
        .unwrap_or(0) as u32;
    let mut urls = Vec::new();
    if let Some(arr) = v
        .get("UrlList")
        .or_else(|| v.get("url_list"))
        .or_else(|| v.get("urlList"))
        .and_then(|u| u.as_array())
    {
        for u in arr {
            if let Some(s) = u.as_str().and_then(sanitize_media_url) {
                if !urls.contains(&s) {
                    urls.push(s);
                }
            }
        }
    }
    (urls, width, height)
}

fn json_u64(v: &Value, keys: &[&str]) -> u64 {
    for k in keys {
        if let Some(val) = v.get(*k) {
            if let Some(n) = val.as_u64() {
                return n;
            }
            if let Some(s) = val.as_str() {
                if let Ok(n) = s.trim().parse::<u64>() {
                    return n;
                }
            }
        }
    }
    0
}

fn json_str<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for k in keys {
        if let Some(s) = v.get(*k).and_then(|x| x.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn normalize_tiktok_codec(raw: &str, is_bytevc1: bool) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    if is_bytevc1 || lower.contains("h265") || lower.contains("hevc") || lower.contains("hvc1") || lower.contains("bytevc1") {
        "hvc1".to_string()
    } else if lower.contains("h264") || lower.contains("avc") {
        "avc1".to_string()
    } else {
        lower
    }
}

fn sort_and_annotate_video_formats(formats: &mut Vec<MediaFormat>, has_ffmpeg: bool) {
    formats.sort_by(|a, b| {
        if !has_ffmpeg {
            let prog_cmp = a.requires_mux.cmp(&b.requires_mux);
            if prog_cmp != std::cmp::Ordering::Equal {
                return prog_cmp;
            }
        }
        let area_a = (a.width as u64) * (a.height as u64);
        let area_b = (b.width as u64) * (b.height as u64);
        area_b
            .cmp(&area_a)
            .then_with(|| video_codec_rank(&b.codecs).cmp(&video_codec_rank(&a.codecs)))
            .then_with(|| b.bandwidth.cmp(&a.bandwidth))
    });
    if let Some(top) = formats.first_mut() {
        if !top.label.contains("Original") {
            top.label.push_str(" (Original)");
        }
    }
    if has_ffmpeg {
        if let Some(best_mp4) = formats.first().cloned() {
            push_unique_format(
                formats,
                MediaFormat {
                    id: "gif-export".to_string(),
                    label: "Animated GIF (.gif, 256-color Palette)".to_string(),
                    width: best_mp4.width,
                    height: best_mp4.height,
                    bandwidth: best_mp4.bandwidth,
                    codecs: "gif".to_string(),
                    ext: "gif".to_string(),
                    requires_mux: true,
                    video_url: best_mp4.video_url,
                    audio_url: None,
                    fallback_urls: best_mp4.fallback_urls,
                },
            );
        }
    }
}

fn extract_tiktok_video_item(node: &Value, has_ffmpeg: bool) -> Option<MediaItem> {
    let vid = node.get("video")?;
    let base_w = json_u64(vid, &["width", "Width"]) as u32;
    let base_h = json_u64(vid, &["height", "Height"]) as u32;
    let thumb = json_str(vid, &["originCover", "cover", "dynamicCover"])
        .and_then(sanitize_media_url)
        .or_else(|| {
            url_list_from_addr(vid.get("origin_cover").or_else(|| vid.get("cover")))
                .0
                .into_iter()
                .next()
        });

    let mut formats = Vec::new();
    let bitrate_arr = vid
        .get("bitrateInfo")
        .or_else(|| vid.get("bit_rate"))
        .and_then(|v| v.as_array());
    if let Some(arr) = bitrate_arr {
        for (idx, entry) in arr.iter().enumerate() {
            let (mut urls, w_addr, h_addr) =
                url_list_from_addr(entry.get("PlayAddr").or_else(|| entry.get("play_addr")));
            if urls.is_empty() {
                continue;
            }
            let primary = urls.remove(0);
            let w = if w_addr > 0 { w_addr } else { base_w };
            let h = if h_addr > 0 { h_addr } else { base_h };
            let bitrate = json_u64(entry, &["Bitrate", "bit_rate"]);
            let is_bytevc1 = json_u64(entry, &["is_bytevc1", "is_h265"]) == 1;
            let raw_codec = json_str(entry, &["CodecType", "codec_type"]).unwrap_or("");
            let codecs = normalize_tiktok_codec(raw_codec, is_bytevc1);
            push_unique_format(
                &mut formats,
                MediaFormat {
                    id: format!("tt-br-{idx}"),
                    label: format_resolution_label(w, h, bitrate, &codecs, ""),
                    width: w,
                    height: h,
                    bandwidth: if bitrate > 0 {
                        bitrate
                    } else {
                        (w as u64) * (h as u64)
                    },
                    codecs,
                    ext: "mp4".to_string(),
                    requires_mux: false,
                    video_url: primary,
                    audio_url: None,
                    fallback_urls: urls,
                },
            );
        }
    }

    for (tag, key) in [
        ("download", "downloadAddr"),
        ("download-snake", "download_addr"),
        ("play", "playAddr"),
        ("play-snake", "play_addr"),
    ] {
        let (mut urls, w_addr, h_addr) = url_list_from_addr(vid.get(key));
        if !urls.is_empty() {
            let primary = urls.remove(0);
            let w = if w_addr > 0 { w_addr } else { base_w };
            let h = if h_addr > 0 { h_addr } else { base_h };
            let bitrate = json_u64(vid, &["bitrate"]);
            push_unique_format(
                &mut formats,
                MediaFormat {
                    id: format!("tt-{tag}"),
                    label: format_resolution_label(w, h, bitrate, "", ""),
                    width: w,
                    height: h,
                    bandwidth: if bitrate > 0 {
                        bitrate
                    } else {
                        (w as u64) * (h as u64)
                    },
                    codecs: String::new(),
                    ext: "mp4".to_string(),
                    requires_mux: false,
                    video_url: primary,
                    audio_url: None,
                    fallback_urls: urls,
                },
            );
        }
    }

    if let Some(manifest) = json_str(vid, &["video_dash_manifest", "dashManifest"]) {
        let (dash_videos, dash_audios) = parse_dash_manifest(manifest);
        let best_audio = dash_audios.first().map(|a| a.url.clone());
        for (idx, track) in dash_videos.into_iter().enumerate() {
            let suffix = if best_audio.is_some() {
                if has_ffmpeg {
                    " (AAC Muxed)"
                } else {
                    " (DASH, needs FFmpeg for audio)"
                }
            } else {
                " (DASH)"
            };
            push_unique_format(
                &mut formats,
                MediaFormat {
                    id: format!("tt-dash-{idx}"),
                    label: format_resolution_label(
                        track.width,
                        track.height,
                        track.bandwidth,
                        &track.codecs,
                        suffix,
                    ),
                    width: track.width,
                    height: track.height,
                    bandwidth: track.bandwidth,
                    codecs: track.codecs,
                    ext: "mp4".to_string(),
                    requires_mux: best_audio.is_some(),
                    video_url: track.url,
                    audio_url: best_audio.clone(),
                    fallback_urls: Vec::new(),
                },
            );
        }
    }

    if formats.is_empty() {
        return None;
    }
    sort_and_annotate_video_formats(&mut formats, has_ffmpeg);
    Some(MediaItem {
        index: 0,
        kind: "video".to_string(),
        thumbnail_url: thumb,
        formats,
    })
}

fn infer_image_ext_from_url(url: &str) -> &'static str {
    // Inspect the URL path only — query strings can contain ".png"/".webp"
    // as unrelated parameters and would corrupt the extension guess.
    let path = Url::parse(url.trim())
        .ok()
        .map(|u| u.path().to_ascii_lowercase())
        .unwrap_or_else(|| {
            url.split(['?', '#'])
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        });
    if path.contains(".png") {
        "png"
    } else if path.contains(".webp") {
        "webp"
    } else if path.contains(".avif") {
        "avif"
    } else if path.contains(".heic") {
        "heic"
    } else {
        "jpg"
    }
}

fn extract_tiktok_image_items(node: &Value) -> Vec<MediaItem> {
    let Some(images) = node
        .get("imagePost")
        .or_else(|| node.get("image_post_info"))
        .and_then(|ip| ip.get("images"))
        .and_then(|v| v.as_array())
    else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in images {
        let url_obj = entry
            .get("imageURL")
            .or_else(|| entry.get("display_image"))
            .or_else(|| entry.get("imageUrl"))
            .or_else(|| entry.get("thumbnail"));
        let (mut urls, w_addr, h_addr) = url_list_from_addr(url_obj);
        if urls.is_empty() {
            continue;
        }
        let primary = urls.remove(0);
        let w = json_u64(entry, &["imageWidth", "width"]) as u32;
        let h = json_u64(entry, &["imageHeight", "height"]) as u32;
        let width = if w > 0 { w } else { w_addr };
        let height = if h > 0 { h } else { h_addr };
        let ext = infer_image_ext_from_url(&primary);
        let label = if width > 0 && height > 0 {
            format!("{width}x{height} Original Image")
        } else {
            "Original Image".to_string()
        };
        let fmt = MediaFormat {
            id: format!("img-{}", items.len()),
            label,
            width,
            height,
            bandwidth: (width as u64) * (height as u64),
            codecs: String::new(),
            ext: ext.to_string(),
            requires_mux: false,
            video_url: primary.clone(),
            audio_url: None,
            fallback_urls: urls,
        };
        items.push(MediaItem {
            index: items.len(),
            kind: "image".to_string(),
            thumbnail_url: Some(primary),
            formats: vec![fmt],
        });
    }
    items
}

fn parse_ttnow_seed(
    root: &Value,
    video_hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    if !root
        .get("ttnowSeed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        return None;
    }
    let video_id = json_str(root, &["videoId", "id"])
        .map(str::to_string)
        .or_else(|| video_hint.map(str::to_string))
        .unwrap_or_default();
    let username = json_str(root, &["username", "uniqueId"])
        .unwrap_or("")
        .trim_start_matches('@')
        .to_string();
    let display_name = json_str(root, &["displayName", "nickname"])
        .unwrap_or("")
        .to_string();
    let caption = json_str(root, &["caption", "desc", "text"])
        .unwrap_or("")
        .to_string();
    let created_at = json_str(root, &["createdAt"]).unwrap_or("").to_string();
    let music_title = json_str(root, &["musicTitle"]).map(str::to_string);
    let music_author = json_str(root, &["musicAuthor"]).map(str::to_string);
    let music_url = json_str(root, &["musicUrl"]).and_then(sanitize_media_url);

    let mut items = Vec::new();
    if let Some(arr) = root.get("items").and_then(|v| v.as_array()) {
        for item in arr {
            let kind = json_str(item, &["kind"]).unwrap_or("image");
            let thumb = json_str(item, &["thumbnailUrl"]).and_then(sanitize_media_url);
            let mut urls: Vec<String> = item
                .get("urls")
                .and_then(|v| v.as_array())
                .map(|list| {
                    list.iter()
                        .filter_map(|u| u.as_str())
                        .filter_map(sanitize_media_url)
                        .collect()
                })
                .unwrap_or_default();
            if urls.is_empty() {
                if let Some(u) = json_str(item, &["url", "videoUrl"]).and_then(sanitize_media_url)
                {
                    urls.push(u);
                }
            }
            if urls.is_empty() {
                continue;
            }
            let width = json_u64(item, &["width"]) as u32;
            let height = json_u64(item, &["height"]) as u32;
            let mut formats = Vec::new();
            if kind == "video" {
                for (f_idx, u) in urls.into_iter().enumerate() {
                    push_unique_format(
                        &mut formats,
                        MediaFormat {
                            id: format!("seed-vid-{f_idx}"),
                            label: format_resolution_label(width, height, 0, "", ""),
                            width,
                            height,
                            bandwidth: (width as u64) * (height as u64),
                            codecs: String::new(),
                            ext: "mp4".to_string(),
                            requires_mux: false,
                            video_url: u,
                            audio_url: None,
                            fallback_urls: Vec::new(),
                        },
                    );
                }
                sort_and_annotate_video_formats(&mut formats, has_ffmpeg);
            } else {
                let primary = urls.remove(0);
                let ext = infer_image_ext_from_url(&primary);
                formats.push(MediaFormat {
                    id: format!("seed-img-{}", items.len()),
                    label: if width > 0 && height > 0 {
                        format!("{width}x{height} Original Image")
                    } else {
                        "Original Image".to_string()
                    },
                    width,
                    height,
                    bandwidth: (width as u64) * (height as u64),
                    codecs: String::new(),
                    ext: ext.to_string(),
                    requires_mux: false,
                    video_url: primary.clone(),
                    audio_url: None,
                    fallback_urls: urls,
                });
            }
            if !formats.is_empty() {
                let idx = items.len();
                items.push(MediaItem {
                    index: idx,
                    kind: if kind == "video" {
                        "video".to_string()
                    } else {
                        "image".to_string()
                    },
                    thumbnail_url: thumb.or_else(|| Some(formats[0].video_url.clone())),
                    formats,
                });
            }
        }
    }

    if items.is_empty() {
        return None;
    }
    let is_photo = items.iter().all(|i| i.kind == "image");
    let post_url = json_str(root, &["postUrl"])
        .filter(|s| is_safe_http_url(s) && is_tiktok_share_url(s))
        .map(str::to_string)
        .unwrap_or_else(|| canonical_post_url(&username, &video_id, is_photo));

    Some(InspectedPost {
        video_id,
        username,
        display_name,
        post_url,
        created_at,
        caption,
        music_title,
        music_author,
        music_url,
        ffmpeg_available: has_ffmpeg,
        items,
    })
}

fn node_is_tiktok_item(val: &Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    let has_id = obj.get("id").and_then(|v| v.as_str()).is_some()
        || obj.get("aweme_id").and_then(|v| v.as_str()).is_some();
    if !has_id {
        return false;
    }
    obj.get("video").and_then(|v| v.as_object()).is_some()
        || obj.get("imagePost").and_then(|v| v.as_object()).is_some()
        || obj
            .get("image_post_info")
            .and_then(|v| v.as_object())
            .is_some()
}

fn build_post_from_node(
    node: &Value,
    video_hint: Option<&str>,
    username_hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    let image_items = extract_tiktok_image_items(node);
    let items = if !image_items.is_empty() {
        image_items
    } else {
        vec![extract_tiktok_video_item(node, has_ffmpeg)?]
    };

    let video_id = json_str(node, &["id", "aweme_id"])
        .map(str::to_string)
        .or_else(|| video_hint.map(str::to_string))
        .unwrap_or_default();

    let author_obj = node.get("author").filter(|v| v.is_object());
    let username = author_obj
        .and_then(|a| json_str(a, &["uniqueId", "unique_id", "shortId"]))
        .or_else(|| json_str(node, &["author", "authorName"]))
        .or(username_hint)
        .unwrap_or("")
        .trim_start_matches('@')
        .to_string();
    let display_name = author_obj
        .and_then(|a| json_str(a, &["nickname", "name"]))
        .or_else(|| json_str(node, &["nickname"]))
        .unwrap_or("")
        .to_string();

    let caption = json_str(node, &["desc", "caption", "title"])
        .unwrap_or("")
        .to_string();

    let create_epoch = json_u64(node, &["createTime", "create_time"]);
    let created_at = if create_epoch > 0 {
        format_unix_iso_utc(create_epoch)
    } else {
        String::new()
    };

    let music_obj = node.get("music").filter(|v| v.is_object());
    let music_title = music_obj
        .and_then(|m| json_str(m, &["title"]))
        .map(str::to_string);
    let music_author = music_obj
        .and_then(|m| json_str(m, &["authorName", "author"]))
        .map(str::to_string);
    let music_url = music_obj
        .and_then(|m| {
            json_str(m, &["playUrl"])
                .and_then(sanitize_media_url)
                .or_else(|| {
                    url_list_from_addr(m.get("play_url"))
                        .0
                        .into_iter()
                        .next()
                })
        });

    let is_photo = items.iter().all(|i| i.kind == "image");
    let post_url = canonical_post_url(&username, &video_id, is_photo);

    Some(InspectedPost {
        video_id,
        username,
        display_name,
        post_url,
        created_at,
        caption,
        music_title,
        music_author,
        music_url,
        ffmpeg_available: has_ffmpeg,
        items,
    })
}

fn scan_value_for_post(
    root: &Value,
    video_hint: Option<&str>,
    username_hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    if let Some(seed) = parse_ttnow_seed(root, video_hint, has_ffmpeg) {
        return Some(seed);
    }
    let mut stack = vec![(root, 0usize)];
    let mut visited = 0usize;
    let mut fallback: Option<InspectedPost> = None;

    while let Some((val, depth)) = stack.pop() {
        if visited >= 24_000 || depth > 28 {
            continue;
        }
        visited += 1;
        if node_is_tiktok_item(val) {
            if let Some(post) = build_post_from_node(val, video_hint, username_hint, has_ffmpeg) {
                if video_hint
                    .map(|hint| !hint.is_empty() && post.video_id == hint)
                    .unwrap_or(false)
                {
                    return Some(post);
                }
                if fallback.is_none() {
                    fallback = Some(post);
                }
            }
        }
        match val {
            Value::Array(arr) => {
                for item in arr.iter().rev() {
                    if item.is_object() || item.is_array() {
                        stack.push((item, depth + 1));
                    }
                }
            }
            Value::Object(map) => {
                for child in map.values() {
                    if child.is_object() || child.is_array() {
                        stack.push((child, depth + 1));
                    }
                }
            }
            _ => {}
        }
    }
    fallback
}

pub fn extract_post_from_json_text_with_user(
    raw: &str,
    video_hint: Option<&str>,
    username_hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    let cleaned = raw.trim();
    if cleaned.is_empty() || cleaned.len() > 12 * 1024 * 1024 {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(cleaned) {
        if let Some(post) = scan_value_for_post(&parsed, video_hint, username_hint, has_ffmpeg) {
            return Some(post);
        }
    }
    None
}

#[allow(dead_code)]
pub fn extract_post_from_json_text(
    raw: &str,
    video_hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    extract_post_from_json_text_with_user(raw, video_hint, None, has_ffmpeg)
}

fn find_meta_content(html: &str, attr_name: &str, attr_value: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let target = attr_value.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(idx) = lower[pos..].find("<meta") {
        let abs = pos + idx;
        let Some(gt_rel) = lower[abs..].find('>') else {
            break;
        };
        let tag = &html[abs..abs + gt_rel + 1];
        pos = abs + gt_rel + 1;
        let matches = read_xml_attr(tag, attr_name)
            .map(|v| v.eq_ignore_ascii_case(&target))
            .unwrap_or(false);
        if matches {
            if let Some(content) = read_xml_attr(tag, "content") {
                return Some(unescape_url(&content));
            }
        }
    }
    None
}

fn find_script_inner_by_id<'a>(html: &'a str, id_name: &str) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("id=\"{}\"", id_name.to_ascii_lowercase());
    let needle_sq = format!("id='{}'", id_name.to_ascii_lowercase());
    let idx = lower.find(&needle).or_else(|| lower.find(&needle_sq))?;
    let gt = lower[idx..].find('>')? + idx + 1;
    let end = lower[gt..].find("</script>")? + gt;
    Some(html[gt..end].trim())
}

pub fn extract_post_from_html_with_user(
    html: &str,
    video_hint: Option<&str>,
    username_hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    for script_id in ["__UNIVERSAL_DATA_FOR_REHYDRATION__", "SIGI_STATE"] {
        if let Some(inner) = find_script_inner_by_id(html, script_id) {
            if let Some(post) = extract_post_from_json_text_with_user(
                inner,
                video_hint,
                username_hint,
                has_ffmpeg,
            ) {
                return Some(post);
            }
        }
    }

    for block in tag_blocks(html, "script") {
        let Some(body_start) = block.find('>') else {
            continue;
        };
        let inner = block[body_start + 1..]
            .rsplit_once("</")
            .map(|(head, _)| head)
            .unwrap_or("")
            .trim();
        if inner.contains("itemStruct")
            || inner.contains("ItemModule")
            || inner.contains("playAddr")
            || inner.contains("bitrateInfo")
            || inner.contains("imagePost")
            || inner.contains("aweme_detail")
        {
            if let Some(post) = extract_post_from_json_text_with_user(
                inner,
                video_hint,
                username_hint,
                has_ffmpeg,
            ) {
                return Some(post);
            }
        }
    }

    let video_url = find_meta_content(html, "property", "og:video:secure_url")
        .or_else(|| find_meta_content(html, "property", "og:video:url"))
        .or_else(|| find_meta_content(html, "property", "og:video"))
        .and_then(|u| sanitize_media_url(&u));
    let image_url = find_meta_content(html, "property", "og:image")
        .or_else(|| find_meta_content(html, "name", "twitter:image"))
        .and_then(|u| sanitize_media_url(&u));
    let caption = find_meta_content(html, "property", "og:description")
        .or_else(|| find_meta_content(html, "name", "description"))
        .unwrap_or_default()
        .trim()
        .to_string();

    let mut items = Vec::new();
    if let Some(url) = video_url {
        items.push(MediaItem {
            index: 0,
            kind: "video".to_string(),
            thumbnail_url: image_url,
            formats: vec![MediaFormat {
                id: "og-video".to_string(),
                label: "MP4 Video".to_string(),
                width: 0,
                height: 0,
                bandwidth: 0,
                codecs: String::new(),
                ext: "mp4".to_string(),
                requires_mux: false,
                video_url: url,
                audio_url: None,
                fallback_urls: Vec::new(),
            }],
        });
    } else if let Some(url) = image_url {
        let ext = infer_image_ext_from_url(&url);
        items.push(MediaItem {
            index: 0,
            kind: "image".to_string(),
            thumbnail_url: Some(url.clone()),
            formats: vec![MediaFormat {
                id: "og-image".to_string(),
                label: "Original Image".to_string(),
                width: 0,
                height: 0,
                bandwidth: 0,
                codecs: String::new(),
                ext: ext.to_string(),
                requires_mux: false,
                video_url: url,
                audio_url: None,
                fallback_urls: Vec::new(),
            }],
        });
    }

    if items.is_empty() {
        return None;
    }

    let video_id = video_hint.unwrap_or("").to_string();
    let username = username_hint
        .unwrap_or("")
        .trim_start_matches('@')
        .to_string();
    let is_photo = items.iter().all(|i| i.kind == "image");
    let post_url = canonical_post_url(&username, &video_id, is_photo);

    Some(InspectedPost {
        video_id,
        username,
        display_name: String::new(),
        post_url,
        created_at: String::new(),
        caption,
        music_title: None,
        music_author: None,
        music_url: None,
        ffmpeg_available: has_ffmpeg,
        items,
    })
}

#[allow(dead_code)]
pub fn extract_post_from_html(
    html: &str,
    video_hint: Option<&str>,
    has_ffmpeg: bool,
) -> Option<InspectedPost> {
    extract_post_from_html_with_user(html, video_hint, None, has_ffmpeg)
}

pub fn extract_oembed_metadata(raw: &str, video_hint: Option<&str>) -> Option<InspectedPost> {
    let val: Value = serde_json::from_str(raw.trim()).ok()?;
    let caption = json_str(&val, &["title"]).unwrap_or("").to_string();
    let display_name = json_str(&val, &["author_name"]).unwrap_or("").to_string();
    let username = json_str(&val, &["author_unique_id"])
        .or_else(|| {
            json_str(&val, &["author_url"])
                .and_then(|u| u.rsplit('/').find(|s| !s.is_empty()))
                .map(|s| s.trim_start_matches('@'))
        })
        .unwrap_or("")
        .trim_start_matches('@')
        .to_string();
    let video_id = json_str(&val, &["embed_product_id"])
        .map(str::to_string)
        .or_else(|| video_hint.map(str::to_string))
        .unwrap_or_default();
    if username.is_empty() && caption.is_empty() && display_name.is_empty() {
        return None;
    }
    let post_url = canonical_post_url(&username, &video_id, false);
    Some(InspectedPost {
        video_id,
        username,
        display_name,
        post_url,
        created_at: String::new(),
        caption,
        music_title: None,
        music_author: None,
        music_url: None,
        ffmpeg_available: find_ffmpeg_binary().is_some(),
        items: Vec::new(),
    })
}

fn post_richness_score(post: &InspectedPost) -> (usize, usize, u64, usize) {
    let item_count = post.items.len();
    let fmt_count: usize = post.items.iter().map(|i| i.formats.len()).sum();
    let max_area: u64 = post
        .items
        .iter()
        .flat_map(|i| i.formats.iter())
        .map(|f| (f.width as u64) * (f.height as u64))
        .max()
        .unwrap_or(0);
    let meta_score = usize::from(!post.username.trim().is_empty())
        + usize::from(!post.display_name.trim().is_empty())
        + usize::from(!post.caption.trim().is_empty())
        + usize::from(!post.created_at.trim().is_empty())
        + usize::from(post.music_url.is_some());
    (item_count, fmt_count, max_area, meta_score)
}

/// Merge two inspected post representations, keeping the richest media items and filling any empty metadata.
pub fn merge_inspected_post(primary: InspectedPost, secondary: InspectedPost) -> InspectedPost {
    let (mut rich, other) = if post_richness_score(&secondary) > post_richness_score(&primary) {
        (secondary, primary)
    } else {
        (primary, secondary)
    };
    if rich.video_id.is_empty() {
        rich.video_id = other.video_id;
    }
    if rich.username.is_empty() {
        rich.username = other.username;
    }
    if rich.display_name.is_empty() {
        rich.display_name = other.display_name;
    }
    if rich.created_at.is_empty() {
        rich.created_at = other.created_at;
    }
    if rich.caption.is_empty() {
        rich.caption = other.caption;
    }
    if rich.music_title.is_none() {
        rich.music_title = other.music_title;
    }
    if rich.music_author.is_none() {
        rich.music_author = other.music_author;
    }
    if rich.music_url.is_none() {
        rich.music_url = other.music_url;
    }
    if rich.post_url.is_empty() || rich.post_url == "https://www.tiktok.com/" {
        if !other.post_url.is_empty() {
            rich.post_url = other.post_url;
        } else if !rich.video_id.is_empty() {
            let is_photo = !rich.items.is_empty() && rich.items.iter().all(|i| i.kind == "image");
            rich.post_url = canonical_post_url(&rich.username, &rich.video_id, is_photo);
        }
    }
    rich.ffmpeg_available = rich.ffmpeg_available || other.ffmpeg_available;
    rich
}

/// Choose the richer post between HTTP inspection and a page-side JS seed, merging metadata when IDs match.
pub fn pick_richer_inspected_post(
    http_post: InspectedPost,
    seed_post: InspectedPost,
) -> InspectedPost {
    let same_id = http_post.video_id.is_empty()
        || seed_post.video_id.is_empty()
        || http_post.video_id == seed_post.video_id;
    let seed_has_formats = seed_post.items.iter().any(|item| !item.formats.is_empty());
    if !same_id || !seed_has_formats {
        return http_post;
    }
    merge_inspected_post(http_post, seed_post)
}

pub fn is_complete_inspected_post(
    post: &InspectedPost,
    requested_video_id: Option<&str>,
) -> bool {
    if post.username.trim().is_empty() || post.video_id.trim().is_empty() || post.items.is_empty() {
        return false;
    }
    if let Some(vid) = requested_video_id.map(str::trim).filter(|s| !s.is_empty()) {
        if post.video_id != vid {
            return false;
        }
    }
    post.items.iter().all(|item| {
        !item.formats.is_empty()
            && item
                .formats
                .iter()
                .all(|fmt| !fmt.video_url.trim().is_empty())
    })
}
