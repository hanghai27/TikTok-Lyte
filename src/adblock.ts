// Ad & tracker filtering, ported from the legacy Electron build
// (src/main/adblock.js + src/preload/adblock.js).
//
// The Electron version had two layers:
//   1. session.webRequest host/path blocking  -> NOT portable: Tauri v2 has no
//      webRequest API for remote pages.
//   2. Page-world hook: JSON feed scrubbing + sponsored-card DOM sweep +
//      cosmetic CSS -> fully portable, implemented here.
//
// Filtering is deliberately data-shape based (isAd/adInfo fields), never
// selector based: TikTok changes class names constantly but the item payload
// keeps stable ad markers.

const LABEL_WORDS =
  /^(?:sponsored|promoted|advertisement|ad|paid partnership|sponsored post|promoted post)$/i;

interface AdStats {
  feed: number;
  cards: number;
}

const stats: AdStats = { feed: 0, cards: 0 };

function isAdRecord(value: unknown): boolean {
  if (!value || typeof value !== "object" || Array.isArray(value)) return false;
  const record = value as Record<string, unknown>;

  const flags = [
    "isAd",
    "is_ad",
    "isAds",
    "is_ads",
    "isAdItem",
    "is_ad_item",
    "isPromoted",
    "is_promoted",
    "isSponsored",
    "is_sponsored",
    "isCommerceAd",
    "is_commerce_ad",
    "isEcomAd",
    "is_ecom_ad",
    "isLiveAd",
    "is_live_ad",
    "isPgcAd",
    "is_pgc_ad",
  ];
  for (const key of flags) {
    if (record[key] === true || record[key] === 1) return true;
  }

  const metadata = [
    "adInfo",
    "ad_info",
    "adItem",
    "ad_item",
    "adData",
    "ad_data",
    "promotionInfo",
    "promotion_info",
    "sponsorInfo",
    "sponsor_info",
  ];
  for (const key of metadata) {
    const nested = record[key];
    if (nested && typeof nested === "object" && Object.keys(nested).length > 0) {
      return true;
    }
  }

  const itemType = record.itemType ?? record.type;
  if (typeof itemType === "string" && /^(?:ad|promoted|sponsored)$/i.test(itemType)) {
    return true;
  }

  return false;
}

// Removes promoted records from every array in a parsed JSON payload.
function scrubAds(root: unknown): number {
  let removed = 0;
  const seen = new Set<unknown>();

  const visit = (node: unknown): void => {
    if (!node || typeof node !== "object") return;
    if (seen.has(node)) return;
    seen.add(node);

    if (Array.isArray(node)) {
      for (let i = node.length - 1; i >= 0; i -= 1) {
        if (isAdRecord(node[i])) {
          node.splice(i, 1);
          removed += 1;
        }
      }
      for (const entry of node) visit(entry);
      return;
    }

    for (const key of Object.keys(node as Record<string, unknown>)) {
      visit((node as Record<string, unknown>)[key]);
    }
  };

  visit(root);
  return removed;
}

const API_FEED_RE =
  /^\/api\/(?:v\d+\/)?(?:recommend|related|search|challenge|music|user|post|share)\//i;

function shouldScrub(rawUrl: string): boolean {
  try {
    const parsed = new URL(rawUrl, location.href);
    return (
      parsed.origin === location.origin && API_FEED_RE.test(parsed.pathname)
    );
  } catch {
    return false;
  }
}

function scrubText(text: string): { text: string; removed: number } {
  if (
    typeof text !== "string" ||
    text.length < 16 ||
    text.length > 8 * 1024 * 1024
  ) {
    return { text, removed: 0 };
  }
  if (
    !/"(?:isAd|is_ad|isAds|is_ads|isAdItem|is_ad_item|isPromoted|is_promoted|isSponsored|is_sponsored|adInfo|ad_info|adItem|ad_item|adData|ad_data|promotionInfo|promotion_info|sponsorInfo|sponsor_info)"\s*:/i.test(
      text
    )
  ) {
    return { text, removed: 0 };
  }
  try {
    const data: unknown = JSON.parse(text);
    const removed = scrubAds(data);
    if (!removed) return { text, removed: 0 };
    stats.feed += Math.min(removed, 500);
    return { text: JSON.stringify(data), removed };
  } catch {
    return { text, removed: 0 };
  }
}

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

function sweepAdCards(): number {
  let removed = 0;

  for (const marker of document.querySelectorAll(LABEL_SELECTOR)) {
    const card = cardOf(marker);
    if (card && !hiddenCards.has(card)) {
      hiddenCards.add(card);
      (card as HTMLElement).style.setProperty("display", "none", "important");
      removed += 1;
    }
  }

  for (const card of document.querySelectorAll(CARD_SELECTOR)) {
    if (hiddenCards.has(card)) continue;
    let labelled = false;
    for (const node of Array.from(
      card.querySelectorAll("span, p, strong, div")
    )) {
      if (isLabel(node)) {
        labelled = true;
        break;
      }
    }
    if (labelled) {
      hiddenCards.add(card);
      (card as HTMLElement).style.setProperty("display", "none", "important");
      removed += 1;
    }
  }

  stats.cards += Math.min(removed, 500);
  return removed;
}

