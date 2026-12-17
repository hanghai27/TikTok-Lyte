#[cfg(windows)]
mod audio;
mod commands;
pub mod downloader;
mod error;
mod geometry;
pub mod settings;
pub mod sync;
mod tray;
#[cfg(windows)]
mod webview_sleep;

#[cfg(not(target_os = "linux"))]
use std::collections::HashMap;
#[cfg(windows)]
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "linux"))]
use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use std::sync::atomic::AtomicU32;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};

use tauri::{
    webview::NewWindowResponse, window::Color, AppHandle, Manager, Url, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

use geometry::{
    fit_window_to_work_area, fit_window_to_work_area_on_monitor, DEFAULT_INNER_SIZE,
    DOWNLOADER_MIN_HEIGHT, DOWNLOADER_MIN_WIDTH, DOWNLOADER_WINDOW_HEIGHT, DOWNLOADER_WINDOW_WIDTH,
    MIN_INNER_SIZE,
};

const MAIN_WINDOW_LABEL: &str = "main";
const DYNAMIC_WINDOW_PREFIX: &str = "window-";
const DOWNLOADER_WINDOW_LABEL: &str = "downloader";
const SETTINGS_WINDOW_LABEL: &str = "settings";
const INIT_JS: &str = include_str!("../../frontend/tiktok-tools.js");

/// WebView2 browser arguments for the main and auxiliary windows.
const DEFAULT_WEBVIEW_BROWSER_ARGS: &str = "\
--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,\
CalculateNativeWinOcclusion,Translate,BackForwardCache \
--disk-cache-size=67108864 \
--media-cache-size=33554432 \
--disable-direct-composition-video-overlays \
--no-first-run \
--autoplay-policy=no-user-gesture-required \
--disable-background-networking \
--disable-component-update \
--disable-domain-reliability \
--disable-sync \
--disable-default-apps \
--metrics-recording-only \
--no-pings";

static NEXT_WINDOW_SEQ: AtomicUsize = AtomicUsize::new(1);
#[cfg(windows)]
static POPUP_COUNTER: AtomicU32 = AtomicU32::new(0);
#[cfg(not(target_os = "linux"))]
static WATCHDOG_STARTED: AtomicBool = AtomicBool::new(false);
#[cfg(all(debug_assertions, not(target_os = "linux")))]
static PAUSE_RECHECK_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static WATCHDOG_WAKE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

#[cfg(not(target_os = "linux"))]
const HIDDEN_POLL: std::time::Duration = std::time::Duration::from_secs(5);
#[cfg(not(target_os = "linux"))]
const VISIBLE_POLL: std::time::Duration = std::time::Duration::from_millis(800);

#[cfg(not(target_os = "linux"))]
struct WatchdogGuard;
#[cfg(not(target_os = "linux"))]
impl Drop for WatchdogGuard {
    fn drop(&mut self) {
        WATCHDOG_STARTED.store(false, Ordering::Release);
    }
}

#[cfg(debug_assertions)]
macro_rules! diag {
    ($($arg:tt)*) => { eprintln!($($arg)*) };
}
#[cfg(not(debug_assertions))]
macro_rules! diag {
    ($($arg:tt)*) => {};
}

/// Interrupt the watchdog's wait so it re-evaluates window state immediately.
pub(crate) fn wake_watchdog() {
    let mut pending = WATCHDOG_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
    *pending = true;
    WATCHDOG_WAKE.1.notify_all();
}

#[cfg_attr(target_os = "linux", allow(dead_code))]
fn is_window_hidden_state(minimized: Option<bool>, visible: Option<bool>) -> bool {
    minimized.unwrap_or(false) || !visible.unwrap_or(false)
}

pub(crate) fn is_tiktok_app_window_label(label: &str) -> bool {
    label == MAIN_WINDOW_LABEL || label.starts_with(DYNAMIC_WINDOW_PREFIX)
}

fn dynamic_window_sort_key(label: &str) -> (u8, usize, &str) {
    if label == MAIN_WINDOW_LABEL {
        (0, 0, label)
    } else if let Some(seq) = label
        .strip_prefix(DYNAMIC_WINDOW_PREFIX)
        .and_then(|rest| rest.parse::<usize>().ok())
    {
        (1, seq, label)
    } else {
        (2, usize::MAX, label)
    }
}

pub(crate) fn tiktok_app_windows(app: &AppHandle) -> Vec<WebviewWindow> {
    let mut windows: Vec<WebviewWindow> = app
        .webview_windows()
        .into_values()
        .filter(|w| is_tiktok_app_window_label(w.label()))
        .collect();
    windows.sort_by(|a, b| {
        dynamic_window_sort_key(a.label()).cmp(&dynamic_window_sort_key(b.label()))
    });
    windows
}

pub(crate) fn active_tiktok_window(app: &AppHandle) -> Option<WebviewWindow> {
    let windows = tiktok_app_windows(app);
    windows
        .iter()
        .find(|w| w.is_focused().unwrap_or(false))
        .cloned()
        .or_else(|| app.get_webview_window(MAIN_WINDOW_LABEL))
        .or_else(|| windows.into_iter().next())
}

pub(crate) fn is_window_hidden_in_tray(window: &WebviewWindow) -> bool {
    is_window_hidden_state(window.is_minimized().ok(), window.is_visible().ok())
}

fn show_and_focus_window(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

pub(crate) fn hide_tiktok_window(window: &WebviewWindow) {
    let _ = window.eval("if (window.__onWindowHidden) window.__onWindowHidden();");
    let _ = window.hide();
    wake_watchdog();
}

pub(crate) fn reveal_window(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    fit_window_to_work_area(window);
    let _ = window.set_focus();
    #[cfg(target_os = "linux")]
    let _ = window.eval("if (window.__resumeIfNeeded) window.__resumeIfNeeded();");
}

#[cfg_attr(not(test), allow(dead_code))]
fn should_open_new_window_on_relaunch(hidden_count: usize) -> bool {
    hidden_count == 0
}

pub(crate) fn show_all_windows(app: &AppHandle) {
    let windows = tiktok_app_windows(app);
    if windows.is_empty() {
        let _ = create_new_window(app);
        return;
    }
    for window in &windows {
        reveal_window(window);
    }
    wake_watchdog();
}

pub(crate) fn restore_hidden_windows_or_open_new(app: &AppHandle) {
    let windows = tiktok_app_windows(app);
    let hidden_windows: Vec<WebviewWindow> = windows
        .into_iter()
        .filter(is_window_hidden_in_tray)
        .collect();

    if should_open_new_window_on_relaunch(hidden_windows.len()) {
        let _ = create_new_window(app);
    } else {
        for window in &hidden_windows {
            reveal_window(window);
        }
        wake_watchdog();
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn dmabuf_disable_reason(
    dmabuf_override: Option<&std::ffi::OsStr>,
    is_wsl: bool,
    is_nvidia: bool,
    has_render_node: bool,
    using_x11: bool,
    x11_has_dri3: bool,
) -> Option<&'static str> {
    if !cfg!(target_os = "linux") || dmabuf_override.is_some() {
        return None;
    }
    if is_wsl {
        return Some("wslg");
    }
    if is_nvidia {
        return Some("nvidia");
    }
    if !has_render_node {
        return Some("no-render-node");
    }
    if using_x11 && !x11_has_dri3 {
        return Some("x11-no-dri3");
    }
    None
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn should_demote_nvdec_plugins(
    gst_rank_override: Option<&std::ffi::OsStr>,
    dmabuf_disabled: bool,
) -> bool {
    cfg!(target_os = "linux") && dmabuf_disabled && gst_rank_override.is_none()
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn recommended_skia_cpu_threads(available_cpus: usize) -> usize {
    if available_cpus < 4 {
        available_cpus.max(1)
    } else {
        (available_cpus / 2).clamp(4, 8)
    }
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn should_configure_cpu_fallback_tuning(
    dmabuf_disabled: bool,
    env_override: Option<&std::ffi::OsStr>,
) -> bool {
    cfg!(target_os = "linux") && dmabuf_disabled && env_override.is_none()
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn should_default_x11_backend(
    gdk_backend: Option<&std::ffi::OsStr>,
    wayland_display: Option<&std::ffi::OsStr>,
    x11_display: Option<&std::ffi::OsStr>,
) -> bool {
    cfg!(target_os = "linux")
        && gdk_backend.is_none()
        && wayland_display.is_some_and(|v| !v.is_empty())
        && x11_display.is_some_and(|v| !v.is_empty())
}

#[cfg(target_os = "linux")]
fn is_wsl_runtime() -> bool {
    if std::env::var_os("WSL_DISTRO_NAME").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WSL_INTEROP").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WSL2_GUI_APPS_ENABLED").is_some_and(|v| !v.is_empty())
    {
        return true;
    }
    fs::read_to_string("/proc/sys/kernel/osrelease")
        .map(|s| {
            let lower = s.to_ascii_lowercase();
            lower.contains("microsoft") || lower.contains("wsl")
        })
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn has_drm_render_node_in_dir(dir: &Path) -> bool {
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with("renderD"))
        })
}

#[cfg(target_os = "linux")]
fn is_nvidia_gpu() -> bool {
    Path::new("/proc/driver/nvidia/version").exists() || Path::new("/sys/module/nvidia").exists()
}

#[cfg(target_os = "linux")]
fn x11_supports_dri3() -> bool {
    let Ok(xlib) = x11_dl::xlib::Xlib::open() else {
        return false;
    };
    unsafe {
        let display = (xlib.XOpenDisplay)(std::ptr::null());
        if display.is_null() {
            return false;
        }
        let mut major = 0;
        let mut event = 0;
        let mut error = 0;
        let ok = (xlib.XQueryExtension)(
            display,
            c"DRI3".as_ptr(),
            &mut major,
            &mut event,
            &mut error,
        ) != 0;
        (xlib.XCloseDisplay)(display);
        ok
    }
}

#[cfg(target_os = "linux")]
static LINUX_DMABUF_REASON: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();

/// Configure Linux graphics and GStreamer environment fallbacks before GTK/WebKitGTK starts.
pub fn configure_linux_runtime_env() {
    if should_default_x11_backend(
        std::env::var_os("GDK_BACKEND").as_deref(),
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("DISPLAY").as_deref(),
    ) {
        std::env::set_var("GDK_BACKEND", "x11");
    }

    #[cfg(target_os = "linux")]
    {
        let dmabuf_override = std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER");
        let reason = if dmabuf_override.is_some() {
            "user-override"
        } else {
            let is_wsl = is_wsl_runtime();
            let is_nvidia = is_nvidia_gpu();
            let has_render_node = has_drm_render_node_in_dir(Path::new("/dev/dri"));
            let using_x11 = !geometry::is_wayland_session();
            let x11_has_dri3 = if using_x11 && !is_wsl && !is_nvidia && has_render_node {
                x11_supports_dri3()
            } else {
                false
            };
            if let Some(disable_reason) = dmabuf_disable_reason(
                dmabuf_override.as_deref(),
                is_wsl,
                is_nvidia,
                has_render_node,
                using_x11,
                x11_has_dri3,
            ) {
                std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
                disable_reason
            } else {
                "enabled"
            }
        };
        let _ = LINUX_DMABUF_REASON.set(reason);
    }

    let dmabuf_disabled = std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER")
        .is_some_and(|v| v == std::ffi::OsStr::new("1"));
    if should_demote_nvdec_plugins(
        std::env::var_os("GST_PLUGIN_FEATURE_RANK").as_deref(),
        dmabuf_disabled,
    ) {
        std::env::set_var(
            "GST_PLUGIN_FEATURE_RANK",
            "nvh264dec:NONE,nvh265dec:NONE,nvvp8dec:NONE,nvvp9dec:NONE,nvav1dec:NONE",
        );
    }
    if should_configure_cpu_fallback_tuning(
        dmabuf_disabled,
        std::env::var_os("WEBKIT_SKIA_CPU_PAINTING_THREADS").as_deref(),
    ) {
        let cpus = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        std::env::set_var(
            "WEBKIT_SKIA_CPU_PAINTING_THREADS",
            recommended_skia_cpu_threads(cpus).to_string(),
        );
    }
    if should_configure_cpu_fallback_tuning(
        dmabuf_disabled,
        std::env::var_os("WEBKIT_FORCE_VBLANK_TIMER").as_deref(),
    ) {
        std::env::set_var("WEBKIT_FORCE_VBLANK_TIMER", "1");
    }
    if std::env::var_os("WEBKIT_GST_ALLOW_PLAYBACK_OF_INVISIBLE_VIDEOS").is_none() {
        std::env::set_var("WEBKIT_GST_ALLOW_PLAYBACK_OF_INVISIBLE_VIDEOS", "0");
    }
}

#[cfg(not(target_os = "linux"))]
const PAUSE_JS: &str = r#"(function(){
    if (window.__onWindowHidden) window.__onWindowHidden();
    return window.__tiktoklytePauseReport ? window.__tiktoklytePauseReport() : 'no-report';
})()"#;

#[cfg(all(debug_assertions, not(target_os = "linux")))]
const REPORT_JS: &str = r#"(function(){
    var _pickVideo = function() {
        var v = (window.__tiktoklyteActiveVideo && window.__tiktoklyteActiveVideo()) || null;
        if (!v) {
            var vs = document.querySelectorAll('video');
            for (var i = 0; i < vs.length; i++) { if (!vs[i].paused) { v = vs[i]; break; } }
            v = v || vs[0] || null;
        }
        return v;
    };
    return JSON.stringify({
        url: location.href,
        title: document.title,
        ready: document.readyState,
        hasPause: typeof window.__onWindowHidden,
        hasResume: typeof window.__resumeIfNeeded,
        hasReport: typeof window.__tiktoklytePauseReport,
        hasToast: typeof window.showToast,
        hasAutoScroll: typeof window.toggleAutoScroll,
        hasDarkCss: !!document.getElementById('TikTok-Lyte-dark-canvas'),
        media: document.querySelectorAll('video, audio').length,
        mediaMuted: (function(){ var v = _pickVideo(); return v ? v.muted : null; })(),
        mediaVolume: (function(){ var v = _pickVideo(); return v ? v.volume : null; })(),
        mediaPaused: (function(){ var v = _pickVideo(); return v ? v.paused : null; })()
    });
})()"#;

