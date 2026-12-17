// TikTok-Lyte — floating HUD button injected into tiktok.com.
// Anchored to the top-right corner of the active video/photo stage container
// (avoiding TikTok's right action rail and visible Comments drawer) with a
// safe fixed top-right fallback when no stage is visible.

const HUD_ID = "tiktok-lyte-hud";
const HUD_STYLE_ID = "tiktok-lyte-hud-style";

const CYAN = "#00f2ea";
const PINK = "#ff0050";
const EMERALD = "#10d9a0";

const CSS = `
#${HUD_ID} {
  position: fixed;
  top: 76px;
  right: 24px;
  z-index: 2147483647;
  display: flex;
  align-items: center;
  gap: 9px;
  height: 44px;
  padding: 0 16px 0 13px;
  border-radius: 999px;
  cursor: pointer;
  font-family: "Segoe UI", system-ui, -apple-system, sans-serif;
  font-size: 13px;
  font-weight: 600;
  letter-spacing: 0.02em;
  color: #fff;
  background:
    linear-gradient(rgba(10, 10, 14, 0.78), rgba(10, 10, 14, 0.78)) padding-box,
    linear-gradient(120deg, ${CYAN}, ${PINK}) border-box;
  border: 1.5px solid transparent;
  box-shadow:
    0 6px 24px rgba(0, 0, 0, 0.5),
    0 0 0 1px rgba(255, 255, 255, 0.04) inset,
    0 0 18px rgba(0, 242, 234, 0.14);
  backdrop-filter: blur(16px) saturate(1.4);
  -webkit-backdrop-filter: blur(16px) saturate(1.4);
  transition: transform 0.16s ease, box-shadow 0.2s ease, top 0.12s ease-out, left 0.12s ease-out;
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
    linear-gradient(rgba(6, 26, 22, 0.82), rgba(6, 26, 22, 0.82)) padding-box,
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
`;

const ICON_DOWNLOAD =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><polyline points="7 10 12 15 17 10"/><line x1="12" y1="15" x2="12" y2="3"/></svg>';
const ICON_CHECK =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"/></svg>';

type HudState = "idle" | "busy" | "ok" | "none";

const LABELS: Record<HudState, string> = {
  idle: "Tải bài đăng",
  busy: "Đang tải...",
  ok: "Đã lưu ✓",
  none: "Không tìm thấy",
};

const POST_CONTAINER_SELECTOR =
  'article, [data-e2e="recommend-list-item-container"], [data-e2e="browse-video"], [data-e2e="user-post-item"], [class*="DivItemContainer"], [class*="DivBrowserModeContainer"]';

const COMMENT_DRAWER_SELECTOR =
  '[data-e2e="comment-container"], [data-e2e="browse-comment-container"], [class*="DivCommentListContainer"], [class*="DivCommentContainer"]';

const ACTION_RAIL_SELECTOR =
  '[class*="DivActionItemContainer"], [data-e2e="browse-like-icon"], [data-e2e="like-icon"], [data-e2e="comment-icon"]';

let busy = false;
let revertTimer: number | undefined;
let positionRaf: number | undefined;
let domObserver: MutationObserver | null = null;
let cleanupBound = false;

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
  hud.title = "Tải bài đăng hiện tại";
  hud.setAttribute("aria-label", "Tải bài đăng hiện tại");
  hud.innerHTML =
    `<span class="tt-lyte-spinner" aria-hidden="true"></span>` +
    `<span class="tt-lyte-icon">${ICON_DOWNLOAD}</span>` +
    `<span class="tt-lyte-label">${LABELS.idle}</span>`;
  hud.addEventListener("click", (event) => {
    event.preventDefault();
    event.stopPropagation();
    void activateDownload();
  });
  document.body.appendChild(hud);
  return hud;
}

function setState(hud: HTMLButtonElement, state: HudState): void {
  hud.classList.toggle("tt-lyte-busy", state === "busy");
  hud.classList.toggle("tt-lyte-ok", state === "ok");
  const labelEl = hud.querySelector<HTMLElement>(".tt-lyte-label");
  const iconEl = hud.querySelector<HTMLElement>(".tt-lyte-icon");
  if (labelEl) labelEl.textContent = LABELS[state];
  if (iconEl) iconEl.innerHTML = state === "ok" ? ICON_CHECK : ICON_DOWNLOAD;
  schedulePositionUpdate();
}

