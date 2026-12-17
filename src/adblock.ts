// Sponsored-content filtering, ported from the legacy Electron build
// (src/main/adblock.js + src/preload/adblock.js).
//
// Tauri page-world ad filtering is intentionally DOM/CSS-only.
// Never wrap fetch/XHR or rewrite TikTok API responses: those APIs also drive
// account actions (follow/unfollow), authentication, and other app state.
// This follows the non-invasive approach used by TikTok-Now's network cache
// hook: observe-only network hooks are acceptable; response mutation is not.

const LABEL_WORDS =
  /^(?:sponsored|promoted|advertisement|ad|paid partnership|sponsored post|promoted post)$/i;

const CARD_SELECTOR = [
  '[data-e2e="recommend-list-item-container"]',
  '[data-e2e="search-card-container"]',
  '[data-e2e="user-post-item"]',
  '[data-e2e="video-card"]',
  'article[data-e2e]',
  'div[class*="DivItemContainer"]',
  'div[class*="DivVideoCard"]',
].join(",");

const LABEL_SELECTOR = [
  '[data-e2e$="-ad"]',
  '[data-e2e*="ad-"]',
  '[data-e2e*="-ad-"]',
  '[data-e2e*="ads-"]',
  '[data-e2e*="promoted"]',
  '[data-e2e*="sponsor"]',
  '[class*="AdLabel"]',
  '[class*="ad-label"]',
  '[class*="Sponsored"]',
  '[class*="sponsored"]',
  '[aria-label*="Sponsored" i]',
].join(",");

const hiddenCards = new WeakSet<Element>();

function cardOf(node: Element | null): Element | null {
  try {
    return node?.closest(CARD_SELECTOR) ?? null;
  } catch {
    return null;
  }
}

function isLabel(node: Element): boolean {
  if (node.children.length > 0) return false;
  const text = (node.textContent || "").replace(/\s+/g, " ").trim();
  return text.length > 0 && text.length <= 24 && LABEL_WORDS.test(text);
}

function hideCard(card: Element): boolean {
  if (hiddenCards.has(card)) return false;
  hiddenCards.add(card);
  (card as HTMLElement).style.setProperty("display", "none", "important");
  return true;
}

function sweepAdCards(): number {
  let removed = 0;

  for (const marker of document.querySelectorAll(LABEL_SELECTOR)) {
    const card = cardOf(marker);
    if (card && hideCard(card)) removed += 1;
  }

  for (const card of document.querySelectorAll(CARD_SELECTOR)) {
    if (hiddenCards.has(card)) continue;
    const nodes = card.querySelectorAll("span, p, strong, div");
    let labelled = false;
    for (let i = 0; i < nodes.length; i++) {
      if (isLabel(nodes[i])) {
        labelled = true;
        break;
      }
    }
    if (labelled && hideCard(card)) removed += 1;
  }

  return removed;
}

// Cosmetic rules hide clearly identified ad containers.
const ADBLOCK_CSS = `
[data-e2e="ad-banner"],
[data-e2e="ad-card"],
[data-e2e="ad-container"],
[data-e2e="ads-container"],
[data-e2e="sidebar-ad"],
[data-e2e="in-feed-ad"],
[data-e2e="search-ad-card"],
[data-e2e="promoted-video"],
[data-e2e="promoted-search-card"],
[data-e2e="video-card-ad-label"],
[class*="DivAdBanner"],
[class*="DivAdContainer"],
[class*="DivAdWrapper"],
[class*="DivAds"],
[class*="AdBanner"],
[class*="AdContainer"],
[class*="ad-banner"],
[class*="ad-container"],
[class*="ads-container"],
[class*="sponsored-post"],
[class*="SponsoredPost"],
[aria-label*="Sponsored" i],
iframe[src*="doubleclick.net"],
iframe[src*="googlesyndication.com"],
iframe[src*="googleadservices.com"],
iframe[src*="amazon-adsystem.com"] {
  display: none !important;
}
`;

let installed = false;

export function installAdblock(enabled = true): void {
  if (!enabled || installed || !/^https?:$/.test(location.protocol)) return;
  installed = true;

  // Cosmetic rules: hide clearly labeled sponsored/ad containers.
  const injectCss = (): void => {
    if (document.getElementById("tiktok-lyte-adblock-css")) return;
    const style = document.createElement("style");
    style.id = "tiktok-lyte-adblock-css";
    style.textContent = ADBLOCK_CSS;
    (document.head || document.documentElement)?.appendChild(style);
  };
  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", injectCss, { once: true });
  } else {
    injectCss();
  }

  // Network requests and responses are left completely untouched.
  // Follow/unfollow, profile, auth, and feed API behavior remains TikTok-owned.

  // --- DOM sweep: hide sponsored cards that slipped through ---------------
  const startDom = (): void => {
    if (!document.documentElement) return;
    let lastSweep = 0;
    const sweepThrottled = (): number => {
      // TikTok mutates the DOM constantly; a full document scan on every
      // mutation batch is the hot path. Cap sweeps to ~1/sec; filtering is
      // cosmetic and must remain completely separate from TikTok's API.
      const now = Date.now();
      if (now - lastSweep < 900) return 0;
      lastSweep = now;
      return sweepAdCards();
    };
    sweepThrottled();
    let timer: number | null = null;
    const warmupTimers: number[] = [];
    let adObserver: MutationObserver | null = null;
    const schedule = (): void => {
      if (timer !== null) return;
      timer = window.setTimeout(() => {
        timer = null;
        sweepThrottled();
      }, 250);
    };
    const onMutations = (mutations: MutationRecord[]): void => {
      if (timer !== null) return;
      for (let i = 0; i < mutations.length; i++) {
        const added = mutations[i].addedNodes;
        for (let j = 0; j < added.length; j++) {
          if (added[j] instanceof Element) {
            schedule();
            return;
          }
        }
      }
    };
    try {
      adObserver = new MutationObserver(onMutations);
      adObserver.observe(document.documentElement, {
        childList: true,
        subtree: true,
      });
    } catch {
      // ignore
    }
    warmupTimers.push(window.setTimeout(schedule, 1000));
    warmupTimers.push(window.setTimeout(schedule, 3000));
    warmupTimers.push(window.setTimeout(schedule, 8000));
    window.addEventListener(
      "beforeunload",
      () => {
        adObserver?.disconnect();
        adObserver = null;
        if (timer !== null) {
          window.clearTimeout(timer);
          timer = null;
        }
        for (const id of warmupTimers.splice(0)) {
          window.clearTimeout(id);
        }
      },
      { once: true }
    );
  };

  if (document.documentElement) startDom();
  else document.addEventListener("DOMContentLoaded", startDom, { once: true });
}