#[cfg(windows)]
static SLEEPING_WINDOWS: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[cfg(windows)]
fn set_page_sleep(w: &WebviewWindow, sleeping: bool) {
    let label = w.label().to_string();
    let changed = {
        let mut set = SLEEPING_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        if sleeping {
            if set.iter().any(|l| l == &label) {
                false
            } else {
                set.push(label.clone());
                true
            }
        } else {
            let before = set.len();
            set.retain(|l| l != &label);
            set.len() != before
        }
    };
    if !changed {
        return;
    }
    let result = w.with_webview(move |webview| webview_sleep::set_sleeping(&webview, sleeping));
    if result.is_err() {
        let mut set = SLEEPING_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
        if sleeping {
            set.retain(|l| l != &label);
        } else if !set.iter().any(|l| l == &label) {
            set.push(label);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn pause_media_for_hidden(w: &WebviewWindow) {
    #[cfg(windows)]
    let w_sleep = w.clone();
    let _ = w.eval_with_callback(PAUSE_JS, move |_report| {
        diag!("[TikTok-Lyte] Watchdog pause report: {}", _report);
        #[cfg(windows)]
        {
            let w_thread = w_sleep.clone();
            std::thread::spawn(move || {
                // Let JS finish releasing detached/offscreen media buffers before suspending.
                std::thread::sleep(std::time::Duration::from_millis(300));
                if is_window_hidden_in_tray(&w_thread) {
                    set_page_sleep(&w_thread, true);
                    let all_hidden = tiktok_app_windows(w_thread.app_handle())
                        .iter()
                        .all(is_window_hidden_in_tray);
                    if all_hidden {
                        webview_sleep::trim_process_tree_working_set();
                        std::thread::sleep(std::time::Duration::from_millis(2200));
                        if is_window_hidden_in_tray(&w_thread)
                            && tiktok_app_windows(w_thread.app_handle())
                                .iter()
                                .all(is_window_hidden_in_tray)
                        {
                            webview_sleep::trim_process_tree_working_set();
                        }
                    }
                }
            });
        }
    });
    #[cfg(debug_assertions)]
    if !PAUSE_RECHECK_IN_FLIGHT.swap(true, Ordering::Relaxed) {
        let w2 = w.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(2500));
            let _ = w2.eval_with_callback(REPORT_JS, |report| {
                diag!("[TikTok-Lyte] Watchdog recheck: {}", report);
            });
            PAUSE_RECHECK_IN_FLIGHT.store(false, Ordering::Relaxed);
        });
    }
    #[cfg(windows)]
    {
        let all_hidden = tiktok_app_windows(w.app_handle())
            .iter()
            .all(is_window_hidden_in_tray);
        if all_hidden && audio::sync(audio::Mode::Hidden) {
            diag!("[TikTok-Lyte] Watchdog: audio sessions muted");
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn resume_media_for_visible(w: &WebviewWindow) {
    #[cfg(windows)]
    set_page_sleep(w, false);
    let _ = w.eval("if (window.__resumeIfNeeded) window.__resumeIfNeeded();");
    #[cfg(debug_assertions)]
    let _ = w.eval_with_callback(REPORT_JS, |report| {
        diag!("[TikTok-Lyte] Watchdog visible report: {}", report);
    });
    #[cfg(windows)]
    if audio::sync(audio::Mode::Visible) {
        diag!("[TikTok-Lyte] Watchdog: audio sessions unmuted");
    }
}

fn parse_hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn parse_rgb_triplet(inner: &str) -> Option<Color> {
    let mut parts = inner.split(',').map(|s| s.trim().parse::<u8>().ok());
    Some(Color(parts.next()??, parts.next()??, parts.next()??, 255))
}

fn parse_css_color_to_native(value: &str) -> Option<Color> {
    let v = value.trim();
    if v.is_empty() || v.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if let Some(hex) = v.strip_prefix('#') {
        let bytes = hex.as_bytes();
        return match bytes.len() {
            3 => {
                let r = parse_hex_nibble(bytes[0])?;
                let g = parse_hex_nibble(bytes[1])?;
                let b = parse_hex_nibble(bytes[2])?;
                Some(Color((r << 4) | r, (g << 4) | g, (b << 4) | b, 255))
            }
            6 => Some(Color(
                u8::from_str_radix(&hex[0..2], 16).ok()?,
                u8::from_str_radix(&hex[2..4], 16).ok()?,
                u8::from_str_radix(&hex[4..6], 16).ok()?,
                255,
            )),
            _ => None,
        };
    }
    if v.get(..3).is_some_and(|p| p.eq_ignore_ascii_case("rgb")) {
        if let (Some(open), Some(close)) = (v.find('('), v.rfind(')')) {
            if open < close {
                return parse_rgb_triplet(&v[open + 1..close]);
            }
        }
    }
    if v.bytes().all(|b| b.is_ascii_digit() || b == b',') {
        let mut parts = v.split(',').map(|s| s.parse::<u8>().ok());
        let color = Color(parts.next()??, parts.next()??, parts.next()??, 255);
        if parts.next().is_none() {
            return Some(color);
        }
    }
    None
}

fn apply_page_theme_background(window: &WebviewWindow, css_rgb: &str) {
    if let Some(color) = parse_css_color_to_native(css_rgb) {
        if window.set_background_color(Some(color)).is_ok() {
            diag!(
                "[TikTok-Lyte] Native background synced to page theme: #{:02x}{:02x}{:02x}",
                color.0,
                color.1,
                color.2
            );
        }
    }
}

fn is_tiktok_host(url: &Url) -> bool {
    match url.host_str() {
        Some(h) => {
            let lower = h.to_ascii_lowercase();
            lower == "tiktok.com" || lower.ends_with(".tiktok.com")
        }
        None => false,
    }
}

fn is_allowed_in_page_navigation(url: &Url) -> bool {
    if matches!(url.scheme(), "about" | "blob" | "data") {
        return true;
    }
    if url.scheme() != "http" && url.scheme() != "https" {
        return false;
    }
    if url.host_str().map(is_local_host).unwrap_or(false) || is_tiktok_host(url) {
        return true;
    }
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    if host == "accounts.google.com" && url.path().starts_with("/gsi/") {
        return true;
    }
    matches!(
        host.as_str(),
        "appleid.apple.com"
            | "appleid.cdn-apple.com"
            | "recaptcha.net"
            | "www.recaptcha.net"
            | "challenges.cloudflare.com"
    ) || host.ends_with(".recaptcha.net")
        || host.ends_with(".arkoselabs.com")
        || host.ends_with(".funcaptcha.com")
}

#[cfg(not(target_os = "linux"))]
fn ensure_watchdog_started(app: AppHandle) {
    if !WATCHDOG_STARTED.swap(true, Ordering::Relaxed)
        && std::thread::Builder::new()
            .name("watchdog".to_string())
            .spawn(move || watch_app_windows(app))
            .is_err()
    {
        WATCHDOG_STARTED.store(false, Ordering::Release);
    }
}

#[cfg(not(target_os = "linux"))]
fn watch_app_windows(app: AppHandle) {
    let _guard = WatchdogGuard;

    #[cfg(windows)]
    let mut _audio_keepalive = audio::register_app_sessions();
    #[cfg(windows)]
    let mut last_endpoints = audio::active_render_endpoint_ids();

    let mut last_hidden_by_label: HashMap<String, bool> = HashMap::new();
    for win in tiktok_app_windows(&app) {
        let hidden = is_window_hidden_state(win.is_minimized().ok(), win.is_visible().ok());
        last_hidden_by_label.insert(win.label().to_string(), hidden);
    }
    let mut last_all_hidden = last_hidden_by_label.values().all(|&h| h);
    #[cfg(windows)]
    let mut last_foreground_labels: HashSet<String> = HashSet::new();
    #[cfg(windows)]
    let mut audio_synced: Option<(bool, std::time::Instant)> = None;
    #[cfg(windows)]
    let mut last_endpoint_check = std::time::Instant::now();
    #[cfg(windows)]
    const STARTUP_AUDIO_RECONCILE: std::time::Duration = std::time::Duration::from_secs(2);
    #[cfg(windows)]
    const VISIBLE_AUDIO_RECONCILE: std::time::Duration = std::time::Duration::from_secs(15);
    #[cfg(windows)]
    const VISIBLE_ENDPOINT_POLL: std::time::Duration = std::time::Duration::from_secs(5);
    #[cfg(windows)]
    const HIDDEN_ENDPOINT_POLL: std::time::Duration = std::time::Duration::from_secs(15);
    let mut startup_ticks = 0u32;
    let mut startup_reported = false;

    loop {
        let poll = if last_all_hidden {
            HIDDEN_POLL
        } else {
            VISIBLE_POLL
        };
        let pending_guard = WATCHDOG_WAKE.0.lock().unwrap_or_else(|e| e.into_inner());
        let (mut pending_guard, _timeout) = WATCHDOG_WAKE
            .1
            .wait_timeout_while(pending_guard, poll, |flag| !*flag)
            .unwrap_or_else(|e| e.into_inner());
        *pending_guard = false;
        drop(pending_guard);

        let windows = tiktok_app_windows(&app);
        if windows.is_empty() {
            break;
        }

        let mut current_hidden_by_label: HashMap<String, bool> =
            HashMap::with_capacity(windows.len());
        let mut all_hidden = true;
        #[cfg(windows)]
        let mut current_foreground_labels: HashSet<String> = HashSet::new();
        #[cfg(windows)]
        let mut any_foreground = false;
        #[cfg(windows)]
        let mut foreground_gained = false;

        for win in &windows {
            let label = win.label().to_string();
            let hidden = is_window_hidden_state(win.is_minimized().ok(), win.is_visible().ok());
            if !hidden {
                all_hidden = false;
            }
            let was_hidden = last_hidden_by_label.get(&label).copied().unwrap_or(false);
            if hidden && !was_hidden {
                diag!(
                    "[TikTok-Lyte] Watchdog: window '{}' hidden -> pausing media",
                    label
                );
                pause_media_for_hidden(win);
            } else if !hidden && was_hidden {
                diag!(
                    "[TikTok-Lyte] Watchdog: window '{}' visible -> resuming media",
                    label
                );
                resume_media_for_visible(win);
            }

            #[cfg(windows)]
            {
                let in_foreground = !hidden && win.is_focused().unwrap_or(false);
                if in_foreground {
                    any_foreground = true;
                    current_foreground_labels.insert(label.clone());
                    if !last_foreground_labels.contains(&label) {
                        foreground_gained = true;
                        let _ = win.eval(
                            "if (window.__tiktoklyteEnsureForegroundAudio) \
                             window.__tiktoklyteEnsureForegroundAudio();",
                        );
                    }
                }
            }

            current_hidden_by_label.insert(label, hidden);
        }

        #[cfg(windows)]
        {
            let endpoint_poll = if all_hidden {
                HIDDEN_ENDPOINT_POLL
            } else {
                VISIBLE_ENDPOINT_POLL
            };
            if last_endpoint_check.elapsed() >= endpoint_poll {
                let endpoints = audio::active_render_endpoint_ids();
                if endpoints != last_endpoints {
                    _audio_keepalive = audio::register_app_sessions_with_mute(all_hidden);
                    last_endpoints = endpoints;
                }
                last_endpoint_check = std::time::Instant::now();
            }
            let interval = if all_hidden {
                HIDDEN_POLL
            } else if startup_ticks < 20 {
                STARTUP_AUDIO_RECONCILE
            } else {
                VISIBLE_AUDIO_RECONCILE
            };
            let due = match audio_synced {
                Some((was_hidden, at)) => was_hidden != all_hidden || at.elapsed() >= interval,
                None => true,
            };
            if due {
                let mode = if all_hidden {
                    audio::Mode::Hidden
                } else {
                    audio::Mode::Visible
                };
                audio::sync(mode);
                audio_synced = Some((all_hidden, std::time::Instant::now()));
            }
            if any_foreground
                && (foreground_gained || due)
                && audio::ensure_foreground_audio_ready()
            {
                diag!("[TikTok-Lyte] Watchdog: foreground audio session unmuted");
            }
            last_foreground_labels = current_foreground_labels;
        }

        last_hidden_by_label = current_hidden_by_label;
        last_all_hidden = all_hidden;

        if !startup_reported {
            if all_hidden {
                startup_reported = true;
            } else {
                startup_ticks += 1;
                #[cfg(debug_assertions)]
                if startup_ticks >= 25 {
                    startup_reported = true;
                    if let Some(first_visible) = windows.iter().find(|w| {
                        !is_window_hidden_state(w.is_minimized().ok(), w.is_visible().ok())
                    }) {
                        let _ = first_visible.eval_with_callback(REPORT_JS, |report| {
                            diag!("[TikTok-Lyte] Watchdog startup report: {}", report);
                        });
                    }
                    #[cfg(windows)]
                    audio::report_audio_state();
                }
                #[cfg(not(debug_assertions))]
                if startup_ticks >= 25 {
                    startup_reported = true;
                }
            }
        }
    }
}

fn sync_cached_window_title(
    window: &WebviewWindow,
    username_cache: &Mutex<Option<String>>,
    title_guard: &Mutex<String>,
) {
    let cached = username_cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    let desired = cached.map_or_else(
        || "TikTok-Lyte".to_string(),
        |u| format!("TikTok-Lyte (@{u})"),
    );
    let mut last = title_guard.lock().unwrap_or_else(|e| e.into_inner());
    if *last != desired && window.set_title(&desired).is_ok() {
        *last = desired;
    }
}

fn handle_main_document_title_changed(
    window: &WebviewWindow,
    page_title: &str,
    username_cache: &Mutex<Option<String>>,
    title_guard: &Mutex<String>,
) {
    if let Some(rgb) = page_title.strip_prefix("TTNOWBG:") {
        apply_page_theme_background(window, rgb);
        sync_cached_window_title(window, username_cache, title_guard);
        return;
    }

    if page_title.contains("LOGGED_IN") || page_title.starts_with("tiktoklyte:") {
        let user = page_title
            .trim_start_matches("tiktoklyte:")
            .trim_start_matches("tiktoklyte_LOGGED_IN")
            .trim()
            .to_string();
        let is_pure_numeric = !user.is_empty() && user.chars().all(|c| c.is_ascii_digit());
        if !user.is_empty() && !is_pure_numeric {
            *username_cache.lock().unwrap_or_else(|e| e.into_inner()) = Some(user);
        }

        let app = window.app_handle();
        let popup_labels: Vec<String> = app
            .webview_windows()
            .keys()
            .filter(|label| label.starts_with("popup-"))
            .cloned()
            .collect();
        let mut closed_any = false;
        for label in popup_labels {
            if let Some(popup_win) = app.get_webview_window(&label) {
                diag!(
                    "[TikTok-Lyte] Logged-in detected. Closing popup window '{}' immediately.",
                    label
                );
                let _ = popup_win.close();
                closed_any = true;
            }
        }
        if closed_any {
            let _ = window.eval("window.location.reload();");
        }
        sync_cached_window_title(window, username_cache, title_guard);
    } else if !page_title.starts_with("tiktoklyte:")
        && !page_title.starts_with("tiktoklyte_LOGGED_IN")
    {
        let has_cached = username_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        if has_cached {
            sync_cached_window_title(window, username_cache, title_guard);
        } else {
            let _ = window.eval(TITLE_JS);
        }
    }
}

fn is_auth_provider_url(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("");
    let path = url.path();
    let is_oauth_provider_host = host == "accounts.google.com"
        || host.ends_with(".google.com")
        || host == "google.com"
        || host == "appleid.apple.com"
        || host.ends_with(".apple.com")
        || host == "facebook.com"
        || host.ends_with(".facebook.com")
        || host == "twitter.com"
        || host.ends_with(".twitter.com")
        || host == "x.com"
        || host.ends_with(".x.com")
        || host == "microsoft.com"
        || host.ends_with(".microsoft.com")
        || host == "live.com"
        || host.ends_with(".live.com")
        || host == "login.microsoftonline.com"
        || host.ends_with(".login.microsoftonline.com");
    let is_login_path = path.contains("login")
        || path.contains("auth")
        || path.contains("sso")
        || path.contains("passport");
    url.as_str() == "about:blank"
        || is_oauth_provider_host
        || (is_tiktok_host(url) && is_login_path)
}

#[cfg(windows)]
fn create_oauth_popup(
    app_handle: &AppHandle,
    opener_label: String,
    url: &Url,
    features: tauri::webview::NewWindowFeatures,
) -> NewWindowResponse<tauri::Wry> {
    let label = format!("popup-{}", POPUP_COUNTER.fetch_add(1, Ordering::Relaxed));
    diag!("[TikTok-Lyte] Intercepted OAuth login window: {}", url);

    let (w, h) = features
        .size()
        .map(|s| (s.width, s.height))
        .unwrap_or((540.0, 700.0));
    let env = features.opener().environment.clone();
    let app_close = app_handle.clone();
    let label_close = label.clone();
    let flag_nav = Arc::new(AtomicBool::new(false));

    let builder = WebviewWindowBuilder::new(app_handle, label, WebviewUrl::External(url.clone()))
        .title("TikTok-Lyte — Đăng nhập")
        .inner_size(w.max(500.0), h.max(600.0))
        .center()
        .background_color(Color(13, 14, 21, 255))
        .initialization_script(POPUP_INIT_JS)
        .on_navigation(move |nav_url| {
            let nav_path = nav_url.path();
            let is_tiktok_nav = is_tiktok_host(nav_url);
            let is_login_selection = nav_path == "/login" || nav_path == "/login/";

            if is_tiktok_nav && !is_login_selection && !flag_nav.load(Ordering::Relaxed) {
                flag_nav.store(true, Ordering::Relaxed);
                let app = app_close.clone();
                let label = label_close.clone();
                let target_opener = opener_label.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                    if let Some(popup) = app.get_webview_window(&label) {
                        let _ = popup.close();
                    }
                    if let Some(target) = app
                        .get_webview_window(&target_opener)
                        .or_else(|| active_tiktok_window(&app))
                    {
                        let _ = target.show();
                        let _ = target.set_focus();
                        let _ = target.eval("window.location.reload();");
                    }
                });
            }
            true
        })
        .with_environment(env);

    match builder.build() {
        Ok(popup) => NewWindowResponse::Create { window: popup },
        Err(_) => NewWindowResponse::Allow,
    }
}

#[cfg(target_os = "linux")]
fn apply_linux_webview_tuning(window: &WebviewWindow) {
    use webkit2gtk::{
        CacheModel, HardwareAccelerationPolicy, SettingsExt, WebContextExt, WebViewExt,
    };
    let _ = window.with_webview(move |platform_webview| {
        let wv = platform_webview.inner();
        if let Some(settings) = wv.settings() {
            settings.set_enable_smooth_scrolling(true);
            settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Always);
        }
        if let Some(ctx) = wv.context() {
            if ctx.cache_model() != CacheModel::WebBrowser {
                ctx.set_cache_model(CacheModel::WebBrowser);
            }
        }
    });
}

