use serde_json::{json, Map, Value};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

/// In-memory settings store backed by `<app_config_dir>/settings.json`.
#[derive(Default)]
pub struct SettingsState(pub Mutex<Map<String, Value>>);

fn settings_path(app: &AppHandle) -> PathBuf {
    app.path()
        .app_config_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("settings.json")
}

fn defaults() -> Map<String, Value> {
    json!({
        "zoom": 0,
        "alwaysOnTop": false,
        "closeToTray": true,
        "keepAwake": true,
        "adblock": true,
        "downloadDir": "",
        "summonShortcut": "Control+Alt+T",
        "syncEnabled": false,
        "syncManifestUrl": "",
        "syncIntervalMinutes": 30,
        "syncEpoch": 0,
        "updateFeedUrl": "",
        "updateAuto": false
    })
    .as_object()
    .cloned()
    .unwrap_or_default()
}

fn load(app: &AppHandle) -> Map<String, Value> {
    let path = settings_path(app);
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(Value::Object(map)) = serde_json::from_str(&text) {
            let mut merged = defaults();
            for (k, v) in map {
                merged.insert(k, v);
            }
            return merged;
        }
    }
    defaults()
}

/// Keys the settings UI/IPC is allowed to write. Anything else in a patch is
/// dropped — the tiktok.com origin holds `settings_set`, so an unfiltered
/// patch would let a remote page plant arbitrary config (e.g. a hostile
/// `syncManifestUrl`/`updateFeedUrl` that sync.rs would later fetch).
const WRITABLE_KEYS: &[&str] = &[
    "zoom",
    "alwaysOnTop",
    "closeToTray",
    "keepAwake",
    "adblock",
    "downloadDir",
    "summonShortcut",
    "syncEnabled",
    "syncManifestUrl",
    "syncIntervalMinutes",
    "updateFeedUrl",
    "updateAuto",
];

const BOOL_KEYS: &[&str] = &[
    "alwaysOnTop",
    "closeToTray",
    "keepAwake",
    "adblock",
    "syncEnabled",
    "updateAuto",
];

fn is_safe_http_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.contains(['\r', '\n', '\0']) {
        return false;
    }
    match tauri::Url::parse(trimmed) {
        Ok(u) => {
            matches!(u.scheme(), "http" | "https")
                && u.host_str().is_some()
                && u.username().is_empty()
                && u.password().is_none()
        }
        Err(_) => false,
    }
}

/// Sanitize one patch entry; returns `None` when the value is unusable so the
/// caller can skip it instead of persisting garbage.
fn sanitize_value(key: &str, value: &Value) -> Option<Value> {
    match key {
        "zoom" => value
            .as_f64()
            .map(|z| json!(z.clamp(25.0, 500.0))),
        "syncIntervalMinutes" => value
            .as_u64()
            .map(|m| json!(m.clamp(5, 24 * 60))),
        "downloadDir" | "summonShortcut" => value
            .as_str()
            .map(|s| json!(s.trim().chars().take(512).collect::<String>())),
        "syncManifestUrl" | "updateFeedUrl" => {
            let raw = value.as_str()?.trim();
            if raw.is_empty() {
                Some(json!(""))
            } else if is_safe_http_url(raw) {
                Some(json!(raw))
            } else {
                None
            }
        }
        k if BOOL_KEYS.contains(&k) => value.as_bool().map(Value::from),
        _ => None,
    }
}

pub fn save_settings(app: &AppHandle, map: &Map<String, Value>) -> Result<(), String> {
    let path = settings_path(app);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&Value::Object(map.clone()))
        .map_err(|e| e.to_string())?;
    // Atomic write: serialize to a sibling temp file then rename over the
    // target so a crash mid-write cannot leave a truncated settings.json.
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

pub fn get_bool(state: &SettingsState, key: &str, default: bool) -> bool {
    state
        .0
        .lock()
        .ok()
        .and_then(|m| m.get(key).and_then(|v| v.as_bool()))
        .unwrap_or(default)
}

pub fn init(app: &AppHandle) -> SettingsState {
    SettingsState(Mutex::new(load(app)))
}

// ---- commands (invoked through the thin wrappers in lib.rs) ----------------

pub fn settings_get(state: tauri::State<SettingsState>) -> Value {
    let mut merged = defaults();
    if let Ok(map) = state.0.lock() {
        for (k, v) in map.iter() {
            merged.insert(k.clone(), v.clone());
        }
    }
    Value::Object(merged)
}

pub fn settings_set(
    app: AppHandle,
    state: tauri::State<SettingsState>,
    patch: Value,
) -> Result<Value, String> {
    let patch_map = patch
        .as_object()
        .ok_or("settings_set expects an object patch")?;
    {
        let mut map = state.0.lock().map_err(|_| "settings lock poisoned")?;
        for (k, v) in patch_map {
            if !WRITABLE_KEYS.contains(&k.as_str()) {
                continue;
            }
            if let Some(clean) = sanitize_value(k, v) {
                map.insert(k.clone(), clean);
            }
        }
        save_settings(&app, &map)?;
    }
    Ok(settings_get(state))
}
