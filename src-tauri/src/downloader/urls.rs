use super::*;

/// Parse an HTTP(S) URL that is safe to pass to network helpers.
/// Reject malformed URLs, missing hosts, embedded credentials, and control characters.
fn parse_safe_http_url(url: &str) -> Option<Url> {
    let trimmed = url.trim();
    if trimmed.contains(['\r', '\n', '\0']) {
        return None;
    }
    // The URL parser normalizes an empty authority in inputs such as
    // "https:///example.com" into a valid-looking host. Require the
    // authority to be present before parsing so malformed slash forms fail closed.
    let (_, after_scheme) = trimmed.split_once("://")?;
    let authority = after_scheme.split(['/', '?', '#']).next()?;
    if authority.is_empty() {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return None;
    }
    Some(parsed)
}

fn tiktok_host_from_url(url: &str) -> Option<String> {
    parse_safe_http_url(url)?
        .host_str()
        .map(str::to_ascii_lowercase)
}

fn is_tiktok_app_host_name(host: &str) -> bool {
    // Session cookies belong only on TikTok's web application hosts. Other
    // subdomains (for example v16-webapp-prime.tiktok.com) can be media/CDN
    // endpoints and must never receive the authenticated Cookie header.
    matches!(host, "tiktok.com" | "www.tiktok.com" | "m.tiktok.com")
}

fn is_tiktok_share_host_name(host: &str) -> bool {
    // Share shorteners are valid input URLs, but are intentionally excluded
    // from is_tiktok_app_host_name so they can never receive session cookies.
    is_tiktok_app_host_name(host)
        || matches!(host, "vm.tiktok.com" | "vt.tiktok.com" | "tiktokv.com")
        || host.ends_with(".tiktokv.com")
}

pub fn is_safe_http_url(url: &str) -> bool {
    parse_safe_http_url(url).is_some()
}

/// Returns true only for first-party TikTok web/API hosts that may receive TikTok session cookies.
pub fn is_tiktok_app_host(url: &str) -> bool {
    tiktok_host_from_url(url).is_some_and(|host| is_tiktok_app_host_name(&host))
}

pub fn is_tiktok_share_url(url: &str) -> bool {
    tiktok_host_from_url(url).is_some_and(|host| is_tiktok_share_host_name(&host))
}

fn is_tiktok_cdn_host(host: &str) -> bool {
    const EXACT_SUFFIXES: &[&str] = &[
        "tiktok.com",
        "tiktokcdn.com",
        "tiktokcdn-us.com",
        "tiktokcdn-eu.com",
        "tiktokcdn-in.com",
        "tiktokv.com",
        "tiktokv.us",
        "tiktokv.eu",
        "muscdn.com",
        "byteoversea.com",
        "ibytedtos.com",
        "ibyteimg.com",
        "byteimg.com",
        "ttwstatic.com",
        "pstatp.com",
        "snssdk.com",
        "amemv.com",
    ];
    if EXACT_SUFFIXES
        .iter()
        .any(|d| host == *d || host.strip_suffix(d).is_some_and(|p| p.ends_with('.')))
    {
        return true;
    }
    // No loose `tiktokcdn-*` suffix match: `tiktokcdn-evil.com` is a
    // registrable lookalike domain and must not be treated as TikTok CDN.
    false
}

pub fn is_tiktok_media_url(url: &str) -> bool {
    parse_safe_http_url(url)
        .filter(|parsed| parsed.scheme() == "https")
        .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| is_tiktok_cdn_host(&host))
}

pub fn unescape_url(raw: &str) -> String {
    raw.trim()
        .replace("\\u0026", "&")
        .replace("\\u003A", ":")
        .replace("\\u003a", ":")
        .replace("\\u002F", "/")
        .replace("\\u002f", "/")
        .replace("\\u003F", "?")
        .replace("\\u003f", "?")
        .replace("\\u003D", "=")
        .replace("\\u003d", "=")
        .replace("\\/", "/")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
}