function revertToIdle(hud: HTMLButtonElement, delayMs: number): void {
  if (revertTimer !== undefined) window.clearTimeout(revertTimer);
  revertTimer = window.setTimeout(() => {
    revertTimer = undefined;
    if (!busy) setState(hud, "idle");
  }, delayMs);
}

function visibleIntersectionArea(el: Element): number {
  const rect = el.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return 0;
  const left = Math.max(0, rect.left);
  const top = Math.max(0, rect.top);
  const right = Math.min(window.innerWidth, rect.right);
  const bottom = Math.min(window.innerHeight, rect.bottom);
  if (right <= left || bottom <= top) return 0;
  return (right - left) * (bottom - top);
}

function isPostImageCandidate(img: Element): img is HTMLImageElement {
  if (!(img instanceof HTMLImageElement) || !img.isConnected) return false;
  const src = img.currentSrc || img.src || "";
  if (!src || src.startsWith("data:") || img.getAttribute("aria-hidden") === "true") {
    return false;
  }
  if (
    img.closest(
      'header, nav, [class*="Comment"], [class*="SideNav"], [class*="Avatar"], [data-e2e*="avatar"], #__tiktoklyte_about'
    )
  ) {
    return false;
  }
  if (!img.closest('main, [role="dialog"], [class*="DivBrowserModeContainer"]')) {
    return false;
  }
  const style = getComputedStyle(img);
  if (style.display === "none" || style.visibility === "hidden" || style.opacity === "0") {
    return false;
  }
  const nw = img.naturalWidth || 0;
  const nh = img.naturalHeight || 0;
  if (nw > 0 && (nw < 160 || nh < 160)) return false;
  const rect = img.getBoundingClientRect();
  return rect.width >= 180 && rect.height >= 150 && visibleIntersectionArea(img) > 0;
}

function findActiveMedia(): Element | null {
  const videos = document.querySelectorAll("video");
  let bestPlaying: HTMLVideoElement | null = null;
  let bestPlayingArea = 0;
  let bestVisible: HTMLVideoElement | null = null;
  let bestVisibleArea = 0;

  for (let i = 0; i < videos.length; i++) {
    const v = videos[i];
    const area = visibleIntersectionArea(v);
    if (area <= 0) continue;
    if (!v.paused && !v.ended && v.readyState > 1) {
      if (area > bestPlayingArea) {
        bestPlayingArea = area;
        bestPlaying = v;
      }
    } else if (v.readyState > 0 && area > bestVisibleArea) {
      bestVisibleArea = area;
      bestVisible = v;
    }
  }
  if (bestPlaying) return bestPlaying;
  if (bestVisible) return bestVisible;

  const images = document.querySelectorAll("img");
  let bestImg: HTMLImageElement | null = null;
  let bestImgArea = 0;
  for (let i = 0; i < images.length; i++) {
    const img = images[i];
    if (!isPostImageCandidate(img)) continue;
    const area = visibleIntersectionArea(img);
    if (area > bestImgArea) {
      bestImgArea = area;
      bestImg = img;
    }
  }
  return bestImg;
}

