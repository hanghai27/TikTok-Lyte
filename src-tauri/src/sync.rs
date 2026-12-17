use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

use crate::settings::SettingsState;

const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;
const MAX_UPDATE_YML_BYTES: u64 = 256 * 1024;

/// One shared HTTP client for all sync/update checks — avoids rebuilding the
/// TLS connector per call. Per-request timeouts are set on each builder.
fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

/// Remote sync + update-check state (port of the old sync.js/updater.js,
/// reduced to what Tauri can do without extra plugins).
#[derive(Default)]
pub struct SyncState {
    pub etag: Mutex<Option<String>>,
    pub busy: Mutex<bool>,
    pub last_check: Mutex<Option<Instant>>,
    pub last_result: Mutex<Option<Value>>,
}

#[derive(Deserialize, Default)]
struct Manifest {
    epoch: Option<u64>,
    #[serde(rename = "minShell")]
    min_shell: Option<String>,
    #[serde(rename = "purgeServiceWorkers")]
    purge_service_workers: Option<bool>,
    reload: Option<bool>,
    message: Option<String>,
}

fn setting_bool(app: &AppHandle, key: &str, default: bool) -> bool {
    crate::settings::get_bool(&app.state::<SettingsState>(), key, default)
}

fn setting_u64(app: &AppHandle, key: &str, default: u64) -> u64 {
    crate::settings::get_u64(&app.state::<SettingsState>(), key, default)
}

fn setting_str(app: &AppHandle, key: &str) -> String {
    crate::settings::get_str(&app.state::<SettingsState>(), key)
}

/// Persist a settings update before publishing it to the in-memory state.
fn settings_patch(app: &AppHandle, patch: serde_json::Map<String, Value>) -> Result<(), String> {
    let settings = app.state::<SettingsState>();
    let mut map = settings.0.lock().map_err(|_| "settings lock poisoned")?;
    let mut next = map.clone();
    next.extend(patch);
    crate::settings::save_settings(app, &next)?;
    *map = next;
    Ok(())
}

fn try_acquire_sync_slot(busy: &Mutex<bool>) -> bool {
    let mut busy = busy.lock().unwrap_or_else(|error| error.into_inner());
    if *busy {
        false
    } else {
        *busy = true;
        true
    }
}

fn semver_tuple(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().trim_start_matches('v').split('-').next()?;
    let mut it = core.split('.');
    Some((
        it.next()?.parse().ok()?,
        it.next().unwrap_or("0").parse().ok()?,
        it.next().unwrap_or("0").parse().ok()?,
    ))
}

fn semver_gt(a: &str, b: &str) -> bool {
    match (semver_tuple(a), semver_tuple(b)) {
        (Some(x), Some(y)) => x > y,
        _ => false,
    }
}

