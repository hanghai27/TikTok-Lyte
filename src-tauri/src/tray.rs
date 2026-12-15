use tauri::{
    menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager,
};

/// Restore the main window to the front if it is minimized, hidden or
/// unfocused (the user clicked the tray expecting the app to come forward).
/// Only hide when it is visible AND focused (a true toggle).
///
/// v2.1.0 UX fix: restoring NO LBẬTGER resizes and re-centers the window.
/// The old code forced 1250×900 + `center()` on every restore, silently
/// destroying a window the user had moved or resized.
fn restore_window(main: &tauri::WebviewWindow) {
    let _ = main.unminimize();
    let _ = main.show();
    // v2.1.0: a `--minimized` autostart never got its exact work-area fit
    // (the fit skips hidden windows — DWM metrics are unreliable there),
    // so apply it here on the first restore. Idempotent: the latch inside
    // makes every later call a no-op, so user resizes are never fought.
    crate::geometry::fit_window_to_work_area(main);
    let _ = main.set_focus();
    crate::wake_watchdog();
    #[cfg(target_os = "linux")]
    let _ = main.eval("if (window.__resumeIfNeeded) window.__resumeIfNeeded();");
}

/// The tray menu itself takes focus away from the main window on Windows.
/// Do not use is_focused() here: that made "Ẩn" behave like "Hiện" every time.
/// A visible, non-minimized window is hidden; a hidden/minimized window is restored.
fn toggle_main_window(app: &tauri::AppHandle) {
    let Some(main) = app.get_webview_window("main") else {
        return;
    };
    let minimized = main.is_minimized().unwrap_or(false);
    let visible = main.is_visible().unwrap_or(false);
    if minimized || !visible {
        restore_window(&main);
    } else {
        hide_window(&main);
    }
}

/// Hide-to-tray with the mandatory pause-first (deterministic ordering).
fn hide_window(main: &tauri::WebviewWindow) {
    let _ = main.eval("if (window.__onWindowHidden) window.__onWindowHidden();");
    let _ = main.hide();
    crate::wake_watchdog();
}

/// Invoke a helper exported by ui/src/tools.ts. Tray menus can be clicked while
/// TikTok is still initializing, so retry briefly rather than silently doing
/// nothing; every terminal failure is surfaced through the in-page toast.
fn eval_page_helper(
    main: &tauri::WebviewWindow,
    helper: &str,
    statement: &str,
    allow_messages_page: bool,
) {
    let helper_name = serde_json::to_string(helper).unwrap_or_else(|_| "\"unknown\"".to_string());
    let message_guard = if allow_messages_page {
        String::new()
    } else {
        "if (typeof window.__tiktoklyte_is_dm === 'function' && window.__tiktoklyte_is_dm()) { notify('Thao tác này không khả dụng trong mục Tin nhắn'); return; }".to_string()
    };
    let script = format!(
        r#"(function() {{
            function notify(message) {{
                if (typeof window.showToast === 'function') window.showToast(message);
                else console.warn('[TikTok-Lyte] ' + message);
            }}
            var attempts = 0;
            function run() {{
                if (typeof window[{helper_name}] !== 'function') {{
                    if (attempts++ < 20) {{
                        window.setTimeout(run, 150);
                        return;
                    }}
                    notify('Tính năng chưa sẵn sàng. Hãy chờ TikTok tải xong rồi thử lại.');
                    return;
                }}
                {message_guard}
                try {{
                    {statement}
                }} catch (error) {{
                    notify('Thao tác thất bại: ' + String(error));
                }}
            }}
            run();
        }})();"#
    );
    let _ = main.eval(script);
}

/// Show a native-action result in the TikTok page without interpolating
/// arbitrary error text into JavaScript source.
fn notify_main(main: &tauri::WebviewWindow, message: &str) {
    let encoded = serde_json::to_string(message)
        .unwrap_or_else(|_| "\"TikTok-Lyte: thao tác hoàn tất\"".to_string());
    let _ = main.eval(format!(
        "if (typeof window.showToast === 'function') window.showToast({encoded}); else console.info({encoded});"
    ));
}