function updateHudPosition(): void {
  const hud = document.getElementById(HUD_ID);
  if (!(hud instanceof HTMLButtonElement)) return;

  const media = findActiveMedia();
  if (!media) {
    hud.style.top = "76px";
    hud.style.left = "auto";
    hud.style.right = "24px";
    return;
  }

  const stage = media.closest(POST_CONTAINER_SELECTOR) || media.parentElement;
  const mediaRect = media.getBoundingClientRect();
  const stageRect = stage ? stage.getBoundingClientRect() : mediaRect;

  const baseRect =
    mediaRect.width >= 200 && mediaRect.height >= 150 ? mediaRect : stageRect;
  let rightEdge = Math.min(baseRect.right, window.innerWidth - 16);
  const topEdge = Math.max(baseRect.top, 60);

  if (stage) {
    const drawers = stage.querySelectorAll(COMMENT_DRAWER_SELECTOR);
    for (const drawer of drawers) {
      if (visibleIntersectionArea(drawer) <= 0) continue;
      const dr = drawer.getBoundingClientRect();
      if (dr.left > baseRect.left + 180 && dr.left < rightEdge + 24) {
        rightEdge = Math.min(rightEdge, dr.left - 12);
      }
    }

    const rails = stage.querySelectorAll(ACTION_RAIL_SELECTOR);
    for (const rail of rails) {
      if (visibleIntersectionArea(rail) <= 0) continue;
      const rr = rail.getBoundingClientRect();
      const overlapsTop = rr.top < topEdge + 72 && rr.bottom > topEdge;
      if (overlapsTop && rr.left > baseRect.left + 160 && rr.left < rightEdge + 12) {
        rightEdge = Math.min(rightEdge, rr.left - 12);
      }
    }
  }

  const hudRect = hud.getBoundingClientRect();
  const hudWidth = hudRect.width > 0 ? hudRect.width : 144;
  const hudHeight = hudRect.height > 0 ? hudRect.height : 44;

  const left = Math.max(
    16,
    Math.min(rightEdge - hudWidth - 12, window.innerWidth - hudWidth - 16)
  );
  const top = Math.max(
    72,
    Math.min(topEdge + 12, window.innerHeight - hudHeight - 16)
  );

  hud.style.right = "auto";
  hud.style.left = `${Math.round(left)}px`;
  hud.style.top = `${Math.round(top)}px`;
}

function schedulePositionUpdate(): void {
  if (positionRaf !== undefined) return;
  positionRaf = window.requestAnimationFrame(() => {
    positionRaf = undefined;
    try {
      updateHudPosition();
    } catch {
      // Layout measurements can fail during transient DOM detachments.
    }
  });
}

export async function activateDownload(): Promise<void> {
  const hud = document.getElementById(HUD_ID);
  if (!(hud instanceof HTMLButtonElement) || busy) return;

  const tools = window.__tiktoklyteTools;
  const media = findActiveMedia();
  if (!tools || typeof tools.openDownloader !== "function" || !media) {
    setState(hud, "none");
    revertToIdle(hud, 1600);
    return;
  }

  busy = true;
  setState(hud, "busy");
  try {
    const stage = media.closest(POST_CONTAINER_SELECTOR) || media.parentElement;
    const opened = await tools.openDownloader(null, media, stage);
    setState(hud, opened ? "ok" : "none");
  } catch {
    setState(hud, "none");
  } finally {
    busy = false;
  }
  revertToIdle(hud, 2000);
}

export function installDownloadButton(): void {
  if (typeof document === "undefined") return;
  const mount = (): void => {
    ensureStyles();
    ensureHud();
    schedulePositionUpdate();
    if (cleanupBound) return;
    cleanupBound = true;

    const onViewportChange = (): void => schedulePositionUpdate();
    const hasElementNode = (nodes: NodeList): boolean => {
      for (let i = 0; i < nodes.length; i++) {
        if (nodes[i] instanceof Element) return true;
      }
      return false;
    };
    const onDomMutation = (mutations: MutationRecord[]): void => {
      if (positionRaf !== undefined) return;
      const hud = document.getElementById(HUD_ID);
      for (let i = 0; i < mutations.length; i++) {
        const m = mutations[i];
        if (hud && (m.target === hud || hud.contains(m.target))) continue;
        if (hasElementNode(m.addedNodes) || hasElementNode(m.removedNodes)) {
          schedulePositionUpdate();
          return;
        }
      }
    };
    window.addEventListener("scroll", onViewportChange, { capture: true, passive: true });
    window.addEventListener("resize", onViewportChange, { passive: true });

    if (document.documentElement) {
      domObserver = new MutationObserver(onDomMutation);
      domObserver.observe(document.documentElement, { childList: true, subtree: true });
    }

    window.addEventListener(
      "beforeunload",
      () => {
        window.removeEventListener("scroll", onViewportChange, true);
        window.removeEventListener("resize", onViewportChange);
        domObserver?.disconnect();
        domObserver = null;
        if (revertTimer !== undefined) {
          window.clearTimeout(revertTimer);
          revertTimer = undefined;
        }
        if (positionRaf !== undefined) {
          window.cancelAnimationFrame(positionRaf);
          positionRaf = undefined;
        }
      },
      { once: true }
    );
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", mount, { once: true });
  } else {
    mount();
  }
}