fn spawn_work_area_fit_task(window: WebviewWindow) {
    let label = window.label().to_string();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        for _ in 0..120 {
            if window.app_handle().get_webview_window(&label).is_none() {
                return;
            }
            if window.is_visible().unwrap_or(false) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        fit_window_to_work_area(&window);
    });
}

fn next_dynamic_window_label(app: &AppHandle) -> String {
    loop {
        let seq = NEXT_WINDOW_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = format!("{DYNAMIC_WINDOW_PREFIX}{seq}");
        if app.get_webview_window(&candidate).is_none() {
            return candidate;
        }
    }
}

fn build_tiktok_window(
    app: &AppHandle,
    label: &str,
    start_minimized: bool,
) -> Result<WebviewWindow, String> {
    let username_cache = Arc::new(Mutex::new(None));
    let last_applied_title = Arc::new(Mutex::new(String::from("TikTok-Lyte")));
    #[cfg(windows)]
    let app_handle = app.clone();
    #[cfg(windows)]
    let opener_label = label.to_string();

    let start_visible_now = !start_minimized && cfg!(target_os = "linux");

    let window = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title("TikTok-Lyte")
        .inner_size(DEFAULT_INNER_SIZE.0, DEFAULT_INNER_SIZE.1)
        .min_inner_size(MIN_INNER_SIZE.0, MIN_INNER_SIZE.1)
        .shadow(false)
        .center()
        .visible(!start_minimized || start_visible_now)
        .background_color(Color(13, 14, 21, 255))
        .additional_browser_args(DEFAULT_WEBVIEW_BROWSER_ARGS)
        .on_navigation(move |url| {
            if is_allowed_in_page_navigation(url) {
                return true;
            }
            diag!(
                "[TikTok-Lyte] External link intercepted ({}), opening in OS default browser...",
                url
            );
            let _ = commands::auth::open_safe_url_internal(url.as_str());
            false
        })
        .on_document_title_changed(move |window, page_title| {
            handle_main_document_title_changed(
                &window,
                &page_title,
                &username_cache,
                &last_applied_title,
            );
        })
        .initialization_script(INIT_JS)
        .initialization_script(include_str!("../inject.js"))
        .on_new_window(move |url, _features| {
            if is_auth_provider_url(&url) {
                #[cfg(windows)]
                {
                    create_oauth_popup(&app_handle, opener_label.clone(), &url, _features)
                }
                #[cfg(not(windows))]
                {
                    diag!(
                        "[TikTok-Lyte] Allowing native related-view OAuth popup: {}",
                        url
                    );
                    NewWindowResponse::Allow
                }
            } else if !is_tiktok_host(&url) {
                diag!(
                    "[TikTok-Lyte] External hyperlink in new window ({}), launching OS browser...",
                    url
                );
                let _ = commands::auth::open_safe_url_internal(url.as_str());
                NewWindowResponse::Deny
            } else {
                NewWindowResponse::Allow
            }
        })
        .build()
        .map_err(|e| format!("Failed to build TikTok-Lyte window '{label}': {e}"))?;

    #[cfg(target_os = "linux")]
    apply_linux_webview_tuning(&window);

    let (zoom, always_on_top) = read_window_prefs(app);
    let _ = window.set_zoom(zoom / 100.0);
    let _ = window.set_always_on_top(always_on_top);

    spawn_work_area_fit_task(window.clone());

    #[cfg(not(target_os = "linux"))]
    ensure_watchdog_started(app.clone());
    wake_watchdog();

    Ok(window)
}

