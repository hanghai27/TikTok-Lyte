use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

static SETTINGS_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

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
/// dropped so only known, validated configuration keys can be persisted.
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

/// Settings URLs reuse the downloader's strict validator (scheme, host, no
/// credentials, no control characters) plus a length cap.
fn is_safe_settings_url(raw: &str) -> bool {
    raw.len() <= 2048 && crate::downloader::is_safe_http_url(raw)
}

/// Validate optional custom download directory: empty uses OS default,
/// otherwise require an absolute path free of `..` and control characters.
pub fn validate_custom_download_dir(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 || trimmed.contains(['\0', '\r', '\n']) {
        return None;
    }
    let path = Path::new(trimmed);
    if !path.is_absolute()
        || path
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return None;
    }
    Some(path.to_path_buf())
}

/// Sanitize one patch entry; returns `None` when the value is unusable so the
/// caller can skip it instead of persisting garbage.
fn sanitize_value(key: &str, value: &Value) -> Option<Value> {
    match key {
        "zoom" => value.as_f64().map(|z| json!(z.clamp(25.0, 500.0))),
        "syncIntervalMinutes" => value.as_u64().map(|m| json!(m.clamp(5, 24 * 60))),
        "downloadDir" => {
            let raw = value.as_str()?.trim();
            if raw.is_empty() {
                Some(json!(""))
            } else {
                validate_custom_download_dir(raw).map(|clean| json!(clean.to_string_lossy()))
            }
        }
        "summonShortcut" => value
            .as_str()
            .map(|s| json!(s.trim().chars().take(512).collect::<String>())),
        "syncManifestUrl" | "updateFeedUrl" => {
            let raw = value.as_str()?.trim();
            if raw.is_empty() {
                Some(json!(""))
            } else if is_safe_settings_url(raw) {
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
    save_settings_to_path(&settings_path(app), map)
}

fn save_settings_to_path(path: &Path, map: &Map<String, Value>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(map).map_err(|e| e.to_string())?;
    let temp_name = format!(
        ".settings-{}-{}.tmp",
        std::process::id(),
        SETTINGS_TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let tmp = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .join(temp_name);
    if let Err(err) = std::fs::write(&tmp, text) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.to_string());
    }
    crate::downloader::replace_file_atomically(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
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

pub fn get_u64(state: &SettingsState, key: &str, default: u64) -> u64 {
    state
        .0
        .lock()
        .ok()
        .and_then(|m| m.get(key).and_then(|v| v.as_u64()))
        .unwrap_or(default)
}

pub fn get_str(state: &SettingsState, key: &str) -> String {
    state
        .0
        .lock()
        .ok()
        .and_then(|m| m.get(key).and_then(|v| v.as_str()).map(str::to_string))
        .unwrap_or_default()
}

pub fn init(app: &AppHandle) -> SettingsState {
    SettingsState(Mutex::new(load(app)))
}

fn merge_with_defaults(map: &Map<String, Value>) -> Value {
    let mut merged = defaults();
    for (k, v) in map {
        merged.insert(k.clone(), v.clone());
    }
    Value::Object(merged)
}

// ---- commands (invoked through the thin wrappers in lib.rs) ----------------

pub fn settings_get(state: tauri::State<SettingsState>) -> Value {
    let Ok(map) = state.0.lock() else {
        return Value::Object(defaults());
    };
    merge_with_defaults(&map)
}

pub fn settings_set(
    app: AppHandle,
    state: tauri::State<SettingsState>,
    patch: Value,
) -> Result<Value, String> {
    let patch_map = patch
        .as_object()
        .ok_or("settings_set expects an object patch")?;
    let mut map = state.0.lock().map_err(|_| "settings lock poisoned")?;
    let mut next = map.clone();
    for (k, v) in patch_map {
        if !WRITABLE_KEYS.contains(&k.as_str()) {
            continue;
        }
        if let Some(clean) = sanitize_value(k, v) {
            next.insert(k.clone(), clean);
        }
    }
    save_settings(&app, &next)?;
    let response = merge_with_defaults(&next);
    *map = next;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn settings_file_can_be_replaced_repeatedly() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tiktok-lyte-settings-{unique}"));
        let path = dir.join("settings.json");

        let first = json!({ "alwaysOnTop": false })
            .as_object()
            .cloned()
            .expect("settings object");
        let second = json!({ "alwaysOnTop": true })
            .as_object()
            .cloned()
            .expect("settings object");

        save_settings_to_path(&path, &first).expect("initial settings write");
        save_settings_to_path(&path, &second).expect("replace existing settings");

        let saved: Value = serde_json::from_slice(&std::fs::read(&path).expect("read settings"))
            .expect("parse settings");
        assert_eq!(saved["alwaysOnTop"], true);
        std::fs::remove_dir_all(dir).expect("remove test settings directory");
    }

    #[test]
    fn sanitize_value_rejects_relative_and_traversal_download_dirs() {
        assert_eq!(sanitize_value("downloadDir", &json!("")), Some(json!("")));
        assert_eq!(sanitize_value("downloadDir", &json!("relative/dir")), None);
        let abs = std::env::temp_dir();
        let abs_str = abs.to_string_lossy().into_owned();
        assert_eq!(
            sanitize_value("downloadDir", &json!(abs_str)),
            Some(json!(abs.to_string_lossy().into_owned()))
        );
        let traversal = abs.join("..").join("escape").to_string_lossy().into_owned();
        assert_eq!(sanitize_value("downloadDir", &json!(traversal)), None);
    }
}