enum BoundedReadError {
    TooLarge(&'static str),
    Transport(String),
}

async fn read_bounded_text(
    response: reqwest::Response,
    max_bytes: u64,
    limit_err: &'static str,
) -> Result<String, BoundedReadError> {
    if response.content_length().is_some_and(|len| len > max_bytes) {
        return Err(BoundedReadError::TooLarge(limit_err));
    }
    let body = response
        .text()
        .await
        .map_err(|e| BoundedReadError::Transport(e.to_string()))?;
    if body.len() as u64 > max_bytes {
        return Err(BoundedReadError::TooLarge(limit_err));
    }
    Ok(body)
}

/// Reload all open TikTok app windows (`main` & `window-*`), leaving
/// downloader, settings, and OAuth popup windows untouched.
fn reload_tabs(app: &AppHandle) {
    for win in crate::tiktok_app_windows(app) {
        let _ = win.eval("try{location.reload()}catch(e){}");
    }
}

/// Resets `SyncState::busy` on drop — including on panic — so a failed check
/// can never leave sync permanently latched as "busy".
struct BusyGuard(AppHandle);

impl Drop for BusyGuard {
    fn drop(&mut self) {
        if let Ok(mut busy) = self.0.state::<SyncState>().busy.lock() {
            *busy = false;
        }
    }
}

/// One manifest check. `manual` bypasses the enabled flag.
pub async fn sync_check(app: AppHandle, manual: bool) -> Result<Value, String> {
    let enabled = setting_bool(&app, "syncEnabled", false);
    let manifest_url = setting_str(&app, "syncManifestUrl");
    if !enabled && !manual {
        return Ok(json!({ "state": "disabled" }));
    }
    if manifest_url.is_empty() {
        return Ok(json!({
            "state": "error",
            "message": "Chưa cấu hình URL tệp manifest."
        }));
    }

    {
        let state = app.state::<SyncState>();
        if !try_acquire_sync_slot(&state.busy) {
            return Ok(json!({ "state": "busy", "message": "Đang có tiến trình đồng bộ." }));
        }
    }
    let _busy_guard = BusyGuard(app.clone());

    let result = sync_check_inner(&app, &manifest_url).await;

    if let Ok(mut last) = app.state::<SyncState>().last_result.lock() {
        *last = Some(result.clone());
    }
    if let Ok(mut t) = app.state::<SyncState>().last_check.lock() {
        *t = Some(Instant::now());
    }
    Ok(result)
}

async fn sync_check_inner(app: &AppHandle, url: &str) -> Value {
    let state = app.state::<SyncState>();
    let etag = state.etag.lock().ok().and_then(|e| e.clone());

    let mut req = http_client()
        .get(url)
        .timeout(Duration::from_secs(8))
        .header("Cache-Control", "no-cache");
    if let Some(tag) = etag {
        req = req.header("If-None-Match", tag);
    }

    let response = match req.send().await {
        Ok(r) => r,
        Err(e) => {
            let msg = if e.is_timeout() {
                "Đồng bộ quá thời gian chờ.".into()
            } else {
                e.to_string()
            };
            return json!({ "state": "error", "message": msg });
        }
    };

    if response.status().as_u16() == 304 {
        return json!({
            "state": "current",
            "message": "Tệp manifest đồng bộ không thay đổi."
        });
    }
    if !response.status().is_success() {
        return json!({
            "state": "error",
            "message": format!("Lỗi HTTP từ manifest: {}", response.status())
        });
    }

    let response_etag = response
        .headers()
        .get("etag")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);

    let body = match read_bounded_text(
        response,
        MAX_MANIFEST_BYTES,
        "Tệp manifest vượt quá kích thước cho phép.",
    )
    .await
    {
        Ok(text) => text,
        Err(BoundedReadError::TooLarge(msg)) => return json!({ "state": "error", "message": msg }),
        Err(BoundedReadError::Transport(msg)) => {
            return json!({ "state": "error", "message": msg })
        }
    };
    let manifest: Manifest = match serde_json::from_str(&body) {
        Ok(m) => m,
        Err(e) => {
            return json!({
                "state": "error",
                "message": format!("Tệp manifest không hợp lệ: {e}")
            })
        }
    };
    let result = apply_manifest(app, manifest).await;
    if result.get("state").and_then(Value::as_str) != Some("error") {
        if let Some(tag) = response_etag {
            if let Ok(mut etag) = state.etag.lock() {
                *etag = Some(tag);
            }
        }
    }
    result
}

async fn apply_manifest(app: &AppHandle, manifest: Manifest) -> Value {
    let previous = setting_u64(app, "syncEpoch", 0);
    let epoch = manifest.epoch.unwrap_or(0);

    if let Some(min_shell) = &manifest.min_shell {
        if semver_gt(min_shell, env!("CARGO_PKG_VERSION")) {
            let msg = format!(
                "Phiên bản TikTok-Lyte {min_shell}+ được yêu cầu cho bản dựng trang hiện tại. \
                 Vui lòng cập nhật ứng dụng."
            );
            return json!({ "state": "outdated", "message": msg });
        }
    }

    if epoch <= previous {
        return json!({
            "state": "current",
            "message": "Đã đồng bộ với manifest mới nhất."
        });
    }

    let mut patch = serde_json::Map::new();
    patch.insert("syncEpoch".into(), json!(epoch));
    if let Err(error) = settings_patch(app, patch) {
        return json!({
            "state": "error",
            "message": format!("Không thể lưu trạng thái đồng bộ: {error}")
        });
    }

    if manifest.purge_service_workers.unwrap_or(false) || manifest.reload.unwrap_or(true) {
        reload_tabs(app);
    }

    let message = manifest
        .message
        .unwrap_or_else(|| format!("Đã đồng bộ bản dựng TikTok {epoch}."));
    let _ = app.emit(
        "sync-result",
        json!({ "state": "updated", "message": message, "epoch": epoch }),
    );
    json!({ "state": "updated", "message": message, "epoch": epoch })
}

