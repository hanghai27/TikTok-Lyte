use crate::error::Result;
use tauri::Url;

/// Allowlist of URL schemes that may be handed to the OS shell opener.
/// `javascript:`, `data:`, `vbscript:`, `file:` etc. are refused — a remote
/// page must never be able to make the desktop shell execute arbitrary
/// content through this command.
const ALLOWED_SCHEMES: [&str; 3] = ["http", "https", "mailto"];

pub(crate) fn open_safe_url_internal(url: &str) -> Result<()> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.contains(['\r', '\n', '\0']) {
        return Err(crate::error::AppError::Custom(
            "invalid URL: empty or contains control characters".to_string(),
        ));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|e| crate::error::AppError::Custom(format!("invalid URL: {e}")))?;
    let scheme = parsed.scheme().to_ascii_lowercase();
    if !ALLOWED_SCHEMES.contains(&scheme.as_str()) {
        return Err(crate::error::AppError::Custom(format!(
            "scheme '{scheme}' is not allowed for external opening"
        )));
    }
    // http(s) URLs must have a real host and no embedded credentials —
    // `https://user:pass@host/` would leak secrets to the OS handler.
    if matches!(scheme.as_str(), "http" | "https")
        && (parsed.username() != ""
            || parsed.password().is_some()
            || parsed.host_str().is_none())
    {
        return Err(crate::error::AppError::Custom(
            "invalid URL: missing host or contains credentials".to_string(),
        ));
    }
    open::that(parsed.as_str()).map_err(|e| crate::error::AppError::Custom(e.to_string()))?;
    Ok(())
}

/// Open a URL in the OS default browser / handler (legacy command alias).
#[tauri::command]
pub async fn jump_to_external(url: String) -> Result<()> {
    open_safe_url_internal(&url)
}

/// Open a URL in the OS default browser / handler.
#[tauri::command]
pub async fn open_external_url(url: String) -> Result<()> {
    open_safe_url_internal(&url)
}
