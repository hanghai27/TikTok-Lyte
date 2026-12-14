// Page-injection entry — bundled by vite.inject.config.ts into
// src-tauri/inject.js and embedded via include_str! in lib.rs.
//
// Runs inside https://www.tiktok.com on every page load. Currently provides:
//   - adblock (JSON feed scrub + sponsored-card sweep + cosmetic CSS),
//     gated by the `adblock` setting
//   - single floating HUD download button (bottom-right) -> native downloader
//   - Ctrl+, (settings) and Ctrl+Shift+D (download) shortcuts
//
// NOTE: the downloader/probe engine lives in frontend/tiktok-tools.js
// and is reached via window.__tiktoklyteTools.

import { invoke } from "@tauri-apps/api/core";
import { installAdblock } from "./adblock";
import { activateDownload, installDownloadButton } from "./download-button";

declare global {
  interface Window {
    __tiktoklyteInjectEntryInstalled?: boolean;
  }
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  const tag = target.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
}

function isMac(): boolean {
  return /mac/i.test(navigator.platform || navigator.userAgent);
}

// TikTok renders <picture><source src="..."> — `src` is invalid on <source>
// (only `srcset` is honored) so the browser ignores it and logs a console
// warning. Mirror the attribute so the picture actually resolves.
function fixPictureSources(root: ParentNode = document): void {
  const sources = root.querySelectorAll?.("picture > source[src]:not([srcset])");
  sources?.forEach((el) => {
    const src = el.getAttribute("src");
    if (src) el.setAttribute("srcset", src);
  });
}

let pictureFixTimer: number | undefined;
function schedulePictureFix(): void {
  if (pictureFixTimer !== undefined) return;
  pictureFixTimer = window.setTimeout(() => {
    pictureFixTimer = undefined;
    try {
      fixPictureSources();
    } catch {
      // cosmetic only
    }
  }, 400);
}

function installPictureSourceFix(): void {
  fixPictureSources();
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => fixPictureSources(), { once: true });
  }
  // TikTok mutates the feed constantly — batch fixes instead of per-mutation.
  const root = document.documentElement || document;
  new MutationObserver(schedulePictureFix).observe(root, {
    childList: true,
    subtree: true,
  });
}

if (!window.__tiktoklyteInjectEntryInstalled) {
  window.__tiktoklyteInjectEntryInstalled = true;

  // Adblock honors the persisted setting; default is ON when unreadable.
  void invoke<Record<string, unknown>>("settings_get")
    .then((settings) => installAdblock(settings?.adblock !== false))
    .catch(() => installAdblock());

  try {
    installDownloadButton();
  } catch {
    // HUD is best-effort; never break page bootstrap over it.
  }

  try {
    installPictureSourceFix();
  } catch {
    // cosmetic only
  }

  // Single shortcut listener: Ctrl/Cmd+, -> settings, Ctrl/Cmd+Shift+D -> download.
  document.addEventListener(
    "keydown",
    (event) => {
      if (event.repeat || event.altKey) return;
      const mod = isMac() ? event.metaKey : event.ctrlKey;
      if (!mod) return;

      // Settings uses the same native popup-window flow as Downloader.
      // Match the physical comma key so Ctrl+, works regardless of keyboard layout.
      if (!event.shiftKey && (event.code === "Comma" || event.key === ",")) {
        event.preventDefault();
        event.stopPropagation();
        void invoke("open_settings").catch(() => {});
        return;
      }

      if (isEditableTarget(event.target)) return;
      if (event.shiftKey && event.key.toLowerCase() === "d") {
        event.preventDefault();
        void activateDownload();
      }
    },
    true
  );
}
