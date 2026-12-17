//! WebView2 sleep for the hidden TikTok-Lyte window (Windows only).
//!
//! When the window is minimized or hidden, the page is put into WebView2's
//! suspended state and the memory target is lowered, which releases most of the
//! renderer memory. Restoring resumes the page and returns the target to normal.
//! Every call is best effort: a failure leaves the page running, as before.
//!
//! Per-window sleeping state is tracked by the caller (`set_page_sleep` in
//! lib.rs, keyed by window label) so repeated hide/show events never stack
//! TrySuspend/Resume calls. This function only performs the COM work and must
//! run on the WebView2/UI thread (Tauri's `with_webview` marshals it there).

use tauri::webview::PlatformWebview;
use webview2_com::{
    Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    },
    TrySuspendCompletedHandler,
};
use windows::core::Interface;

/// Sleep (`true`) or wake (`false`) the page behind this webview.
pub fn set_sleeping(webview: &PlatformWebview, sleeping: bool) {
    unsafe {
        let Ok(core) = webview.controller().CoreWebView2() else {
            return;
        };
        if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
            if sleeping {
                let handler = TrySuspendCompletedHandler::create(Box::new(|_error, _suspended| {
                    #[cfg(debug_assertions)]
                    eprintln!("[TikTok-Lyte] Page suspend: hr={_error:?} suspended={_suspended:?}");
                    Ok(())
                }));
                if let Err(_err) = core3.TrySuspend(&handler) {
                    #[cfg(debug_assertions)]
                    eprintln!("[TikTok-Lyte] TrySuspend call failed: {_err:?}");
                }
            } else if let Err(_err) = core3.Resume() {
                #[cfg(debug_assertions)]
                eprintln!("[TikTok-Lyte] Resume call failed: {_err:?}");
            }
        }
        // ICoreWebView2_19 is independent: older WebView2 runtimes may lack it,
        // but TrySuspend/Resume above must still work for them.
        if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
            let level = if sleeping {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            if let Err(_err) = core19.SetMemoryUsageTargetLevel(level) {
                #[cfg(debug_assertions)]
                eprintln!("[TikTok-Lyte] SetMemoryUsageTargetLevel failed: {_err:?}");
            }
        }
    }
}

/// Trim physical working-set pages across the host app and descendant
/// `msedgewebview2.exe` processes once windows are suspended in the tray.
pub fn trim_process_tree_working_set() {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA,
    };

    for pid in crate::audio::app_process_tree_pids() {
        if pid == 0 {
            continue;
        }
        unsafe {
            if let Ok(handle) = OpenProcess(
                PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                pid,
            ) {
                let _ = EmptyWorkingSet(handle);
                let _ = CloseHandle(handle);
            }
        }
    }
}
