// TikTok-Lyte — floating HUD pill injected into tiktok.com.
// Exactly ONE control exists per window: #tiktok-lyte-hud, fixed bottom-right.
// Click resolves the video actually playing in the viewport and hands off to
// the TikTok-Lyte downloader bridge (window.__tiktoklyteTools.openDownloader),
// which opens the native downloader window with quality selection.

const HUD_ID = "tiktok-lyte-hud";
const HUD_STYLE_ID = "tiktok-lyte-hud-style";

const CYAN = "#00f2ea";
const PINK = "#ff0050";
const EMERALD = "#10d9a0";

const CSS = `
#${HUD_ID} {
  position: fixed;
  bottom: 24px;
  right: 24px;
  z-index: 2147483647;
  display: flex;
  align-items: center;
  gap: 9px;
  height: 46px;
  padding: 0 18px 0 14px;
  border: none;
  border-radius: 999px;
  cursor: pointer;
  font-family: "Segoe UI", system-ui, -apple-system, sans-serif;
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: #fff;
  background:
    linear-gradient(rgba(10, 10, 14, 0.72), rgba(10, 10, 14, 0.72)) padding-box,
    linear-gradient(120deg, ${CYAN}, ${PINK}) border-box;
  border: 1.5px solid transparent;
  box-shadow:
    0 6px 24px rgba(0, 0, 0, 0.5),
    0 0 0 1px rgba(255, 255, 255, 0.04) inset,
    0 0 18px rgba(0, 242, 234, 0.12);
  backdrop-filter: blur(16px) saturate(1.4);
  -webkit-backdrop-filter: blur(16px) saturate(1.4);
  transition: transform 0.16s ease, box-shadow 0.2s ease;
  user-select: none;
  -webkit-user-select: none;
}
#${HUD_ID}::before {
  content: "";
  position: absolute;
  inset: -1.5px;
  border-radius: inherit;
  padding: 1.5px;
  background: linear-gradient(120deg, ${CYAN}, ${PINK});
  -webkit-mask: linear-gradient(#fff 0 0) content-box, linear-gradient(#fff 0 0);
  -webkit-mask-composite: xor;
  mask-composite: exclude;
  opacity: 0.55;
  pointer-events: none;
}
#${HUD_ID}:hover {
  transform: scale(1.04);
  box-shadow:
    0 8px 30px rgba(0, 0, 0, 0.55),
    0 0 22px rgba(0, 242, 234, 0.35),
    0 0 22px rgba(255, 0, 80, 0.28);
}
#${HUD_ID}:active { transform: scale(0.97); }
#${HUD_ID}.tt-lyte-busy { cursor: wait; }
#${HUD_ID}.tt-lyte-ok {
  background:
    linear-gradient(rgba(6, 26, 22, 0.78), rgba(6, 26, 22, 0.78)) padding-box,
    linear-gradient(120deg, ${EMERALD}, ${CYAN}) border-box;
  box-shadow: 0 6px 24px rgba(0, 0, 0, 0.5), 0 0 22px rgba(16, 217, 160, 0.4);
}
#${HUD_ID} .tt-lyte-icon { display: flex; flex: none; }
#${HUD_ID} .tt-lyte-icon svg { width: 18px; height: 18px; }
#${HUD_ID} .tt-lyte-label {
  white-space: nowrap;
  transition: opacity 0.15s ease;
}
#${HUD_ID} .tt-lyte-spinner {
  display: none;
  width: 16px;
  height: 16px;
  flex: none;
  border-radius: 50%;
  border: 2px solid rgba(255, 255, 255, 0.25);
  border-top-color: ${CYAN};
  border-right-color: ${PINK};
  animation: tt-lyte-spin 0.7s linear infinite;
}
#${HUD_ID}.tt-lyte-busy .tt-lyte-spinner { display: block; }
#${HUD_ID}.tt-lyte-busy .tt-lyte-icon { display: none; }
@keyframes tt-lyte-spin { to { transform: rotate(360deg); } }
/* Never allow per-card download buttons to render (legacy matrix bug). */
.ttnow-download-btn { display: none !important; }
`;

const ICON_DOWNLOAD =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>';
const ICON_CHECK =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>';

const LABEL_IDLE = "Tải video";
const LABEL_BUSY = "Đang tải...";
const LABEL_DONE = "Đã lưu ✓";
const LABEL_NONE = "Không có video";

interface TiktokLyteTools {
  openDownloader?: (
    initialUrl: string | null,
    targetMedia: Element | null,
    stage: Element | null
  ) => Promise<boolean> | boolean;
}

declare global {
  interface Window {
    __tiktoklyteTools?: TiktokLyteTools;
  }
}