pub(crate) fn create_new_window(app: &AppHandle) -> Result<WebviewWindow, String> {
    let label = next_dynamic_window_label(app);
    let window = build_tiktok_window(app, &label, false)?;
    reveal_window(&window);
    wake_watchdog();
    Ok(window)
}

fn launch_main_window(app: &AppHandle, start_minimized: bool) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW_LABEL) {
        if !start_minimized {
            reveal_window(&window);
            wake_watchdog();
        }
        return Ok(());
    }
    build_tiktok_window(app, MAIN_WINDOW_LABEL, start_minimized)?;
    Ok(())
}

// ── Downloader IPC & Auxiliary Windows ──────────────────────────────────────

#[tauri::command]
fn open_downloads_folder(app: AppHandle) -> Result<(), String> {
    downloader::open_downloads_folder(&app)
}

fn downloader_profile_path(app_local_data_dir: &Path) -> PathBuf {
    app_local_data_dir.join("downloader-profile")
}

fn ensure_profile_directory(app: &AppHandle, subdir: &str) -> Result<PathBuf, String> {
    let base = app
        .path()
        .app_local_data_dir()
        .map_err(|e| format!("Failed to resolve local app data directory: {e}"))?;
    let dir = if subdir == "downloader-profile" {
        downloader_profile_path(&base)
    } else {
        base.join(subdir)
    };
    fs::create_dir_all(&dir).map_err(|e| {
        format!(
            "Failed to create WebView profile directory '{}': {e}",
            dir.display()
        )
    })?;
    Ok(dir)
}

