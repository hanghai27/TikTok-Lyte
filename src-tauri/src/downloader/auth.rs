use super::*;

/// Strip CR/LF/NUL — required before values are embedded in headers or curl config.
fn strip_ctl_chars(raw: &str) -> String {
    raw.chars()
        .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
        .collect()
}

pub fn cookie_header_from_pairs(pairs: &[(String, String)]) -> Option<String> {
    let mut seen = HashSet::new();
    let mut cookie_parts = Vec::new();
    for (k, v) in pairs {
        let name = strip_ctl_chars(k);
        let val = strip_ctl_chars(v);
        if name.is_empty() || val.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        cookie_parts.push(format!("{name}={val}"));
    }
    (!cookie_parts.is_empty()).then(|| cookie_parts.join("; "))
}

/// Forward only explicitly allowlisted TikTok media cookies to allowlisted CDN hosts.
/// Never send sessionid/sid_tt or the full app cookie jar to media servers.
pub(super) fn tiktok_media_cookie_header(raw: Option<&str>) -> Option<String> {
    let mut has_chain_token = false;
    let mut has_ttwid = false;
    let mut allowed = Vec::new();
    for part in raw?.split(';') {
        let Some((name, value)) = part.trim().split_once('=') else {
            continue;
        };
        let clean_name = name.trim();
        let value = strip_ctl_chars(value).trim().to_string();
        if value.is_empty() {
            continue;
        }
        if clean_name.eq_ignore_ascii_case("tt_chain_token") && !has_chain_token {
            has_chain_token = true;
            allowed.push(format!("tt_chain_token={value}"));
        } else if clean_name.eq_ignore_ascii_case("ttwid") && !has_ttwid {
            has_ttwid = true;
            allowed.push(format!("ttwid={value}"));
        }
    }
    (!allowed.is_empty()).then(|| allowed.join("; "))
}

pub fn tiktok_auth_cookies(app: &AppHandle, main_window_label: &str) -> Option<String> {
    let mut pairs = Vec::new();
    if let Some(win) = app.get_webview_window(main_window_label) {
        if let Ok(tt_url) = TIKTOK_REFERER.parse() {
            if let Ok(cookies) = win.cookies_for_url(tt_url) {
                for cookie in cookies {
                    pairs.push((cookie.name().to_string(), cookie.value().to_string()));
                }
            }
        }
    }
    cookie_header_from_pairs(&pairs)
}

pub(super) fn escape_curl_config_header(header_name: &str, value: &str) -> Option<String> {
    let trimmed = strip_ctl_chars(value);
    let trimmed = trimmed.trim();
    if trimmed.is_empty() {
        return None;
    }
    let escaped = trimmed.replace('\\', "\\\\").replace('"', "\\\"");
    Some(format!("header = \"{header_name}: {escaped}\"\n"))
}

#[cfg(test)]
mod media_cookie_tests {
    use super::*;

    #[test]
    fn media_cookie_header_forwards_only_allowlisted_tiktok_cookies() {
        let raw = Some(
            "sessionid=private-session; tt_chain_token=media-token%3Aabc; sid_tt=private-sid; ttwid=device",
        );
        assert_eq!(
            tiktok_media_cookie_header(raw).as_deref(),
            Some("tt_chain_token=media-token%3Aabc; ttwid=device")
        );
    }

    #[test]
    fn media_cookie_header_preserves_equals_in_token_value() {
        assert_eq!(
            tiktok_media_cookie_header(Some("tt_chain_token=abc==; sessionid=private")).as_deref(),
            Some("tt_chain_token=abc==")
        );
    }

    #[test]
    fn media_cookie_header_allows_ttwid_but_not_account_session_cookies() {
        assert_eq!(
            tiktok_media_cookie_header(Some("sessionid=private; ttwid=device")).as_deref(),
            Some("ttwid=device")
        );
        assert_eq!(
            tiktok_media_cookie_header(Some("sessionid=private; sid_tt=private")),
            None
        );
        assert_eq!(tiktok_media_cookie_header(None), None);
    }
}