/// Strip MSE/DASH byte-range query parameters so downloads fetch the complete stream.
pub fn strip_media_range_params(raw: &str) -> String {
    let decoded = unescape_url(raw);
    if !is_safe_http_url(&decoded) {
        return String::new();
    }
    let Some((base, query)) = decoded.split_once('?') else {
        return decoded;
    };
    let (query, fragment) = match query.split_once('#') {
        Some((q, f)) => (q, Some(f)),
        None => (query, None),
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or("");
            !matches!(
                key.to_ascii_lowercase().as_str(),
                "bytestart" | "byteend" | "range" | "segment" | "chunk" | "part"
            )
        })
        .collect();
    let mut rebuilt = base.to_string();
    if !kept.is_empty() {
        rebuilt.push('?');
        rebuilt.push_str(&kept.join("&"));
    }
    if let Some(frag) = fragment {
        rebuilt.push('#');
        rebuilt.push_str(frag);
    }
    rebuilt
}

pub(super) fn sanitize_media_url(raw: &str) -> Option<String> {
    let cleaned = strip_media_range_params(raw);
    if cleaned.is_empty() || !is_tiktok_media_url(&cleaned) {
        None
    } else {
        Some(cleaned)
    }
}

pub fn is_tiktok_shortlink(input: &str) -> bool {
    let Some(parsed) = parse_safe_http_url(input) else {
        return false;
    };
    let Some(host) = parsed.host_str().map(str::to_ascii_lowercase) else {
        return false;
    };
    host == "vm.tiktok.com"
        || host == "vt.tiktok.com"
        || (is_tiktok_app_host_name(&host) && parsed.path().starts_with("/t/"))
}

pub fn video_id_from_url(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.chars().all(|c| c.is_ascii_digit()) && (5..=24).contains(&trimmed.len()) {
        return Some(trimmed.to_string());
    }
    if (trimmed.contains("://") || trimmed.to_ascii_lowercase().starts_with("http"))
        && !is_tiktok_share_url(trimmed)
    {
        return None;
    }
    for marker in ["/video/", "/photo/", "/embed/v2/", "/v/"] {
        if let Some(pos) = trimmed.find(marker) {
            let rest = &trimmed[pos + marker.len()..];
            let seg = rest
                .split(['/', '?', '#', '&', '.'])
                .next()
                .unwrap_or("")
                .trim();
            if !seg.is_empty() && seg.chars().all(|c| c.is_ascii_digit()) {
                return Some(seg.to_string());
            }
        }
    }
    if let Ok(parsed) = Url::parse(trimmed) {
        for (k, v) in parsed.query_pairs() {
            if matches!(k.as_ref(), "item_id" | "aweme_id" | "video_id") {
                let id = v.trim();
                if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
                    return Some(id.to_string());
                }
            }
        }
    }
    None
}

pub fn username_from_url(input: &str) -> Option<String> {
    let parsed = parse_safe_http_url(input)?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !is_tiktok_share_host_name(&host) {
        return None;
    }
    let first = parsed.path_segments()?.next()?.trim();
    if let Some(user) = first.strip_prefix('@') {
        let clean = user.trim();
        if !clean.is_empty() && clean != "i" {
            return Some(clean.to_string());
        }
    }
    None
}

pub(super) fn normalize_tiktok_username(value: &str) -> String {
    value.trim().trim_start_matches('@').to_string()
}

pub fn canonical_post_url(username: &str, video_id: &str, is_photo: bool) -> String {
    let kind_seg = if is_photo { "photo" } else { "video" };
    if !video_id.trim().is_empty() {
        let user = normalize_tiktok_username(username);
        if !user.is_empty() {
            format!(
                "https://www.tiktok.com/@{user}/{kind_seg}/{}",
                video_id.trim()
            )
        } else {
            format!("https://www.tiktok.com/@i/{kind_seg}/{}", video_id.trim())
        }
    } else {
        TIKTOK_REFERER.to_string()
    }
}