#[allow(clippy::too_many_arguments)]
fn build_auxiliary_window(
    app: &AppHandle,
    label: &str,
    entry_html: &str,
    title: &str,
    profile_subdir: &str,
    width: f64,
    height: f64,
    min_width: f64,
    min_height: f64,
    bg: Color,
) -> Result<(WebviewWindow, bool), String> {
    let profile_dir = ensure_profile_directory(app, profile_subdir)?;
    let visible_now = cfg!(target_os = "linux");
    WebviewWindowBuilder::new(app, label, WebviewUrl::App(entry_html.into()))
        .title(title)
        .inner_size(width, height)
        .min_inner_size(min_width, min_height)
        .resizable(true)
        .center()
        .visible(visible_now)
        .background_color(bg)
        .data_directory(profile_dir)
        .additional_browser_args(DEFAULT_WEBVIEW_BROWSER_ARGS)
        .build()
        .map_err(|e| format!("Failed to build {title} window: {e}"))?;

    let Some(win) = app.get_webview_window(label) else {
        return Err(format!(
            "{title} window failed to initialize (missing after build)."
        ));
    };
    #[cfg(windows)]
    win.hwnd()
        .map_err(|e| format!("{title} window has no native HWND after build: {e}"))?;
    Ok((win, visible_now))
}

