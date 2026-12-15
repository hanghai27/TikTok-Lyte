use super::*;

/// Map unsafe characters to '_'; keeps ASCII alphanumerics, '_' and '.',
/// plus any characters listed in `extra_allowed` (e.g. '-' for path segments).
fn map_segment_chars(raw: &str, extra_allowed: &str) -> String {
    raw.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric()
                || matches!(c, '_' | '.')
                || extra_allowed.contains(c)
            {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Prefix '_' when the stem collides with a Windows reserved device name.
fn guard_windows_reserved(stem: &str) -> String {
    if is_windows_reserved_stem(stem) {
        format!("_{stem}")
    } else {
        stem.to_string()
    }
}

pub fn sanitize_path_segment(raw: &str) -> String {
    let cleaned = map_segment_chars(raw, "-");
    let trimmed = cleaned.trim_matches(|c| c == '.' || c == '_');
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        String::new()
    } else {
        let capped: String = trimmed.chars().take(80).collect();
        guard_windows_reserved(&capped)
    }
}

pub fn build_source_filename_stem(username: &str, created_at: &str, video_id: &str) -> String {
    let cleaned_user = map_segment_chars(username.trim().trim_start_matches('@'), "");
    let user_part = cleaned_user.trim_matches(|c| c == '.' || c == '_');
    let user = if user_part.is_empty() {
        "tiktok"
    } else {
        user_part
    };
    let user_capped: String = user.chars().take(36).collect();
    let user_capped = guard_windows_reserved(&user_capped);

    let date_digits: String = created_at
        .chars()
        .take(10)
        .filter(|c| c.is_ascii_digit())
        .collect();
    let date_part = if date_digits.len() == 8 {
        date_digits
    } else {
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format_unix_yyyymmdd_utc(now_secs)
    };

    let id_part: String = video_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(24)
        .collect();
    if id_part.is_empty() {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        format!("{user_capped}-{date_part}-{seq}")
    } else {
        format!("{user_capped}-{date_part}-{id_part}")
    }
}

pub fn item_slide_stem(base: &str, item_index: usize, item_count: usize) -> String {
    if item_count >= 10 {
        format!("{base}-slide-{:02}", item_index + 1)
    } else if item_count > 1 {
        format!("{base}-slide-{}", item_index + 1)
    } else {
        base.to_string()
    }
}

pub fn format_caption_document(post: &InspectedPost) -> String {
    let mut lines = Vec::new();
    if !post.username.trim().is_empty() {
        if post.display_name.trim().is_empty() {
            lines.push(format!("Author: @{}", post.username.trim()));
        } else {
            lines.push(format!(
                "Author: {} (@{})",
                post.display_name.trim(),
                post.username.trim()
            ));
        }
    }
    if !post.post_url.trim().is_empty() {
        lines.push(format!("URL: {}", post.post_url.trim()));
    }
    if !post.created_at.trim().is_empty() {
        lines.push(format!("Date: {}", post.created_at.trim()));
    }
    if let Some(title) = post.music_title.as_deref().filter(|s| !s.trim().is_empty()) {
        let music_line = match post
            .music_author
            .as_deref()
            .filter(|s| !s.trim().is_empty())
        {
            Some(author) => format!("Sound: {} — {}", title.trim(), author.trim()),
            None => format!("Sound: {}", title.trim()),
        };
        lines.push(music_line);
    }
    if !lines.is_empty() {
        lines.push(String::new());
    }
    let body = post.caption.trim();
    lines.push(if body.is_empty() {
        "(No caption text available for this post)".to_string()
    } else {
        body.to_string()
    });
    lines.join("\n")
}

pub fn build_metadata_json(post: &InspectedPost) -> Result<String, String> {
    let payload = serde_json::json!({
        "videoId": post.video_id,
        "username": post.username,
        "displayName": post.display_name,
        "postUrl": post.post_url,
        "createdAt": post.created_at,
        "caption": post.caption,
        "musicTitle": post.music_title,
        "musicAuthor": post.music_author,
        "mediaCount": post.items.len(),
    });
    serde_json::to_string_pretty(&payload).map_err(|e| e.to_string())
}
