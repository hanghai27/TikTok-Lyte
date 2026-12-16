use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{
    menu::{Menu, MenuBuilder, MenuItem, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, WebviewWindow, Wry,
};

const TRAY_ICON_ID: &str = "tiktok-lyte-tray";
static TRAY_CREATED: AtomicBool = AtomicBool::new(false);

struct TrayMenuBundle {
    menu: Menu<Wry>,
    always_top: MenuItem<Wry>,
    autostart: MenuItem<Wry>,
}

const CLEAR_CACHE_JS: &str = r#"(async function() {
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
})();"#;

fn always_top_label(pinned: bool) -> &'static str {
    if pinned {
        "📌 Đang ghim trên cùng (nhấn để bỏ ghim)"
    } else {
        "📌 Ghim cửa sổ trên cùng"
    }
}

fn autostart_label(enabled: bool) -> &'static str {
    if enabled {
        "🚀 Khởi chạy cùng Windows: BẬT"
    } else {
        "🚀 Khởi chạy cùng Windows: TẮT"
    }
}

/// Restore a TikTok window without resizing/re-centering it unexpectedly.
fn restore_window(window: &WebviewWindow) {
    crate::reveal_window(window);
    crate::wake_watchdog();
}

/// Toggle visibility across all TikTok windows:
/// - If any window is hidden/minimized (or none exist), reveal all (or open a new window).
/// - Otherwise hide all open TikTok windows to the tray.
fn toggle_all_windows(app: &AppHandle) {
    let windows = crate::tiktok_app_windows(app);
    if windows.is_empty() {
        let _ = crate::create_new_window(app);
        return;
    }
    if windows.iter().any(crate::is_window_hidden_in_tray) {
        crate::show_all_windows(app);
    } else {
        for window in &windows {
            hide_window(window);
        }
    }
}

/// Hide-to-tray with pause-first ordering.
fn hide_window(window: &WebviewWindow) {
    let _ = window.eval("if (window.__onWindowHidden) window.__onWindowHidden();");
    let _ = window.hide();
    crate::wake_watchdog();
}

fn with_restored_main(app: &AppHandle, action: impl FnOnce(&WebviewWindow)) {
    let target = crate::active_tiktok_window(app).or_else(|| crate::create_new_window(app).ok());
    if let Some(window) = target {
        restore_window(&window);
        action(&window);
    }
}