pub(crate) fn open_downloader_window_internal(
    app: &AppHandle,
    url: Option<String>,
    payload_json: Option<String>,
    item_index: Option<usize>,
    item_hint: Option<String>,
    theme: Option<String>,
) -> Result<(), String> {
    let clean_url = url.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let clean_payload = payload_json
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let clean_hint = item_hint
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let clean_theme = theme
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if clean_url.is_some()
        || clean_payload.is_some()
        || item_index.is_some()
        || clean_hint.is_some()
        || clean_theme.is_some()
    {
        app.state::<downloader::DownloaderProbeState>()
            .set_pending_open(Some(downloader::PendingDownloadOpen {
                url: clean_url.unwrap_or_default(),
                payload_json: clean_payload,
                item_index,
                item_hint: clean_hint,
                theme: clean_theme,
            }));
    }

    let main_monitor = active_tiktok_window(app).and_then(|m| m.current_monitor().ok().flatten());

    if let Some(window) = app.get_webview_window(DOWNLOADER_WINDOW_LABEL) {
        let hidden_or_min =
            !window.is_visible().unwrap_or(true) || window.is_minimized().unwrap_or(false);
        let _ = window.unminimize();
        if hidden_or_min {
            fit_window_to_work_area_on_monitor(
                &window,
                main_monitor,
                DOWNLOADER_WINDOW_WIDTH,
                DOWNLOADER_WINDOW_HEIGHT,
                DOWNLOADER_MIN_WIDTH,
                DOWNLOADER_MIN_HEIGHT,
            );
        }
        show_and_focus_window(&window);
        let _ = window.eval(
            "if (window.__tiktoklyteLoadDownloaderContext) \
             window.__tiktoklyteLoadDownloaderContext();",
        );
        return Ok(());
    }

    let (dl_win, visible_now) = build_auxiliary_window(
        app,
        DOWNLOADER_WINDOW_LABEL,
        "downloader.html",
        "TikTok-Lyte — Trình tải xuống",
        "downloader-profile",
        DOWNLOADER_WINDOW_WIDTH,
        DOWNLOADER_WINDOW_HEIGHT,
        DOWNLOADER_MIN_WIDTH,
        DOWNLOADER_MIN_HEIGHT,
        Color(13, 14, 21, 255),
    )?;

    fit_window_to_work_area_on_monitor(
        &dl_win,
        main_monitor,
        DOWNLOADER_WINDOW_WIDTH,
        DOWNLOADER_WINDOW_HEIGHT,
        DOWNLOADER_MIN_WIDTH,
        DOWNLOADER_MIN_HEIGHT,
    );
    if !visible_now {
        let _ = dl_win.show();
        let _ = dl_win.set_focus();
    }
    Ok(())
}

#[tauri::command]
async fn open_downloader_window(
    app: AppHandle,
    url: Option<String>,
    payload_json: Option<String>,
    item_index: Option<usize>,
    item_hint: Option<String>,
    theme: Option<String>,
) -> Result<(), String> {
    open_downloader_window_internal(&app, url, payload_json, item_index, item_hint, theme)
}

#[tauri::command]
fn take_pending_downloader_context(
    state: tauri::State<'_, downloader::DownloaderProbeState>,
) -> Option<downloader::PendingDownloadOpen> {
    state.take_pending_open()
}

