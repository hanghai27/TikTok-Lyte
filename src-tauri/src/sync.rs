use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

use crate::settings::SettingsState;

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

fn get_str(map: &serde_json::Map<String, Value>, key: &str) -> String {
    map.get(key)
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

fn get_bool(map: &serde_json::Map<String, Value>, key: &str, default: bool) -> bool {
    map.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
}

fn get_u64(map: &serde_json::Map<String, Value>, key: &str, default: u64) -> u64 {
    map.get(key).and_then(|v| v.as_u64()).unwrap_or(default)
}

fn settings_map(app: &AppHandle) -> serde_json::Map<String, Value> {
    app.state::<SettingsState>()
        .0
        .lock()
        .map(|m| m.clone())
        .unwrap_or_default()
}

/// Merge `patch` into the settings map and persist it (quiet — no side effects).
fn settings_patch(app: &AppHandle, patch: serde_json::Map<String, Value>) {
    if let Ok(mut map) = app.state::<SettingsState>().0.lock() {
        for (k, v) in patch {
            map.insert(k, v);
        }
        let _ = crate::settings::save_settings(app, &map);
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

/// Reload ONLY the main TikTok window. The old version reloaded every window
/// except settings — a manifest `reload` would kill the downloader mid-transfer
/// and reset popup/login windows unnecessarily.
fn reload_tabs(app: &AppHandle) {
    if let Some(main) = app.get_webview_window("main") {
        let _ = main.eval("try{location.reload()}catch(e){}");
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
    let map = settings_map(&app);
    let enabled = get_bool(&map, "syncEnabled", false);
    let manifest_url = get_str(&map, "syncManifestUrl");
    if !enabled && !manual {
        return Ok(json!({ "state": "disabled" }));
    }
    if manifest_url.is_empty() {
        return Ok(json!({ "state": "error", "message": "No manifest URL configured." }));
    }

    {
        let state = app.state::<SyncState>();
        if state.busy.lock().map(|b| *b).unwrap_or(false) {
            return Ok(json!({ "state": "busy", "message": "Sync already running." }));
        }
        *state.busy.lock().unwrap_or_else(|e| e.into_inner()) = true;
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
            return json!({
                "state": "error",
                "message": if e.is_timeout() { "Sync timed out.".into() } else { e.to_string() }
            })
        }
    };

    if response.status().as_u16() == 304 {
        return json!({ "state": "current", "message": "Sync manifest unchanged." });
    }
    if !response.status().is_success() {
        return json!({ "state": "error", "message": format!("Manifest HTTP {}", response.status()) });
    }

    if let Some(tag) = response.headers().get("etag").and_then(|v| v.to_str().ok()) {
        if let Ok(mut e) = state.etag.lock() {
            *e = Some(tag.to_string());
        }
    }

    let body = match response.text().await {
        Ok(t) => t,
        Err(e) => return json!({ "state": "error", "message": e.to_string() }),
    };
    let manifest: Manifest = match serde_json::from_str(&body) {
        Ok(m) => m,
        Err(e) => return json!({ "state": "error", "message": format!("Bad manifest: {e}") }),
    };
    apply_manifest(app, manifest).await
}

async fn apply_manifest(app: &AppHandle, manifest: Manifest) -> Value {
    let map = settings_map(app);
    let previous = get_u64(&map, "syncEpoch", 0);
    let epoch = manifest.epoch.unwrap_or(0);

    if let Some(min_shell) = &manifest.min_shell {
        if semver_gt(min_shell, env!("CARGO_PKG_VERSION")) {
            let msg = format!(
                "TikTok Lyte {min_shell}+ required by the current site build. Update the app."
            );
            return json!({ "state": "outdated", "message": msg });
        }
    }

    if epoch <= previous {
        return json!({ "state": "current", "message": "Already synced with the latest manifest." });
    }

    let mut patch = serde_json::Map::new();
    patch.insert("syncEpoch".into(), json!(epoch));
    settings_patch(app, patch);

    if manifest.purge_service_workers.unwrap_or(false) {
        reload_tabs(app);
    }
    if manifest.reload.unwrap_or(true) {
        reload_tabs(app);
    }

    let message = manifest
        .message
        .unwrap_or_else(|| format!("Synced TikTok build {epoch}."));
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
            let map = settings_map(&app);
            let enabled = get_bool(&map, "syncEnabled", false);
            let interval = get_u64(&map, "syncIntervalMinutes", 30).clamp(5, 24 * 60);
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
    let map = settings_map(&app);
    let feed = get_str(&map, "updateFeedUrl")
        .trim_end_matches('/')
        .to_string();
    if feed.is_empty() {
        return Ok(json!({ "state": "disabled", "message": "No update feed configured." }));
    }

    let yml_url = if feed.ends_with(".yml") || feed.ends_with(".yaml") {
        feed.clone()
    } else {
        format!("{feed}/latest.yml")
    };
    let text = http_client()
        .get(&yml_url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;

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
        return Ok(json!({ "state": "error", "message": "Could not parse latest.yml" }));
    }

    if semver_gt(&remote_version, env!("CARGO_PKG_VERSION")) {
        let result = json!({
            "state": "available",
            "version": remote_version,
            "current": env!("CARGO_PKG_VERSION"),
            "feedUrl": feed,
            "message": format!("Update to v{remote_version} available — download from the feed."),
        });
        let _ = app.emit("update-available", &result);
        Ok(result)
    } else {
        Ok(json!({
            "state": "latest",
            "version": remote_version,
            "current": env!("CARGO_PKG_VERSION"),
            "message": format!("Up to date (v{}).", env!("CARGO_PKG_VERSION")),
        }))
    }
}