/// Invoke a helper exported by ui/src/tools.ts. Tray menus can be clicked while
/// TikTok is still initializing, so retry briefly before surfacing an error toast.
fn eval_page_helper(
    main: &WebviewWindow,
    helper: &str,
    statement: &str,
    allow_messages_page: bool,
) {
    let helper_name = serde_json::to_string(helper).unwrap_or_else(|_| "\"unknown\"".to_string());
    let message_guard = if allow_messages_page {
        String::new()
    } else {
        "if (typeof window.__tiktoklyte_is_dm === 'function' && window.__tiktoklyte_is_dm()) { \
         notify('Thao tác này không khả dụng trong mục Tin nhắn'); return; }"
            .to_string()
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

fn eval_restored_helper(app: &AppHandle, helper: &str, statement: &str, allow_messages_page: bool) {
    with_restored_main(app, |main| {
        eval_page_helper(main, helper, statement, allow_messages_page);
    });
}

fn notify_main(main: &WebviewWindow, message: &str) {
    let encoded = serde_json::to_string(message)
        .unwrap_or_else(|_| "\"TikTok-Lyte: thao tác hoàn tất\"".to_string());
    let _ = main.eval(format!(
        "if (typeof window.showToast === 'function') window.showToast({encoded}); \
         else console.info({encoded});"
    ));
}

fn sync_menu_state(app: &AppHandle, always_top: &MenuItem<Wry>, autostart: &MenuItem<Wry>) {
    if let Some(main) = crate::active_tiktok_window(app) {
        let pinned = main.is_always_on_top().unwrap_or(false);
        let _ = always_top.set_text(always_top_label(pinned));
    }
    use tauri_plugin_autostart::ManagerExt;
    let enabled = app.autolaunch().is_enabled().unwrap_or(false);
    let _ = autostart.set_text(autostart_label(enabled));
}

fn build_tray_menu(app: &AppHandle) -> Result<TrayMenuBundle, Box<dyn std::error::Error>> {
    let show_all = MenuItemBuilder::with_id("show_all", "🪟 Hiện tất cả cửa sổ").build(app)?;
    let new_window = MenuItemBuilder::with_id("new_window", "➕ Mở cửa sổ mới").build(app)?;
    let show_hide = MenuItemBuilder::with_id("show_hide", "Hiện / Ẩn TikTok-Lyte").build(app)?;
    let open_settings =
        MenuItemBuilder::with_id("open_settings", "⚙️ Cài đặt TikTok-Lyte").build(app)?;
    let always_top = MenuItemBuilder::with_id("always_top", always_top_label(false)).build(app)?;
    let reload_feed =
        MenuItemBuilder::with_id("reload_feed", "🔄 Làm mới bảng tin (R)").build(app)?;
    let sep0 = PredefinedMenuItem::separator(app)?;

    let for_you = MenuItemBuilder::with_id("for_you", "🔥 Bảng tin Dành cho bạn").build(app)?;
    let following =
        MenuItemBuilder::with_id("following", "👥 Bảng tin Đang theo dõi").build(app)?;
    let friends = MenuItemBuilder::with_id("friends", "🤝 Bảng tin Bạn bè").build(app)?;
    let explore = MenuItemBuilder::with_id("explore", "🔍 Khám phá / Tìm kiếm").build(app)?;
    let live = MenuItemBuilder::with_id("live", "🔴 Phát trực tiếp").build(app)?;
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
    let sep1 = PredefinedMenuItem::separator(app)?;
    let quit = MenuItemBuilder::with_id("quit", "❌ Thoát hoàn toàn").build(app)?;

    let menu = MenuBuilder::new(app)
        .item(&show_all)
        .item(&new_window)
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

    Ok(TrayMenuBundle {
        menu,
        always_top,
        autostart,
    })
}

fn about_modal_script() -> String {
    format!(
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
    'padding:2rem 1.8rem;width:460px;max-width:92vw;max-height:90vh;overflow-y:auto;' +
    'text-align:center;position:relative;' +
    'box-shadow:0 20px 60px rgba(0,0,0,0.9),0 0 40px rgba(255,0,127,0.25);color:#fff;');

  var closeX = btn('\u00d7',
    'position:absolute;top:14px;right:18px;background:none;border:none;' +
    'color:#8e8ea0;font-size:26px;cursor:pointer;line-height:1;');
  card.appendChild(closeX);

  var svgNS = 'http://www.w3.org/2000/svg';
  var svg = document.createElementNS(svgNS, 'svg');
  svg.setAttribute('width', '72');
  svg.setAttribute('height', '72');
  svg.setAttribute('viewBox', '0 0 512 512');
  svg.setAttribute('fill', 'none');
  svg.style.cssText =
    'filter:drop-shadow(0 0 16px rgba(0,242,254,0.45));margin:0 auto 1rem;display:block;';
  var boltPath =
    'M168 128 C154 128 144 138 144 152 V360 C144 374 154 384 168 384 ' +
    'C173 384 178 383 183 380 L364 276 C376 269 380 256 374 244 ' +
    'C372 240 370 238 364 235 L183 132 C178 129 173 128 168 128 Z ' +
    'M262 184 L208 262 H246 L228 328 L294 246 H254 L262 184 Z';
  svg.innerHTML =
    '<defs><linearGradient id="acg18" x1="36" y1="36" x2="476" y2="476" gradientUnits="userSpaceOnUse">' +
    '<stop offset="0%" stop-color="#00F2FE"/><stop offset="48%" stop-color="#8B5CF6"/>' +
    '<stop offset="100%" stop-color="#FF007F"/></linearGradient></defs>' +
    '<rect x="24" y="24" width="464" height="464" rx="112" fill="#090C16" stroke="url(#acg18)" stroke-width="18"/>' +
    '<path d="M91 179 A182 182 0 0 1 281 76" stroke="#00F2FE" stroke-opacity="0.8" stroke-width="7" stroke-linecap="round"/>' +
    '<path d="M421 333 A182 182 0 0 1 231 436" stroke="#FF007F" stroke-opacity="0.8" stroke-width="7" stroke-linecap="round"/>' +
    '<path transform="translate(-10,-7)" fill="#00F2FE" fill-opacity="0.92" fill-rule="evenodd" d="' + boltPath + '"/>' +
    '<path transform="translate(10,7)" fill="#FF007F" fill-opacity="0.92" fill-rule="evenodd" d="' + boltPath + '"/>' +
    '<path fill="#F4FDFF" fill-rule="evenodd" d="' + boltPath + '"/>';
  card.appendChild(svg);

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
    )
}

fn handle_always_top(app: &AppHandle, menu_item: &MenuItem<Wry>) {
    with_restored_main(app, |main| {
        let current = main.is_always_on_top().unwrap_or(false);
        match main.set_always_on_top(!current) {
            Ok(()) => {
                let pinned = main.is_always_on_top().unwrap_or(!current);
                let _ = menu_item.set_text(always_top_label(pinned));
                notify_main(
                    main,
                    if pinned {
                        "Đã bật ghim cửa sổ trên cùng"
                    } else {
                        "Đã bỏ ghim cửa sổ"
                    },
                );
            }
            Err(error) => {
                notify_main(
                    main,
                    &format!("Không thể thay đổi trạng thái ghim: {error}"),
                );
            }
        }
    });
}

fn handle_autostart(app: &AppHandle, menu_item: &MenuItem<Wry>) {
    use tauri_plugin_autostart::ManagerExt;
    let autol = app.autolaunch();
    let was_enabled = autol.is_enabled().unwrap_or(false);
    let result = if was_enabled {
        autol.disable()
    } else {
        autol.enable()
    };
    let now_enabled = autol.is_enabled().unwrap_or(was_enabled);
    let _ = menu_item.set_text(autostart_label(now_enabled));
    with_restored_main(app, |main| match result {
        Ok(()) => notify_main(
            main,
            if now_enabled {
                "Đã bật khởi chạy cùng hệ thống"
            } else {
                "Đã tắt khởi chạy cùng hệ thống"
            },
        ),
        Err(error) => notify_main(
            main,
            &format!("Không thể thay đổi khởi động cùng Windows: {error}"),
        ),
    });
}

fn handle_open_downloader(app: &AppHandle) {
    let target = crate::active_tiktok_window(app);
    if let Some(ref window) = target {
        restore_window(window);
    }
    let current_post_url = target
        .as_ref()
        .and_then(|m| m.url().ok())
        .map(|u| u.to_string())
        .filter(|u| u.contains("/video/") || u.contains("/photo/"));
    if let Err(error) =
        crate::open_downloader_window_internal(app, current_post_url, None, None, None, None)
    {
        if let Some(ref window) = target {
            notify_main(window, &format!("Không thể mở trình tải: {error}"));
        }
    }
}

fn handle_tray_menu_event(
    app: &AppHandle,
    id: &str,
    always_top: &MenuItem<Wry>,
    autostart: &MenuItem<Wry>,
) {
    match id {
        "show_all" => crate::show_all_windows(app),
        "new_window" => {
            let _ = crate::create_new_window(app);
        }
        "show_hide" => toggle_all_windows(app),
        "open_settings" => {
            if let Err(error) = crate::open_settings_window(app) {
                with_restored_main(app, |main| {
                    notify_main(main, &format!("Không thể mở Cài đặt: {error}"));
                });
            }
        }
        "always_top" => handle_always_top(app, always_top),
        "reload_feed" => with_restored_main(app, |main| {
            let _ = main.eval("window.location.reload();");
        }),
        "for_you" | "following" | "friends" | "explore" | "live" | "messages" | "upload" => {
            with_restored_main(app, |main| {
                let url = crate::commands::navigation::feed_url(id);
                let _ = main.eval(format!("window.location.href = '{url}';"));
            });
        }
        "toggle_play" => {
            eval_restored_helper(app, "togglePlayPause", "window.togglePlayPause();", false);
        }
        "next_video" => eval_restored_helper(
            app,
            "scrollFeedBy",
            "window.scrollFeedBy(window.innerHeight * 0.85);",
            false,
        ),
        "prev_video" => eval_restored_helper(
            app,
            "scrollFeedBy",
            "window.scrollFeedBy(-window.innerHeight * 0.85);",
            false,
        ),
        "seek_back" => eval_restored_helper(app, "seekBy", "window.seekBy(-5);", false),
        "seek_forward" => eval_restored_helper(app, "seekBy", "window.seekBy(5);", false),
        "toggle_mute" => eval_restored_helper(app, "toggleMute", "window.toggleMute();", false),
        "toggle_autoscroll" => {
            eval_restored_helper(app, "toggleAutoScroll", "window.toggleAutoScroll();", false);
        }
        "toggle_pip" => eval_restored_helper(app, "togglePip", "window.togglePip();", false),
        "speed_10" | "speed_15" | "speed_20" => {
            let rate = match id {
                "speed_15" => "1.5",
                "speed_20" => "2.0",
                _ => "1.0",
            };
            eval_restored_helper(
                app,
                "setPlaybackRate",
                &format!("window.setPlaybackRate({rate});"),
                false,
            );
        }
        "open_downloader" => handle_open_downloader(app),
        "copy_url" => eval_restored_helper(app, "copyCurrentUrl", "window.copyCurrentUrl();", true),
        "capture_frame" => {
            eval_restored_helper(app, "captureFrame", "window.captureFrame();", true);
        }
        "autostart" => handle_autostart(app, autostart),
        "clear_cache" => with_restored_main(app, |main| {
            let _ = main.eval(CLEAR_CACHE_JS);
        }),
        "about" => with_restored_main(app, |main| {
            let _ = main.eval(about_modal_script());
        }),
        "quit" => {
            #[cfg(windows)]
            crate::audio::sync(crate::audio::Mode::Release);
            app.exit(0);
        }
        _ => {}
    }
}

pub fn setup_tray(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    if TRAY_CREATED.swap(true, Ordering::AcqRel) {
        return Ok(());
    }

    let build_result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let bundle = build_tray_menu(app)?;
        sync_menu_state(app, &bundle.always_top, &bundle.autostart);

        let always_top = bundle.always_top;
        let autostart = bundle.autostart;
        let tray_icon = app.default_window_icon().cloned().ok_or_else(|| {
            std::io::Error::other(
                "Default application icon is missing from Tauri bundle configuration",
            )
        })?;

        let _tray = TrayIconBuilder::with_id(TRAY_ICON_ID)
            .icon(tray_icon)
            .menu(&bundle.menu)
            .show_menu_on_left_click(false)
            .tooltip("TikTok-Lyte trên máy tính")
            .on_menu_event(move |app, event| {
                handle_tray_menu_event(app, event.id.as_ref(), &always_top, &autostart);
            })
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    toggle_all_windows(tray.app_handle());
                }
            })
            .build(app)?;

        Ok(())
    })();

    if build_result.is_err() {
        TRAY_CREATED.store(false, Ordering::Release);
    }

    build_result
}