#[tauri::command]
fn submit_downloader_probe(
    state: tauri::State<'_, downloader::DownloaderProbeState>,
    request_id: String,
    payload_json: String,
) -> bool {
    state.resolve_probe(&request_id, payload_json)
}

fn source_window_label(app: &AppHandle) -> String {
    active_tiktok_window(app)
        .map(|w| w.label().to_string())
        .unwrap_or_else(|| MAIN_WINDOW_LABEL.to_string())
}

#[tauri::command]
async fn inspect_tiktok_post(
    app: AppHandle,
    probe_state: tauri::State<'_, downloader::DownloaderProbeState>,
    url: String,
    seed_payload_json: Option<String>,
) -> Result<downloader::InspectedPost, String> {
    let source_label = source_window_label(&app);
    let mut post = downloader::inspect_tiktok_post_http(
        &app,
        &probe_state,
        &source_label,
        url,
        seed_payload_json,
    )
    .await?;
    post.ffmpeg_available = downloader::find_ffmpeg_binary_with_app(&app).is_some();
    Ok(post)
}

#[tauri::command]
async fn save_caption_file(
    app: AppHandle,
    post: downloader::InspectedPost,
    custom_caption: Option<String>,
    subfolder: Option<String>,
    file_stem: Option<String>,
) -> Result<String, String> {
    downloader::save_caption_file(&app, post, custom_caption, subfolder, file_stem).await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn download_post_selection(
    app: AppHandle,
    probe_state: tauri::State<'_, downloader::DownloaderProbeState>,
    post: downloader::InspectedPost,
    item_index: usize,
    format_id: Option<String>,
    mode: String,
    custom_caption: Option<String>,
    user_agent: Option<String>,
) -> Result<downloader::DownloadOutcome, String> {
    let source_label = source_window_label(&app);
    let cookie_header = downloader::tiktok_auth_cookies(&app, &source_label);
    let post_url = post.post_url.clone();
    let first_attempt = downloader::download_post_selection(
        &app,
        post,
        item_index,
        format_id.clone(),
        mode.clone(),
        custom_caption.clone(),
        cookie_header.clone(),
        user_agent.clone(),
        Some(DOWNLOADER_WINDOW_LABEL),
    )
    .await;

    match first_attempt {
        Ok(outcome) => Ok(outcome),
        Err(first_error)
            if first_error.contains("403")
                || first_error.to_ascii_lowercase().contains("forbidden") =>
        {
            let refreshed_post =
                downloader::refresh_tiktok_post_http(&app, &probe_state, &source_label, post_url)
                    .await
                    .map_err(|refresh_error| {
                        format!(
                    "{first_error}\n\nKhông thể lấy URL CDN mới khi phân tích lại bài đăng: \
                     {refresh_error}"
                )
                    })?;

            let refreshed_cookie_header =
                downloader::tiktok_auth_cookies(&app, &source_label).or(cookie_header);
            downloader::download_post_selection(
                &app,
                refreshed_post,
                item_index,
                format_id,
                mode,
                custom_caption,
                refreshed_cookie_header,
                user_agent,
                Some(DOWNLOADER_WINDOW_LABEL),
            )
            .await
            .map_err(|retry_error| {
                format!(
                    "Tải lại sau khi làm mới URL CDN vẫn thất bại. Lần đầu: {first_error}. \
                     Lần thử lại: {retry_error}"
                )
            })
        }
        Err(error) => Err(error),
    }
}

#[tauri::command]
fn settings_get(state: tauri::State<settings::SettingsState>) -> serde_json::Value {
    settings::settings_get(state)
}

#[tauri::command]
fn settings_set(
    app: AppHandle,
    state: tauri::State<settings::SettingsState>,
    patch: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let result = settings::settings_set(app.clone(), state, patch)?;
    apply_window_prefs(&app);
    Ok(result)
}

pub(crate) fn open_settings_window(app: &AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(SETTINGS_WINDOW_LABEL) {
        show_and_focus_window(&window);
        let _ = window.eval("window.location.reload();");
        return Ok(());
    }

    let (settings_win, visible_now) = build_auxiliary_window(
        app,
        SETTINGS_WINDOW_LABEL,
        "settings.html",
        "TikTok-Lyte — Cài đặt",
        "settings-profile",
        460.0,
        560.0,
        400.0,
        400.0,
        Color(18, 18, 18, 255),
    )?;
    if !visible_now {
        let _ = settings_win.show();
    }
    let _ = settings_win.set_focus();
    Ok(())
}

#[tauri::command]
async fn open_settings(app: AppHandle) -> Result<(), String> {
    open_settings_window(&app)
}

#[tauri::command]
async fn sync_check(app: AppHandle, manual: Option<bool>) -> Result<serde_json::Value, String> {
    sync::sync_check(app, manual.unwrap_or(true)).await
}

#[tauri::command]
async fn update_check(app: AppHandle) -> Result<serde_json::Value, String> {
    sync::update_check(app).await
}

fn read_window_prefs(app: &AppHandle) -> (f64, bool) {
    let state = app.state::<settings::SettingsState>();
    let Ok(map) = state.0.lock() else {
        return (100.0, false);
    };
    let zoom = map
        .get("zoom")
        .and_then(|v| v.as_f64())
        .filter(|z| *z > 0.0)
        .unwrap_or(100.0);
    let always_on_top = map
        .get("alwaysOnTop")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    (zoom, always_on_top)
}

fn apply_window_prefs(app: &AppHandle) {
    let (zoom, always_on_top) = read_window_prefs(app);
    for window in app.webview_windows().values() {
        let _ = window.set_zoom(zoom / 100.0);
        let _ = window.set_always_on_top(always_on_top);
    }
}

fn close_to_tray_enabled(app: &AppHandle) -> bool {
    settings::get_bool(&app.state::<settings::SettingsState>(), "closeToTray", true)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            restore_hidden_windows_or_open_new(app);
        }))
        .manage(downloader::DownloaderProbeState::default())
        .manage(sync::SyncState::default())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .setup(|app| {
            #[cfg(windows)]
            if let Ok(data_dir) = app.path().app_data_dir() {
                let _ = fs::create_dir_all(&data_dir);
                audio::init(&data_dir);
            }

            app.manage(settings::init(app.handle()));
            apply_window_prefs(app.handle());
            sync::start_sync_loop(app.handle().clone());

            if settings::get_bool(&app.state::<settings::SettingsState>(), "updateAuto", false) {
                let handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    let _ = sync::update_check(handle).await;
                });
            }

            if let Err(_e) = tray::setup_tray(app.handle()) {
                diag!("[TikTok-Lyte] Tray setup failed: {}", _e);
            }

            let start_minimized = std::env::args().any(|arg| arg == "--minimized");
            if let Err(_e) = launch_main_window(app.handle(), start_minimized) {
                diag!("[TikTok-Lyte] Failed to launch main window: {}", _e);
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if is_tiktok_app_window_label(window.label())
                    && close_to_tray_enabled(window.app_handle())
                {
                    api.prevent_close();
                    if let Some(target) = window.get_webview_window(window.label()) {
                        hide_tiktok_window(&target);
                    } else {
                        wake_watchdog();
                    }
                }
            }
            tauri::WindowEvent::Destroyed => {
                geometry::untrack_fitted_window(window.label());
                #[cfg(windows)]
                {
                    let mut set = SLEEPING_WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
                    set.retain(|l| l != window.label());
                }
                if is_tiktok_app_window_label(window.label()) {
                    wake_watchdog();
                }
            }
            tauri::WindowEvent::Resized(_) => {
                if is_tiktok_app_window_label(window.label()) {
                    wake_watchdog();
                }
            }
            tauri::WindowEvent::Focused(true) if is_tiktok_app_window_label(window.label()) => {
                wake_watchdog();
                if window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false) {
                    #[cfg(windows)]
                    let _ = audio::ensure_foreground_audio_ready();
                    if let Some(target) = window.get_webview_window(window.label()) {
                        #[cfg(target_os = "linux")]
                        let _ = target.eval(
                            "if (window.__resumeIfNeeded) window.__resumeIfNeeded(); \
                             if (window.__tiktoklyteEnsureForegroundAudio) \
                             window.__tiktoklyteEnsureForegroundAudio();",
                        );
                        #[cfg(not(target_os = "linux"))]
                        let _ = target.eval(
                            "if (window.__tiktoklyteEnsureForegroundAudio) \
                             window.__tiktoklyteEnsureForegroundAudio();",
                        );
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::auth::open_external_url,
            open_downloads_folder,
            open_downloader_window,
            take_pending_downloader_context,
            inspect_tiktok_post,
            submit_downloader_probe,
            download_post_selection,
            save_caption_file,
            settings_get,
            settings_set,
            open_settings,
            sync_check,
            update_check
        ])
        .build(tauri::generate_context!())
        .expect(concat!(
            "error while running TikTok-Lyte v",
            env!("CARGO_PKG_VERSION")
        ))
        .run(|app_handle, event| match event {
            #[cfg(target_os = "macos")]
            tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } => {
                show_all_windows(app_handle);
            }
            tauri::RunEvent::Exit => {
                #[cfg(windows)]
                audio::sync(audio::Mode::Release);
            }
            _ => {
                let _ = app_handle;
            }
        });
}

