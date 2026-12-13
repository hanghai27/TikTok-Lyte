use super::*;

pub fn cookie_header_from_pairs(pairs: &[(String, String)]) -> Option<String> {
    let mut seen = HashSet::new();
    let mut cookie_parts = Vec::new();
    for (k, v) in pairs {
        let name: String = k
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
            .collect();
        let val: String = v
            .chars()
            .filter(|c| !matches!(c, '\r' | '\n' | '\0'))
            .collect();
        if name.is_empty() || val.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        cookie_parts.push(format!("{name}={val}"));
    }
    (!cookie_parts.is_empty()).then(|| cookie_parts.join("; "))
}

#[allow(dead_code)]
pub fn cookie_header_and_csrf_from_pairs(
    pairs: &[(String, String)],
) -> (Option<String>, Option<String>) {
    (cookie_header_from_pairs(pairs), None)
}

pub fn tiktok_auth_cookies(app: &AppHandle, main_window_label: &str) -> Option<String> {
    let mut pairs = Vec::new();
    if let Some(win) = app.get_webview_window(main_window_label) {
        if let Ok(tt_url) = "https://www.tiktok.com/".parse() {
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
    let clean: String = value
        .chars()
        .filter(|&c| c != '\r' && c != '\n' && c != '\0')
        .collect();
    let trimmed = clean.trim();
    if trimmed.is_empty() {
        return None;
    }
    let escaped = trimmed.replace('\\', "\\\\").replace('"', "\\\"");
    Some(format!("header = \"{header_name}: {escaped}\"\n"))
}