/// Keep the always-on-top and autostart menu labels truthful.
/// v2.1.0: the state was previously read/written only inside the click
/// handler, so any external change left a stale checkmark behind.
fn sync_menu_state(
    app: &AppHandle,
    always_top: &tauri::menu::MenuItem<tauri::Wry>,
    autostart: &tauri::menu::MenuItem<tauri::Wry>,
) {
    if let Some(main) = app.get_webview_window("main") {
        let pinned = main.is_always_on_top().unwrap_or(false);
        let _ = always_top.set_text(if pinned {
            "📌 Đang ghim trên cùng (nhấn để bỏ ghim)"
        } else {
            "📌 Ghim cửa sổ trên cùng"
        });
    }
    use tauri_plugin_autostart::ManagerExt;
    let enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let _ = autostart.set_text(if enabled {
        "🚀 Khởi chạy cùng Windows: BẬT"
    } else {
        "🚀 Khởi chạy cùng Windows: TẮT"
    });
}

pub fn setup_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    // ── Primary Window Controls ──
    let show_hide = MenuItemBuilder::with_id("show_hide", "Hiện / Ẩn TikTok-Lyte").build(app)?;
    let open_settings = MenuItemBuilder::with_id("open_settings", "⚙️ Cài đặt TikTok-Lyte").build(app)?;
    let always_top =
        MenuItemBuilder::with_id("always_top", "📌 Ghim cửa sổ trên cùng").build(app)?;
    let reload_feed =
        MenuItemBuilder::with_id("reload_feed", "🔄 Làm mới bảng tin (R)").build(app)?;
    let sep0 = tauri::menu::PredefinedMenuItem::separator(app)?;

    // ── Bảng tin TikTok Submenu ──
    let for_you = MenuItemBuilder::with_id("for_you", "🔥 Bảng tin Dành cho bạn").build(app)?;
    let following =
        MenuItemBuilder::with_id("following", "👥 Bảng tin Đang theo dõi").build(app)?;
    let friends = MenuItemBuilder::with_id("friends", "🤝 Bảng tin Bạn bè").build(app)?;
    let explore = MenuItemBuilder::with_id("explore", "🔍 Khám phá / Tìm kiếm").build(app)?;
    let live = MenuItemBuilder::with_id("live", "🔴 Phát trực tiếp").build(app)?;
    // v2.1.0: TikTok's Tin nhắn trực tiếp page is now a first-class destination.
    let messages = MenuItemBuilder::with_id("messages", "💬 Tin nhắn trực tiếp").build(app)?;
    let upload = MenuItemBuilder::with_id("upload", "➕ Tải video lên").build(app)?;

    let feeds_submenu = SubmenuBuilder::new(app, "🎵 Bảng tin TikTok")
        .item(&for_you)
        .item(&following)
        .item(&friends)
        .item(&explore)
        .item(&live)
        .item(&messages)
        .item(&upload)
        .build()?;

    // ── Điều khiển phát Submenu ──
    let toggle_play =
        MenuItemBuilder::with_id("toggle_play", "⏯️ Phát / Tạm dừng (Space)").build(app)?;
    let next_video =
        MenuItemBuilder::with_id("next_video", "⬇️ Video tiếp theo (J / Mũi tên xuống)")
            .build(app)?;
    let prev_video =
        MenuItemBuilder::with_id("prev_video", "⬆️ Video trước đó (K / Mũi tên lên)").build(app)?;
    let seek_back =
        MenuItemBuilder::with_id("seek_back", "⏪ Tua lùi 5 giây (Mũi tên trái)").build(app)?;
    let seek_forward =
        MenuItemBuilder::with_id("seek_forward", "⏩ Tua nhanh 5 giây (Mũi tên phải)")
            .build(app)?;
    let toggle_mute =
        MenuItemBuilder::with_id("toggle_mute", "🔇 Tắt / Bật tiếng (M)").build(app)?;
    let toggle_autoscroll =
        MenuItemBuilder::with_id("toggle_autoscroll", "📜 Bật / Tắt tự động cuộn (A)")
            .build(app)?;
    let toggle_pip = MenuItemBuilder::with_id("toggle_pip", "🖼️ Hình trong hình (P)").build(app)?;

    let speed_10 = MenuItemBuilder::with_id("speed_10", "⚡ Tốc độ bình thường 1.0x").build(app)?;
    let speed_15 = MenuItemBuilder::with_id("speed_15", "⚡ Tốc độ 1.5x").build(app)?;
    let speed_20 = MenuItemBuilder::with_id("speed_20", "⚡ Tốc độ 2.0x").build(app)?;

    let playback_submenu = SubmenuBuilder::new(app, "⏯️ Điều khiển phát")
        .item(&toggle_play)
        .item(&next_video)
        .item(&prev_video)
        .item(&seek_back)
        .item(&seek_forward)
        .item(&toggle_mute)
        .item(&toggle_autoscroll)
        .item(&toggle_pip)
        .item(&speed_10)
        .item(&speed_15)
        .item(&speed_20)
        .build()?;

    // ── App Settings & About ──
    let open_downloader =
        MenuItemBuilder::with_id("open_downloader", "⬇️ Trình tải nội dung").build(app)?;
    let copy_url =
        MenuItemBuilder::with_id("copy_url", "📋 Sao chép liên kết video hiện tại").build(app)?;
    let capture_frame =
        MenuItemBuilder::with_id("capture_frame", "📸 Chụp khung hình video (S)").build(app)?;
    let autostart =
        MenuItemBuilder::with_id("autostart", "🚀 Khởi chạy cùng hệ thống").build(app)?;
    let clear_cache =
        MenuItemBuilder::with_id("clear_cache", "🧹 Xóa bộ nhớ đệm web").build(app)?;
    let about = MenuItemBuilder::with_id("about", "ℹ️ Thông tin TikTok-Lyte").build(app)?;
    let sep1 = tauri::menu::PredefinedMenuItem::separator(app)?;
    let quit = MenuItemBuilder::with_id("quit", "❌ Thoát TikTok-Lyte").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&show_hide)
        .item(&open_settings)
        .item(&always_top)
        .item(&reload_feed)
        .item(&sep0)
        .item(&feeds_submenu)
        .item(&playback_submenu)
        .item(&open_downloader)
        .item(&copy_url)
        .item(&capture_frame)
        .item(&autostart)
        .item(&clear_cache)
        .item(&about)
        .item(&sep1)
        .item(&quit)
        .build()?;

    // Initial truth for the stateful labels.
    sync_menu_state(app, &always_top, &autostart);

    let always_top_for_events = always_top.clone();
    let autostart_for_events = autostart.clone();
    let tray_icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| std::io::Error::other("Default application icon is missing from Tauri bundle configuration"))?;
    let _tray = TrayIconBuilder::new()
        .icon(tray_icon)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .tooltip("TikTok-Lyte trên máy tính")
        .on_menu_event(move |app, event| match event.id.as_ref() {
            "show_hide" => {
                toggle_main_window(app);
            }
            "open_settings" => {
                if let Err(error) = crate::open_settings_window(app) {
                    if let Some(main) = app.get_webview_window("main") {
                        restore_window(&main);
                        notify_main(&main, &format!("Không thể mở Cài đặt: {error}"));
                    }
                }
            }
            "always_top" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    let current = main.is_always_on_top().unwrap_or(false);
                    match main.set_always_on_top(!current) {
                        Ok(()) => {
                            let pinned = main.is_always_on_top().unwrap_or(!current);
                            let _ = always_top_for_events.set_text(if pinned {
                                "📌 Đang ghim trên cùng (nhấn để bỏ ghim)"
                            } else {
                                "📌 Ghim cửa sổ trên cùng"
                            });
                            notify_main(
                                &main,
                                if pinned { "Đã bật ghim cửa sổ trên cùng" } else { "Đã bỏ ghim cửa sổ" },
                            );
                        }
                        Err(error) => notify_main(
                            &main,
                            &format!("Không thể thay đổi trạng thái ghim: {error}"),
                        ),
                    }
                }
            }
            "reload_feed" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    let _ = main.eval("window.location.reload();");
                }
            }
            // ── Feed navigation (single audited path per target) ──
            // v2.1.0: every entry also SHOWS + FOCUSES the window; the old code
            // navigated a hidden window and the user saw nothing happen.
            // URLs resolve through `navigation::feed_url` — one source of truth
            // shared with the IPC command (v2.1.0 audit round 2).
            "for_you" | "following" | "friends" | "explore" | "live" | "messages" | "upload" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    let url = crate::commands::navigation::feed_url(event.id.as_ref());
                    let _ = main.eval(format!("window.location.href = '{}';", url));
                }
            }
            // ── Playback (inert on the Messages page — guarded per-call) ──
            "toggle_play" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(&main, "togglePlayPause", "window.togglePlayPause();", false);
                }
            }
            "next_video" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(
                        &main,
                        "scrollFeedBy",
                        "window.scrollFeedBy(window.innerHeight * 0.85);",
                        false,
                    );
                }
            }
            "prev_video" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(
                        &main,
                        "scrollFeedBy",
                        "window.scrollFeedBy(-window.innerHeight * 0.85);",
                        false,
                    );
                }
            }
            "seek_back" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(&main, "seekBy", "window.seekBy(-5);", false);
                }
            }
            "seek_forward" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(&main, "seekBy", "window.seekBy(5);", false);
                }
            }
            "toggle_mute" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(&main, "toggleMute", "window.toggleMute();", false);
                }
            }
            "toggle_autoscroll" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(&main, "toggleAutoScroll", "window.toggleAutoScroll();", false);
                }
            }
            "toggle_pip" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(&main, "togglePip", "window.togglePip();", false);
                }
            }
            "speed_10" | "speed_15" | "speed_20" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    let rate = match event.id.as_ref() {
                        "speed_15" => "1.5",
                        "speed_20" => "2.0",
                        _ => "1.0",
                    };
                    eval_page_helper(
                        &main,
                        "setPlaybackRate",
                        &format!("window.setPlaybackRate({rate});"),
                        false,
                    );
                }
            }
            "open_downloader" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                }
                let current_post_url = app
                    .get_webview_window("main")
                    .and_then(|m| m.url().ok())
                    .map(|u| u.to_string())
                    .filter(|u| u.contains("/video/") || u.contains("/photo/"));
                if let Err(error) = crate::open_downloader_window_internal(
                    app,
                    current_post_url,
                    None,
                    None,
                    None,
                    None,
                ) {
                    if let Some(main) = app.get_webview_window("main") {
                        notify_main(&main, &format!("Không thể mở trình tải: {error}"));
                    }
                }
            }
            "copy_url" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(
                        &main,
                        "copyCurrentUrl",
                        "window.copyCurrentUrl();",
                        true,
                    );
                }
            }
            "capture_frame" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    eval_page_helper(
                        &main,
                        "captureFrame",
                        "window.captureFrame();",
                        true,
                    );
                }
            }
            "autostart" => {
                use tauri_plugin_autostart::ManagerExt;
                let autol = app.autolaunch();
                let was_enabled = autol.is_enabled().unwrap_or(false);
                let result = if was_enabled {
                    autol.disable()
                } else {
                    autol.enable()
                };
                let now_enabled = autol.is_enabled().unwrap_or(was_enabled);
                let _ = autostart_for_events.set_text(if now_enabled {
                    "🚀 Khởi chạy cùng Windows: BẬT"
                } else {
                    "🚀 Khởi chạy cùng Windows: TẮT"
                });
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    match result {
                        Ok(()) => notify_main(
                            &main,
                            if now_enabled {
                                "Đã bật khởi chạy cùng hệ thống"
                            } else {
                                "Đã tắt khởi chạy cùng hệ thống"
                            },
                        ),
                        Err(error) => notify_main(
                            &main,
                            &format!("Không thể thay đổi khởi động cùng Windows: {error}"),
                        ),
                    }
                }
            }
            "clear_cache" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    // Clear Cache Storage and service-worker registrations before reloading.
                    // Preserve cookies and local/session storage to avoid unexpectedly signing out.
                    let _ = main.eval(
                        r#"(async function() {
                            function notify(message) {
                                if (typeof window.showToast === 'function') window.showToast(message);
                            }
                            try {
                                var jobs = [];
                                if (window.caches && typeof window.caches.keys === 'function') {
                                    jobs.push(window.caches.keys().then(function(keys) {
                                        return Promise.all(keys.map(function(key) {
                                            return window.caches.delete(key);
                                        }));
                                    }));
                                }
                                if (navigator.serviceWorker &&
                                    typeof navigator.serviceWorker.getRegistrations === 'function') {
                                    jobs.push(navigator.serviceWorker.getRegistrations().then(function(registrations) {
                                        return Promise.all(registrations.map(function(registration) {
                                            return registration.unregister();
                                        }));
                                    }));
                                }
                                await Promise.all(jobs);
                                notify('Đã xóa Cache Storage và Service Worker. Đang tải lại TikTok...');
                                window.setTimeout(function() { window.location.reload(); }, 450);
                            } catch (error) {
                                notify('Không thể xóa bộ nhớ đệm web: ' + String(error));
                            }
                        })();"#,
                    );
                }
            }
            "about" => {
                if let Some(main) = app.get_webview_window("main") {
                    restore_window(&main);
                    // v2.1.0: the version string now comes from the crate at
                    // runtime — the previous hardcoded 'v2.0.0' could not drift
                    // again on the next bump.
                    let about_js = format!(
                        r##"
(function() {{
  var ID = '__tiktoklyte_about';
  var old = document.getElementById(ID);
  if (old) {{ old.remove(); return; }}

  function el(tag, css, extra) {{
    var e = document.createElement(tag);
    if (css) e.style.cssText = css;
    if (extra) Object.assign(e, extra);
    return e;
  }}
  function btn(label, cssTxt) {{
    var b = el('button', cssTxt);
    b.textContent = label;
    b.onclick = function() {{ document.getElementById(ID).remove(); }};
    return b;
  }}

  var overlay = el('div',
    'position:fixed;top:0;left:0;width:100vw;height:100vh;' +
    'background:rgba(0,0,0,0.82);backdrop-filter:blur(12px);' +
    '-webkit-backdrop-filter:blur(12px);display:flex;align-items:center;' +
    'justify-content:center;z-index:2147483647;' +
    'font-family:system-ui,-apple-system,Segoe UI,sans-serif;');
  overlay.id = ID;
  overlay.onclick = function(e) {{ if(e.target===overlay) overlay.remove(); }};

  var card = el('div',
    'background:#0d0e15;border:1px solid #FF007F;border-radius:24px;' +
    'padding:2rem 1.8rem;width:460px;max-width:92vw;max-height:90vh;overflow-y:auto;text-align:center;' +
    'position:relative;box-shadow:0 20px 60px rgba(0,0,0,0.9),0 0 40px rgba(255,0,127,0.25);' +
    'color:#fff;');

  // Close X
  var closeX = btn('\u00d7',
    'position:absolute;top:14px;right:18px;background:none;border:none;' +
    'color:#8e8ea0;font-size:26px;cursor:pointer;line-height:1;');
  card.appendChild(closeX);

  // Logo SVG
  var svgNS = 'http://www.w3.org/2000/svg';
  var svg = document.createElementNS(svgNS, 'svg');
  svg.setAttribute('width', '68'); svg.setAttribute('height', '68');
  svg.setAttribute('viewBox', '0 0 512 512');
  svg.style.cssText = 'filter:drop-shadow(0 0 14px rgba(0,242,254,0.5));margin:0 auto 1rem;display:block;';
  svg.innerHTML = '<rect x="25" y="25" width="462" height="462" rx="80" fill="#0D0E15" stroke="url(#acg18)" stroke-width="18"/>' +
    '<path d="M275 120 h50 v230 h-50 z M325 110 h85 v90 h-85 z M150 275 a65 65 0 1 0 130 0 a65 65 0 1 0 -130 0 Z M110 250 h18 v100 h-18 z M142 190 h18 v160 h-18 z M360 230 h18 v120 h-18 z M392 280 h18 v70 h-18 z" fill="#00F2FE"/>' +
    '<path d="M265 110 h50 v230 h-50 z M315 100 h85 v90 h-85 z M140 265 a65 65 0 1 0 130 0 a65 65 0 1 0 -130 0 Z M100 240 h18 v100 h-18 z M132 180 h18 v160 h-18 z M350 220 h18 v120 h-18 z M382 270 h18 v70 h-18 z" fill="#FF007F"/>' +
    '<path d="M270 115 h50 v230 h-50 z M320 105 h85 v90 h-85 z M145 270 a65 65 0 1 0 130 0 a65 65 0 1 0 -130 0 Z M105 245 h18 v100 h-18 z M137 185 h18 v160 h-18 z M355 225 h18 v120 h-18 z M387 275 h18 v70 h-18 z" fill="#FFF"/>' +
    '<defs><linearGradient id="acg18" x1="0%" y1="0%" x2="100%" y2="100%">' +
    '<stop offset="0%" stop-color="#00F2FE"/><stop offset="50%" stop-color="#9A4EF6"/>' +
    '<stop offset="100%" stop-color="#FF007F"/></linearGradient></defs>';
  card.appendChild(svg);

  // Title
  var h2 = el('h2', 'font-size:1.8rem;font-weight:800;margin-bottom:0.25rem;' +
    'background:linear-gradient(135deg,#00F2FE,#FF007F);' +
    '-webkit-background-clip:text;-webkit-text-fill-color:transparent;');
  h2.textContent = 'TikTok-Lyte trên máy tính';
  card.appendChild(h2);

  var sub = el('p', 'color:#00F2FE;font-size:0.88rem;font-weight:bold;margin-bottom:0.2rem;');
  sub.textContent = 'Trung tâm giải trí TikTok trên máy tính của bạn \ud83c\udfac';
  card.appendChild(sub);

  var ver = el('p', 'color:#8e8ea0;font-size:0.78rem;margin-bottom:1.2rem;');
  ver.textContent = 'v{VERSION} • Vận hành bởi Rust & Tauri v2';
  card.appendChild(ver);

  // Author
  var author = el('div', 'font-size:0.78rem;color:#8e8ea0;margin-bottom:1.5rem;');
  var authorLink = document.createElement('a');
  authorLink.textContent = '@benedictusrey';
  authorLink.href = 'https://github.com/benedictusrey';
  authorLink.style.cssText = 'color:#00F2FE;text-decoration:none;font-weight:bold;cursor:pointer;';
  authorLink.onclick = function(e) {{
    e.preventDefault();
    e.stopImmediatePropagation();
    if (typeof window.__tiktoklyte_open === 'function') {{
      window.__tiktoklyte_open('https://github.com/benedictusrey');
    }} else {{
      window.open('https://github.com/benedictusrey', '_blank');
    }}
  }};
  author.appendChild(document.createTextNode('Được phát triển và duy trì với \u2764\ufe0f bởi '));
  author.appendChild(authorLink);
  card.appendChild(author);

  // Got It button
  var gotit = btn('Đã hiểu!',
    'background:linear-gradient(135deg,#00F2FE,#FF007F);color:#000;font-weight:bold;' +
    'border:none;padding:0.7rem 2.4rem;border-radius:12px;cursor:pointer;' +
    'font-size:0.92rem;box-shadow:0 4px 15px rgba(0,242,254,0.3);');
  card.appendChild(gotit);

  overlay.appendChild(card);
  document.body.appendChild(overlay);
}})();
                    "##,
                        VERSION = env!("CARGO_PKG_VERSION"),
                    );
                    let _ = main.eval(&about_js);
                }
            }
            "quit" => {
                #[cfg(windows)]
                crate::audio::sync(crate::audio::Mode::Release);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if button == MouseButton::Left {
                    let app = tray.app_handle();
                    toggle_main_window(app);
                }
            }
        })
        .build(app)?;

    Ok(())
}