/// Periodic background sync — spawn once at startup.
pub fn start_sync_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let enabled = setting_bool(&app, "syncEnabled", false);
            let interval = setting_u64(&app, "syncIntervalMinutes", 30).clamp(5, 24 * 60);
            let due = app
                .state::<SyncState>()
                .last_check
                .lock()
                .ok()
                .and_then(|t| t.map(|i| i.elapsed() >= Duration::from_secs(interval * 60)))
                .unwrap_or(true);
            if enabled && due {
                let _ = sync_check(app.clone(), false).await;
            }
        }
    });
}

// ---- updater (best effort: check a generic electron-updater style feed) ----

/// Check `updateFeedUrl` for a `latest.yml` (electron-updater generic feed
/// format) and report whether a newer version exists. Download/install is
/// left to the user — Tauri's updater plugin needs signed artifacts.
pub async fn update_check(app: AppHandle) -> Result<Value, String> {
    let feed = setting_str(&app, "updateFeedUrl")
        .trim_end_matches('/')
        .to_string();
    if feed.is_empty() {
        return Ok(json!({ "state": "disabled", "message": "Chưa cấu hình nguồn cập nhật." }));
    }

    let yml_url = if feed.ends_with(".yml") || feed.ends_with(".yaml") {
        feed.clone()
    } else {
        format!("{feed}/latest.yml")
    };
    let response = http_client()
        .get(&yml_url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let text = match read_bounded_text(
        response,
        MAX_UPDATE_YML_BYTES,
        "Tệp latest.yml vượt quá kích thước cho phép.",
    )
    .await
    {
        Ok(text) => text,
        Err(BoundedReadError::TooLarge(msg)) => {
            return Ok(json!({ "state": "error", "message": msg }));
        }
        Err(BoundedReadError::Transport(msg)) => return Err(msg),
    };

    // latest.yml is YAML; we only need the top-level `version:` scalar.
    let remote_version = text
        .lines()
        .find_map(|l| {
            l.trim()
                .strip_prefix("version:")
                .map(|v| v.trim().to_string())
        })
        .unwrap_or_default();
    if remote_version.is_empty() {
        return Ok(json!({ "state": "error", "message": "Không thể đọc tệp latest.yml" }));
    }

    if semver_gt(&remote_version, env!("CARGO_PKG_VERSION")) {
        let result = json!({
            "state": "available",
            "version": remote_version,
            "current": env!("CARGO_PKG_VERSION"),
            "feedUrl": feed,
            "message": format!(
                "Đã có phiên bản v{remote_version} — hãy tải xuống từ nguồn cập nhật."
            ),
        });
        let _ = app.emit("update-available", &result);
        Ok(result)
    } else {
        Ok(json!({
            "state": "latest",
            "version": remote_version,
            "current": env!("CARGO_PKG_VERSION"),
            "message": format!(
                "Bạn đang sử dụng phiên bản mới nhất (v{}).",
                env!("CARGO_PKG_VERSION")
            ),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};
    use std::thread;

    #[test]
    fn sync_slot_is_acquired_by_only_one_concurrent_caller() {
        let busy = Arc::new(Mutex::new(false));
        let barrier = Arc::new(Barrier::new(12));
        let workers = (0..12)
            .map(|_| {
                let busy = Arc::clone(&busy);
                let barrier = Arc::clone(&barrier);
                thread::spawn(move || {
                    barrier.wait();
                    try_acquire_sync_slot(&busy)
                })
            })
            .collect::<Vec<_>>();

        let acquired = workers
            .into_iter()
            .map(|worker| worker.join().expect("sync worker"))
            .filter(|acquired| *acquired)
            .count();
        assert_eq!(acquired, 1);
    }
}