/// Local-origin recognition shared by navigation interceptors.
fn is_local_host(host: &str) -> bool {
    host == "localhost"
        || host == "tauri.localhost"
        || host.ends_with(".localhost")
        || host == "127.0.0.1"
        || host == "[::1]"
        || host == "ipc.localhost"
}

const TITLE_JS: &str = r#"(function(){
    try {
        var h = typeof window.__tiktoklyteGetUserHandle === 'function'
            ? window.__tiktoklyteGetUserHandle()
            : null;
        if (h) document.title = 'tiktoklyte:' + h;
    } catch (e) {}
})();"#;

#[cfg(windows)]
const POPUP_INIT_JS: &str = r#"
    (function() {
        'use strict';
        function applyDark() {
            try {
                var root = document.head || document.documentElement;
                if (root && !document.getElementById('TikTok-Lyte-dark-canvas')) {
                    var darkStyle = document.createElement('style');
                    darkStyle.id = 'TikTok-Lyte-dark-canvas';
                    darkStyle.textContent =
                        'html, body { background-color: #0d0e15 !important; color: #fff !important; }';
                    root.appendChild(darkStyle);
                }
                if (document.documentElement) {
                    document.documentElement.style.backgroundColor = '#0d0e15';
                }
            } catch (e) {}
        }
        if (document.documentElement || document.head) {
            applyDark();
        } else {
            var popupDarkObserver = new MutationObserver(function () {
                if (document.documentElement || document.head) {
                    popupDarkObserver.disconnect();
                    applyDark();
                }
            });
            popupDarkObserver.observe(document, { childList: true, subtree: true });
            applyDark();
        }
        var closeTimer = setInterval(function() {
            try {
                var host = location.hostname;
                var isTikTok = host === 'tiktok.com' || host.endsWith('.tiktok.com');
                var isLoginSelection =
                    location.pathname === '/login' || location.pathname === '/login/';
                if (isTikTok && !isLoginSelection) {
                    clearInterval(closeTimer);
                    window.close();
                }
            } catch (e) {}
        }, 300);
    })();
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_css_color_handles_hex_rgb_and_ttnowbg_triples() {
        assert_eq!(
            parse_css_color_to_native("#0d0e15"),
            Some(Color(13, 14, 21, 255))
        );
        assert_eq!(
            parse_css_color_to_native("#fff"),
            Some(Color(255, 255, 255, 255))
        );
        assert_eq!(
            parse_css_color_to_native("rgb(18, 19, 24)"),
            Some(Color(18, 19, 24, 255))
        );
        assert_eq!(
            parse_css_color_to_native("13,14,21"),
            Some(Color(13, 14, 21, 255))
        );
        assert_eq!(parse_css_color_to_native("transparent"), None);
    }

    #[test]
    fn unsupported_minimized_query_does_not_force_window_hidden() {
        assert!(!is_window_hidden_state(None, Some(true)));
        assert!(is_window_hidden_state(Some(true), Some(true)));
        assert!(is_window_hidden_state(Some(false), Some(false)));
        assert!(is_window_hidden_state(None, None));
    }

    #[test]
    fn navigation_allowlist_permits_tiktok_local_and_auth_iframes_only() {
        assert!(is_allowed_in_page_navigation(
            &Url::parse("https://www.tiktok.com/@user/video/123").unwrap()
        ));
        assert!(is_allowed_in_page_navigation(
            &Url::parse("https://accounts.google.com/gsi/iframe/select").unwrap()
        ));
        assert!(!is_allowed_in_page_navigation(
            &Url::parse("https://example.com/phish").unwrap()
        ));
    }

    #[test]
    fn sanitize_path_segment_protects_traversal_and_reserved_names() {
        assert_eq!(
            downloader::sanitize_path_segment("../../etc/passwd"),
            "etc_passwd"
        );
        assert_eq!(downloader::sanitize_path_segment("CON"), "_CON");
        assert_eq!(downloader::sanitize_path_segment(".."), "");
    }

    #[test]
    fn downloader_profile_path_isolates_subdir() {
        let base = Path::new("app-local-data");
        assert_eq!(
            downloader_profile_path(base),
            PathBuf::from("app-local-data").join("downloader-profile")
        );
    }

    #[test]
    fn tiktok_app_window_labels_include_main_and_dynamic_windows_only() {
        assert!(is_tiktok_app_window_label("main"));
        assert!(is_tiktok_app_window_label("window-1"));
        assert!(is_tiktok_app_window_label("window-42"));
        assert!(!is_tiktok_app_window_label("settings"));
        assert!(!is_tiktok_app_window_label("downloader"));
        assert!(!is_tiktok_app_window_label("popup-0"));
    }

    #[test]
    fn dynamic_window_sort_orders_main_then_numeric_suffix() {
        let mut labels = vec!["window-10", "window-2", "main", "window-1"];
        labels.sort_by_key(|l| dynamic_window_sort_key(l));
        assert_eq!(labels, vec!["main", "window-1", "window-2", "window-10"]);
    }

    #[test]
    fn relaunch_opens_new_window_only_when_no_hidden_windows_exist() {
        assert!(should_open_new_window_on_relaunch(0));
        assert!(!should_open_new_window_on_relaunch(1));
        assert!(!should_open_new_window_on_relaunch(3));
    }
}
