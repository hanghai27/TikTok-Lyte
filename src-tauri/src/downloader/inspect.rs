use super::*;

/// Normalize TikTok usernames consistently across page, seed, and oEmbed data.
fn normalize_tiktok_username(value: &str) -> String {
    value.trim_start_matches('@').to_string()
}

fn find_ascii_ignore_case(haystack: &str, needle: &str) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    if !needle.is_ascii() || haystack.len() < needle.len() {
        return None;
    }
    let n = needle.as_bytes();
    haystack
        .as_bytes()
        .windows(n.len())
        .enumerate()
        .find_map(|(idx, window)| {
            (window.eq_ignore_ascii_case(n) && haystack.is_char_boundary(idx)).then_some(idx)
        })
}

fn read_xml_attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=");
    let mut offset = 0;
    while let Some(pos) = find_ascii_ignore_case(&tag[offset..], &needle) {
        let abs = offset + pos;
        let prev_ok = abs == 0
            || tag.as_bytes()[abs - 1].is_ascii_whitespace()
            || tag.as_bytes()[abs - 1] == b'<';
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
/// ignoring `>` inside single/double quoted attribute values.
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

fn extract_tag_inner(source: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = find_ascii_ignore_case(source, &open)?;
    let (open_end, self_closing) = xml_tag_end(source, start)?;
    if self_closing {
        return None;
    }
    let close = format!("</{tag}>");
    let end = find_ascii_ignore_case(&source[open_end..], &close)? + open_end;
    Some(unescape_url(source[open_end..end].trim()))
}

fn tag_blocks<'a>(source: &'a str, tag: &str) -> Vec<&'a str> {
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let mut blocks = Vec::new();
    let mut pos = 0;
    while let Some(start) = find_ascii_ignore_case(&source[pos..], &open_prefix) {
        let abs_start = pos + start;
        let next_char = source
            .as_bytes()
            .get(abs_start + open_prefix.len())
            .copied();
        if !matches!(next_char, Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')) {
            pos = abs_start + open_prefix.len();
            continue;
        }
        let Some((open_end, self_closing)) = xml_tag_end(source, abs_start) else {
            break;
        };
        if self_closing {
            pos = open_end;
            continue;
        }
        if let Some(end_rel) = find_ascii_ignore_case(&source[open_end..], &close_tag) {
            let abs_end = open_end + end_rel + close_tag.len();
            blocks.push(&source[abs_start..abs_end]);
            pos = abs_end;
        } else {
            break;
        }
    }
    blocks
}

fn audio_codec_rank(codecs: &str) -> u8 {
    let c = codecs.trim().to_ascii_lowercase();
    if c.contains("mp4a") || c.contains("aac") {
        3
    } else if c.contains("opus") {
        0
    } else {
        1
    }
}