function ensureStyles(): void {
  if (document.getElementById(HUD_STYLE_ID)) return;
  const style = document.createElement("style");
  style.id = HUD_STYLE_ID;
  style.textContent = CSS;
  (document.head || document.documentElement).appendChild(style);
}

function ensureHud(): HTMLButtonElement {
  const existing = document.getElementById(HUD_ID);
  if (existing instanceof HTMLButtonElement) return existing;

  const hud = document.createElement("button");
  hud.id = HUD_ID;
  hud.type = "button";
  hud.title = "Tải video đang phát";
  hud.setAttribute("aria-label", "Download playing video");
  hud.innerHTML =
    `<span class="tt-lyte-spinner" aria-hidden="true"></span>` +
    `<span class="tt-lyte-icon">${ICON_DOWNLOAD}</span>` +
    `<span class="tt-lyte-label">${LABEL_IDLE}</span>`;
  hud.addEventListener("click", (event) => {
    event.preventDefault();
    event.stopPropagation();
    void activate();
  });
  document.body.appendChild(hud);
  return hud;
}

function setState(
  hud: HTMLButtonElement,
  state: "idle" | "busy" | "ok" | "none",
  label?: string
): void {
  hud.classList.toggle("tt-lyte-busy", state === "busy");
  hud.classList.toggle("tt-lyte-ok", state === "ok");
  const labelEl = hud.querySelector<HTMLElement>(".tt-lyte-label");
  const iconEl = hud.querySelector<HTMLElement>(".tt-lyte-icon");
  if (labelEl) {
    labelEl.textContent =
      label ??
      (state === "busy"
        ? LABEL_BUSY
        : state === "ok"
          ? LABEL_DONE
          : state === "none"
            ? LABEL_NONE
            : LABEL_IDLE);
  }
  if (iconEl) {
    iconEl.innerHTML = state === "ok" ? ICON_CHECK : ICON_DOWNLOAD;
  }
}

function isInViewport(el: Element): boolean {
  const rect = el.getBoundingClientRect();
  return (
    rect.width > 0 &&
    rect.height > 0 &&
    rect.bottom > 0 &&
    rect.right > 0 &&
    rect.top < window.innerHeight &&
    rect.left < window.innerWidth
  );
}

function findPlayingVideo(): HTMLVideoElement | null {
  const candidates = Array.from(document.querySelectorAll("video")).filter(
    (v) => !v.paused && !v.ended && v.readyState > 1 && isInViewport(v)
  );
  if (!candidates.length) return null;
  // Prefer the largest visible frame — that is the video the user is watching.
  candidates.sort((a, b) => {
    const ra = a.getBoundingClientRect();
    const rb = b.getBoundingClientRect();
    return rb.width * rb.height - ra.width * ra.height;
  });
  return candidates[0];
}

let busy = false;

async function activate(): Promise<void> {
  const hud = document.getElementById(HUD_ID);
  if (!(hud instanceof HTMLButtonElement) || busy) return;

  const tools = window.__tiktoklyteTools;
  const video = findPlayingVideo();
  if (!tools || typeof tools.openDownloader !== "function" || !video) {
    setState(hud, "none");
    window.setTimeout(() => {
      if (!busy) setState(hud, "idle");
    }, 1600);
    return;
  }

  busy = true;
  setState(hud, "busy");
  try {
    // Hand the post container as `stage` too — it widens URL/id/payload
    // detection inside the downloader bridge (feed items have no /video/ link).
    const stage = video.closest(
      'article, [data-e2e="recommend-list-item-container"], [data-e2e="browse-video"], [data-e2e="user-post-item"], [class*="DivItemContainer"], [class*="DivBrowserModeContainer"]'
    );
    const opened = await tools.openDownloader(null, video, stage);
    setState(hud, opened ? "ok" : "none");
  } catch {
    setState(hud, "none");
  }
  busy = false;
  // Auto-revert to idle after the confirmation beat.
  window.setTimeout(() => {
    if (!busy) setState(hud, "idle");
  }, 2000);
}

export function installDownloadButton(): void {
  if (typeof document === "undefined") return;
  const mount = (): void => {
    ensureStyles();
    ensureHud();
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", mount, { once: true });
  } else {
    mount();
  }

  document.addEventListener(
    "keydown",
    (event) => {
      const mod = navigator.platform.includes("Mac")
        ? event.metaKey
        : event.ctrlKey;
      if (
        mod &&
        event.shiftKey &&
        !event.altKey &&
        event.key.toLowerCase() === "d"
      ) {
        event.preventDefault();
        void activate();
      }
    },
    true
  );
}