// Cosmetic rules hide ad containers even when the JSON scrub missed them.
export const ADBLOCK_CSS = `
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

  // Cosmetic rules: hide ad containers the JSON scrub may have missed.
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

  // --- fetch hook: scrub ad records out of same-origin feed API JSON -------
  const nativeFetch = window.fetch;
  window.fetch = function patchedFetch(
    this: typeof window,
    input: RequestInfo | URL,
    init?: RequestInit
  ): Promise<Response> {
    const url =
      typeof input === "string"
        ? input
        : input instanceof URL
          ? input.href
          : input.url;
    const pending = nativeFetch.call(this, input, init);
    if (!url || !shouldScrub(url)) return pending;

    return pending.then((response) => {
      try {
        const contentType = response.headers.get("content-type") || "";
        if (!/json/i.test(contentType) || response.body === null) return response;
        return response
          .clone()
          .text()
          .then((text) => {
            const result = scrubText(text);
            if (!result.removed) return response;
            const headers = new Headers(response.headers);
            headers.delete("content-length");
            const cooked = new Response(result.text, {
              status: response.status,
              statusText: response.statusText,
              headers,
            });
            try {
              Object.defineProperty(cooked, "url", { value: response.url });
            } catch {
              // non-fatal
            }
            return cooked;
          });
      } catch {
        return response;
      }
    });
  };

  // --- XHR hook: same scrubbing for XMLHttpRequest consumers ---------------
  const NativeXHR = window.XMLHttpRequest;
  const xhrUrls = new WeakMap<XMLHttpRequest, string>();
  const xhrCleaned = new WeakMap<XMLHttpRequest, string>();
  // XHR objects are reusable (open -> send -> open -> send); without this set
  // every send() would stack another readystatechange listener + property
  // overrides on the same instance.
  const xhrScrubBound = new WeakSet<XMLHttpRequest>();
  const nativeOpen = NativeXHR.prototype.open;
  const nativeSend = NativeXHR.prototype.send;
  const textDescriptor = Object.getOwnPropertyDescriptor(
    NativeXHR.prototype,
    "responseText"
  );
  const responseDescriptor = Object.getOwnPropertyDescriptor(
    NativeXHR.prototype,
    "response"
  );

  NativeXHR.prototype.open = function patchedOpen(
    this: XMLHttpRequest,
    method: string,
    url: string | URL,
    async: boolean = true,
    username?: string | null,
    password?: string | null
  ): void {
    try {
      xhrUrls.set(this, String(url));
      // XHR instances are reusable — drop the previous response's scrubbed
      // text so a second send() never serves stale JSON.
      xhrCleaned.delete(this);
    } catch {
      // ignore
    }
    nativeOpen.call(this, method, url as string, async, username, password);
  };

  NativeXHR.prototype.send = function patchedSend(
    this: XMLHttpRequest,
    ...args: unknown[]
  ): void {
    const xhr = this;
    const url = xhrUrls.get(xhr) || "";
    if (url && shouldScrub(url)) {
      // Binary response types can never yield JSON text — skip the listener
      // and the property overrides entirely for them.
      const responseKind = (() => {
        try {
          return String(xhr.responseType || "");
        } catch {
          return "";
        }
      })();
      const isBinary = responseKind === "arraybuffer" || responseKind === "blob";
      if (!isBinary && !xhrScrubBound.has(xhr)) {
        xhrScrubBound.add(xhr);
      xhr.addEventListener(
        "readystatechange",
        () => {
          if (xhr.readyState !== 4) return;
          try {
            const type = xhr.responseType;
            if (type === "" || type === "text") {
              const result = scrubText(xhr.responseText);
              if (result.removed) xhrCleaned.set(xhr, result.text);
            } else if (type === "json") {
              const data = xhr.response;
              if (data && typeof data === "object") scrubAds(data);
            }
          } catch {
            // ignore
          }
        },
        true
      );
      }

      if (!isBinary) try {
        if (textDescriptor?.get) {
          Object.defineProperty(xhr, "responseText", {
            configurable: true,
            get() {
              const value = xhrCleaned.get(xhr);
              if (value !== undefined) return value;
              try {
                return textDescriptor.get!.call(xhr);
              } catch {
                return "";
              }
            },
          });
        }
        if (responseDescriptor?.get) {
          Object.defineProperty(xhr, "response", {
            configurable: true,
            get() {
              const value = xhrCleaned.get(xhr);
              if (value !== undefined) return value;
              return responseDescriptor.get!.call(xhr);
            },
          });
        }
      } catch {
        // ignore
      }
    }
    (nativeSend as (...a: unknown[]) => void).apply(xhr, args);
  };

  // --- DOM sweep: hide sponsored cards that slipped through ---------------
  const startDom = (): void => {
    if (!document.documentElement) return;
    let lastSweep = 0;
    const sweepThrottled = (): number => {
      // TikTok mutates the DOM constantly; a full document scan on every
      // mutation batch is the hot path. Cap sweeps to ~1/sec — ads are
      // cosmetic anyway and the JSON scrub does the real filtering.
      const now = Date.now();
      if (now - lastSweep < 900) return 0;
      lastSweep = now;
      return sweepAdCards();
    };
    sweepThrottled();
    let timer: number | null = null;
    const schedule = (): void => {
      if (timer !== null) return;
      timer = window.setTimeout(() => {
        timer = null;
        sweepThrottled();
      }, 250);
    };
    try {
      new MutationObserver(schedule).observe(document.documentElement, {
        childList: true,
        subtree: true,
      });
    } catch {
      // ignore
    }
    window.setTimeout(schedule, 1000);
    window.setTimeout(schedule, 3000);
    window.setTimeout(schedule, 8000);
  };

  if (document.documentElement) startDom();
  else document.addEventListener("DOMContentLoaded", startDom, { once: true });
}