fn matches_codec_token(lower: &str, token: &str) -> bool {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

fn is_avc_codec(codecs: &str) -> bool {
    let c = codecs.trim().to_ascii_lowercase();
    c.contains("avc1")
        || c.contains("avc3")
        || c.contains("h264")
        || c.contains("h.264")
        || matches_codec_token(&c, "avc")
}

fn is_hevc_codec(codecs: &str) -> bool {
    let c = codecs.trim().to_ascii_lowercase();
    c.contains("h265")
        || c.contains("h.265")
        || c.contains("hevc")
        || c.contains("hvc1")
        || c.contains("hev1")
        || c.contains("bytevc")
}

fn is_av1_codec(codecs: &str) -> bool {
    let c = codecs.trim().to_ascii_lowercase();
    c.contains("av01") || matches_codec_token(&c, "av1")
}

fn is_vp9_codec(codecs: &str) -> bool {
    let c = codecs.trim().to_ascii_lowercase();
    c.contains("vp09") || matches_codec_token(&c, "vp9")
}

fn is_vp8_codec(codecs: &str) -> bool {
    let c = codecs.trim().to_ascii_lowercase();
    c.contains("vp08") || matches_codec_token(&c, "vp8")
}

fn is_non_avc_video_codec(codecs: &str) -> bool {
    is_hevc_codec(codecs) || is_av1_codec(codecs) || is_vp9_codec(codecs) || is_vp8_codec(codecs)
}

fn parse_avc_profile_and_level(codecs: &str) -> Option<(u8, u8)> {
    let lower = codecs.trim().to_ascii_lowercase();
    for token in lower.split([',', ';', ' ']) {
        let token = token.trim();
        let Some(params) = token
            .strip_prefix("avc1.")
            .or_else(|| token.strip_prefix("avc3."))
        else {
            continue;
        };
        if params.len() >= 6 && params.as_bytes()[..6].iter().all(u8::is_ascii_hexdigit) {
            if let (Ok(profile_idc), Ok(level_idc)) = (
                u8::from_str_radix(&params[..2], 16),
                u8::from_str_radix(&params[4..6], 16),
            ) {
                return Some((profile_idc, level_idc));
            }
        }
    }
    None
}

fn parse_dash_representation(rep: &str, set_head: &str, set_mime: &str) -> Option<DashTrack> {
    let rep_head = rep.split('>').next().unwrap_or("");
    let mime = read_xml_attr(rep_head, "mimeType")
        .unwrap_or_else(|| set_mime.to_string())
        .to_ascii_lowercase();
    let codecs = read_xml_attr(rep_head, "codecs").unwrap_or_default();
    let width = read_xml_attr(rep_head, "width")
        .or_else(|| read_xml_attr(set_head, "width"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let height = read_xml_attr(rep_head, "height")
        .or_else(|| read_xml_attr(set_head, "height"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let bandwidth = read_xml_attr(rep_head, "bandwidth")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let raw_url = extract_tag_inner(rep, "BaseURL")?;
    let url = sanitize_media_url(&raw_url)?;
    let lower_codec = codecs.to_ascii_lowercase();
    let is_audio = mime.contains("audio")
        || lower_codec.starts_with("mp4a")
        || lower_codec.contains("opus")
        || (width == 0 && height == 0 && set_mime.contains("audio"));

    if !is_audio && width == 0 && height == 0 && !mime.contains("video") {
        return None;
    }

    Some(DashTrack {
        url,
        width,
        height,
        bandwidth,
        codecs,
        is_audio,
    })
}

pub fn parse_dash_manifest(xml: &str) -> (Vec<DashTrack>, Vec<DashTrack>) {
    if xml.trim().is_empty() || find_ascii_ignore_case(xml, "<baseurl").is_none() {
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
            let Some(track) = parse_dash_representation(rep, set_head, &set_mime) else {
                continue;
            };
            if track.is_audio {
                audios.push(track);
            } else {
                videos.push(track);
            }
        }
    }
    videos.sort_by(|a, b| {
        (b.width as u64 * b.height as u64)
            .cmp(&(a.width as u64 * a.height as u64))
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

pub fn video_codec_rank(codecs: &str) -> u32 {
    let c = codecs.trim().to_ascii_lowercase();
    if c.is_empty() {
        return 100;
    }
    if let Some((profile_idc, level_idc)) = parse_avc_profile_and_level(&c) {
        let profile_tier = match profile_idc {
            p if p >= 0x64 => 5, // High / High 10 / High 4:2:2 / High 4:4:4
            0x4d => 4,           // Main
            0x42 => 2,           // Baseline / Constrained Baseline
            _ => 3,              // Extended & other AVC profiles
        };
        return 1_000 + profile_tier * 300 + u32::from(level_idc);
    }
    if is_avc_codec(&c) {
        1_500
    } else if is_hevc_codec(&c) {
        400
    } else if is_av1_codec(&c) {
        300
    } else if is_vp9_codec(&c) || is_vp8_codec(&c) {
        200
    } else {
        50
    }
}

fn format_resolution_label(
    width: u32,
    height: u32,
    bitrate: u64,
    codecs: &str,
    suffix: &str,
) -> String {
    let codec_tag = if is_avc_codec(codecs) {
        " H.264 (AVC)"
    } else if is_hevc_codec(codecs) {
        " HEVC"
    } else if is_av1_codec(codecs) {
        " AV1"
    } else if is_vp9_codec(codecs) {
        " VP9"
    } else if is_vp8_codec(codecs) {
        " VP8"
    } else {
        ""
    };
    let kbps = if bitrate >= 1000 {
        format!(" · {} kbps", bitrate / 1000)
    } else {
        String::new()
    };
    let short_side = width.min(height);
    if short_side >= 2160 {
        format!("{short_side}p (4K) MP4{codec_tag}{kbps}{suffix}")
    } else if short_side >= 1440 {
        format!("{short_side}p (2K) MP4{codec_tag}{kbps}{suffix}")
    } else if short_side > 0 {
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
        if existing.audio_url.is_none() {
            existing.audio_url = candidate.audio_url;
        }
        existing.requires_mux |= candidate.requires_mux;
        return;
    }
    list.push(candidate);
}

fn url_list_from_addr(val: Option<&Value>) -> (Vec<String>, u32, u32) {
    let Some(v) = val else {
        return (Vec::new(), 0, 0);
    };
    if let Some(s) = v.as_str() {
        return (sanitize_media_url(s).into_iter().collect(), 0, 0);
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

fn normalize_video_codec(raw: &str, is_bytevc1: bool) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    for token in lower.split([',', ';', ' ']) {
        let token = token.trim();
        if token.starts_with("avc1.")
            || token.starts_with("avc3.")
            || token.starts_with("hvc1.")
            || token.starts_with("hev1.")
            || token.starts_with("av01.")
            || token.starts_with("vp09.")
            || token.starts_with("vp08.")
        {
            return token.to_string();
        }
    }
    if is_avc_codec(&lower) {
        if lower.contains("avc3") {
            "avc3".to_string()
        } else {
            "avc1".to_string()
        }
    } else if is_hevc_codec(&lower) || is_bytevc1 {
        if lower.contains("hev1") {
            "hev1".to_string()
        } else {
            "hvc1".to_string()
        }
    } else if is_av1_codec(&lower) {
        "av01".to_string()
    } else if is_vp9_codec(&lower) {
        "vp09".to_string()
    } else if is_vp8_codec(&lower) {
        "vp8".to_string()
    } else {
        lower
    }
}

pub(super) fn sort_and_annotate_video_formats(formats: &mut Vec<MediaFormat>) {
    let ffmpeg_available = ffmpeg_available();
    let avc_tiers: HashSet<u32> = formats
        .iter()
        .filter(|f| is_avc_codec(&f.codecs) && (ffmpeg_available || !f.requires_mux))
        .filter_map(|f| {
            let short_side = f.width.min(f.height);
            (short_side > 0).then_some(short_side)
        })
        .collect();
    if !avc_tiers.is_empty() {
        formats.retain(|f| {
            let short_side = f.width.min(f.height);
            let drop_non_avc = short_side > 0
                && avc_tiers.contains(&short_side)
                && is_non_avc_video_codec(&f.codecs);
            !drop_non_avc
        });
    }

    formats.sort_by(|a, b| {
        let area_a = (a.width as u64) * (a.height as u64);
        let area_b = (b.width as u64) * (b.height as u64);
        // Without FFmpeg, progressive formats must outrank video-only DASH tracks.
        (!ffmpeg_available && a.requires_mux)
            .cmp(&(!ffmpeg_available && b.requires_mux))
            .then_with(|| area_b.cmp(&area_a))
            .then_with(|| video_codec_rank(&b.codecs).cmp(&video_codec_rank(&a.codecs)))
            .then_with(|| b.bandwidth.cmp(&a.bandwidth))
    });
    if let Some(top) = formats.first_mut() {
        if !top.label.contains("Original") && !top.label.contains("Ảnh gốc") {
            top.label.push_str(" (Original)");
        }
    }
}

fn collect_bitrate_formats(vid: &Value, base_w: u32, base_h: u32, formats: &mut Vec<MediaFormat>) {
    let Some(arr) = vid
        .get("bitrateInfo")
        .or_else(|| vid.get("bit_rate"))
        .and_then(|v| v.as_array())
    else {
        return;
    };
    for (idx, entry) in arr.iter().enumerate() {
        let is_bytevc1 = json_u64(entry, &["is_bytevc1", "is_h265"]) == 1;
        let raw_codec = json_str(entry, &["CodecType", "codec_type"]).unwrap_or("");
        let (mut urls, w_addr, h_addr) =
            url_list_from_addr(entry.get("PlayAddr").or_else(|| entry.get("play_addr")));
        if urls.is_empty() {
            continue;
        }
        let primary = urls.remove(0);
        let w = if w_addr > 0 { w_addr } else { base_w };
        let h = if h_addr > 0 { h_addr } else { base_h };
        let bitrate = json_u64(entry, &["Bitrate", "bit_rate"]);
        let codecs = normalize_video_codec(raw_codec, is_bytevc1);
        push_unique_format(
            formats,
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
                video_url: primary,
                requires_mux: false,
                audio_url: None,
                fallback_urls: urls,
            },
        );
    }
}

fn collect_dash_formats(vid: &Value, formats: &mut Vec<MediaFormat>) {
    let Some(manifest) = json_str(vid, &["video_dash_manifest", "dashManifest"]) else {
        return;
    };
    let (dash_videos, dash_audios) = parse_dash_manifest(manifest);
    let best_audio = dash_audios.first().map(|track| track.url.clone());
    for (idx, track) in dash_videos.into_iter().enumerate() {
        let suffix = if best_audio.is_some() {
            " (DASH · AAC mux)"
        } else {
            " (DASH)"
        };
        let codec = normalize_video_codec(&track.codecs, false);
        push_unique_format(
            formats,
            MediaFormat {
                id: format!("tt-dash-{idx}"),
                label: format_resolution_label(
                    track.width,
                    track.height,
                    track.bandwidth,
                    &codec,
                    suffix,
                ),
                width: track.width,
                height: track.height,
                bandwidth: track.bandwidth,
                codecs: codec,
                ext: "mp4".to_string(),
                requires_mux: true,
                video_url: track.url,
                audio_url: best_audio.clone(),
                fallback_urls: Vec::new(),
            },
        );
    }
}

fn collect_addr_formats(vid: &Value, base_w: u32, base_h: u32, formats: &mut Vec<MediaFormat>) {
    let bitrate = json_u64(vid, &["bitrate"]);
    for (tag, key) in [
        ("download", "downloadAddr"),
        ("download-snake", "download_addr"),
        ("play", "playAddr"),
        ("play-snake", "play_addr"),
    ] {
        let (mut urls, w_addr, h_addr) = url_list_from_addr(vid.get(key));
        if urls.is_empty() {
            continue;
        }
        let primary = urls.remove(0);
        let w = if w_addr > 0 { w_addr } else { base_w };
        let h = if h_addr > 0 { h_addr } else { base_h };
        push_unique_format(
            formats,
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
                video_url: primary,
                requires_mux: false,
                audio_url: None,
                fallback_urls: urls,
            },
        );
    }
}

pub fn extract_tiktok_video_item(node: &Value) -> Option<MediaItem> {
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
    collect_bitrate_formats(vid, base_w, base_h, &mut formats);
    collect_dash_formats(vid, &mut formats);
    collect_addr_formats(vid, base_w, base_h, &mut formats);

    if formats.is_empty() {
        return None;
    }
    sort_and_annotate_video_formats(&mut formats);
    Some(MediaItem {
        index: 0,
        kind: "video".to_string(),
        thumbnail_url: thumb,
        formats,
    })
}

fn infer_image_ext_from_url(url: &str) -> &'static str {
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
        let fmt = original_image_format(
            format!("img-{}", items.len()),
            width,
            height,
            &primary,
            urls,
        );
        items.push(MediaItem {
            index: items.len(),
            kind: "image".to_string(),
            thumbnail_url: Some(primary),
            formats: vec![fmt],
        });
    }
    items
}

fn parse_seed_item(item: &Value, item_idx: usize) -> Option<MediaItem> {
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
        if let Some(u) = json_str(item, &["url", "videoUrl"]).and_then(sanitize_media_url) {
            urls.push(u);
        }
    }
    if urls.is_empty() {
        return None;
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
                    video_url: u,
                    requires_mux: false,
                    audio_url: None,
                    fallback_urls: Vec::new(),
                },
            );
        }
        sort_and_annotate_video_formats(&mut formats);
    } else {
        let primary = urls.remove(0);
        formats.push(original_image_format(
            format!("seed-img-{item_idx}"),
            width,
            height,
            &primary,
            urls,
        ));
    }
    (!formats.is_empty()).then(|| MediaItem {
        index: item_idx,
        kind: if kind == "video" {
            "video".to_string()
        } else {
            "image".to_string()
        },
        thumbnail_url: thumb.or_else(|| Some(formats[0].video_url.clone())),
        formats,
    })
}

fn parse_ttnow_seed(root: &Value, video_hint: Option<&str>) -> Option<InspectedPost> {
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
        .map(normalize_tiktok_username)
        .unwrap_or_default();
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
        for raw_item in arr {
            if let Some(parsed) = parse_seed_item(raw_item, items.len()) {
                items.push(parsed);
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

    let mut post = InspectedPost::with_metadata(
        video_id,
        username,
        display_name,
        post_url,
        created_at,
        caption,
        music_title,
        music_author,
        music_url,
    );
    post.items = items;
    Some(post)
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
) -> Option<InspectedPost> {
    let image_items = extract_tiktok_image_items(node);
    let items = if !image_items.is_empty() {
        image_items
    } else {
        vec![extract_tiktok_video_item(node)?]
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
        .map(normalize_tiktok_username)
        .unwrap_or_default();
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
    let music_url = music_obj.and_then(|m| {
        json_str(m, &["playUrl"])
            .and_then(sanitize_media_url)
            .or_else(|| url_list_from_addr(m.get("play_url")).0.into_iter().next())
    });

    let is_photo = items.iter().all(|i| i.kind == "image");
    let post_url = canonical_post_url(&username, &video_id, is_photo);

    let mut post = InspectedPost::with_metadata(
        video_id,
        username,
        display_name,
        post_url,
        created_at,
        caption,
        music_title,
        music_author,
        music_url,
    );
    post.items = items;
    Some(post)
}

fn scan_value_for_post(
    root: &Value,
    video_hint: Option<&str>,
    username_hint: Option<&str>,
) -> Option<InspectedPost> {
    if let Some(seed) = parse_ttnow_seed(root, video_hint) {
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
            if let Some(post) = build_post_from_node(val, video_hint, username_hint) {
                if video_hint.is_some_and(|hint| !hint.is_empty() && post.video_id == hint) {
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

/// Single "Ảnh gốc" format entry for a photo post.
fn original_image_format(
    id: String,
    width: u32,
    height: u32,
    primary: &str,
    fallbacks: Vec<String>,
) -> MediaFormat {
    let label = if width > 0 && height > 0 {
        format!("{width}x{height} Ảnh gốc")
    } else {
        "Ảnh gốc".to_string()
    };
    MediaFormat {
        id,
        label,
        width,
        height,
        bandwidth: (width as u64) * (height as u64),
        codecs: String::new(),
        ext: infer_image_ext_from_url(primary).to_string(),
        video_url: primary.to_string(),
        requires_mux: false,
        audio_url: None,
        fallback_urls: fallbacks,
    }
}

pub fn extract_post_from_json_text_with_user(
    raw: &str,
    video_hint: Option<&str>,
    username_hint: Option<&str>,
) -> Option<InspectedPost> {
    let cleaned = raw.trim();
    if cleaned.is_empty() || cleaned.len() > 12 * 1024 * 1024 {
        return None;
    }
    if let Ok(parsed) = serde_json::from_str::<Value>(cleaned) {
        if let Some(post) = scan_value_for_post(&parsed, video_hint, username_hint) {
            return Some(post);
        }
    }
    None
}

fn find_meta_content(html: &str, attr_name: &str, attr_value: &str) -> Option<String> {
    let mut pos = 0;
    while let Some(idx) = find_ascii_ignore_case(&html[pos..], "<meta") {
        let abs = pos + idx;
        let Some(gt_rel) = html[abs..].find('>') else {
            break;
        };
        let tag = &html[abs..abs + gt_rel + 1];
        pos = abs + gt_rel + 1;
        let matches =
            read_xml_attr(tag, attr_name).is_some_and(|v| v.eq_ignore_ascii_case(attr_value));
        if matches {
            if let Some(content) = read_xml_attr(tag, "content") {
                return Some(unescape_url(&content));
            }
        }
    }
    None
}

fn find_script_inner_by_id<'a>(html: &'a str, id_name: &str) -> Option<&'a str> {
    let needle = format!("id=\"{id_name}\"");
    let needle_sq = format!("id='{id_name}'");
    let idx = find_ascii_ignore_case(html, &needle)
        .or_else(|| find_ascii_ignore_case(html, &needle_sq))?;
    let gt = html[idx..].find('>')? + idx + 1;
    let end = find_ascii_ignore_case(&html[gt..], "</script>")? + gt;
    Some(html[gt..end].trim())
}

pub fn extract_post_from_html_with_user(
    html: &str,
    video_hint: Option<&str>,
    username_hint: Option<&str>,
) -> Option<InspectedPost> {
    for script_id in ["__UNIVERSAL_DATA_FOR_REHYDRATION__", "SIGI_STATE"] {
        if let Some(inner) = find_script_inner_by_id(html, script_id) {
            if let Some(post) =
                extract_post_from_json_text_with_user(inner, video_hint, username_hint)
            {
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
            if let Some(post) =
                extract_post_from_json_text_with_user(inner, video_hint, username_hint)
            {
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
                label: "Video MP4".to_string(),
                width: 0,
                height: 0,
                bandwidth: 0,
                codecs: String::new(),
                ext: "mp4".to_string(),
                video_url: url,
                requires_mux: false,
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
                label: "Ảnh gốc".to_string(),
                width: 0,
                height: 0,
                bandwidth: 0,
                codecs: String::new(),
                ext: ext.to_string(),
                video_url: url,
                requires_mux: false,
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
        .map(normalize_tiktok_username)
        .unwrap_or_default();
    let is_photo = items.iter().all(|i| i.kind == "image");
    let post_url = canonical_post_url(&username, &video_id, is_photo);

    let mut post = InspectedPost::with_metadata(
        video_id,
        username,
        String::new(),
        post_url,
        String::new(),
        caption,
        None,
        None,
        None,
    );
    post.items = items;
    Some(post)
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
        .map(normalize_tiktok_username)
        .unwrap_or_default();
    let video_id = json_str(&val, &["embed_product_id"])
        .map(str::to_string)
        .or_else(|| video_hint.map(str::to_string))
        .unwrap_or_default();
    if username.is_empty() && caption.is_empty() && display_name.is_empty() {
        return None;
    }
    let post_url = canonical_post_url(&username, &video_id, false);
    Some(InspectedPost::with_metadata(
        video_id,
        username,
        display_name,
        post_url,
        String::new(),
        caption,
        None,
        None,
        None,
    ))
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
    rich
}

/// Choose the richer post between HTTP inspection and a page-side JS seed, merging metadata when IDs match.
pub fn pick_richer_inspected_post(
    http_post: InspectedPost,
    seed_post: InspectedPost,
) -> InspectedPost {
    let same_id = (http_post.video_id.is_empty() && seed_post.video_id.is_empty())
        || (!http_post.video_id.is_empty()
            && !seed_post.video_id.is_empty()
            && http_post.video_id == seed_post.video_id);
    let seed_has_formats = seed_post.items.iter().any(|item| !item.formats.is_empty());
    if !same_id || !seed_has_formats {
        return http_post;
    }
    merge_inspected_post(http_post, seed_post)
}

pub fn is_complete_inspected_post(post: &InspectedPost, requested_video_id: Option<&str>) -> bool {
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
