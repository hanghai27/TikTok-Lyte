// Copyright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// TikTok-Lyte — Desktop Engine & Downloader Integration (v2.2.0)
// Licensed under the MIT License.

(function () {
  'use strict';

  function asElement(target: EventTarget | null): Element | null {
    return target instanceof Element ? target : null;
  }

  interface TikTokApiRecord {
    [key: string]: unknown;
    id?: string | number;
    aweme_id?: string | number;
    itemId?: string | number;
    awemeId?: string | number;
    videoId?: string | number;
    videoSource?: TikTokApiRecord;
    itemInfo?: { itemStruct?: TikTokApiRecord };
    itemStruct?: TikTokApiRecord;
    item?: TikTokApiRecord;
    data?: unknown;
    video?: unknown;
    imagePost?: unknown;
    image_post_info?: unknown;
    desc?: unknown;
    author?: unknown;
  }

  interface ReactFiberNode extends TikTokApiRecord {
    return?: unknown;
    memoizedProps?: unknown;
    pendingProps?: unknown;
  }

  function asTikTokApiRecord(value: unknown): TikTokApiRecord | null {
    return value !== null && typeof value === 'object' && !Array.isArray(value)
      ? value as TikTokApiRecord
      : null;
  }

  function asReactFiberNode(value: unknown): ReactFiberNode | null {
    const record = asTikTokApiRecord(value);
    return record ? record as ReactFiberNode : null;
  }

  function asUnknownArray(value: unknown): unknown[] | null {
    return Array.isArray(value) ? value as unknown[] : null;
  }
  type NativeInvoke = (command: string, args?: Record<string, unknown>) => Promise<unknown>;

  interface PhotoContext {
    wrap: Element;
    next: HTMLButtonElement | null;
    prev: HTMLButtonElement | null;
    track: HTMLElement | null;
    single: boolean;
  }

  interface CarouselDragState {
    ctx: PhotoContext;
    startX: number;
    startY: number;
    dx: number;
    dy: number;
    moved: boolean;
    active: boolean;
    bailed: boolean;
    savedTrackStyle: string | null;
  }

  function isTikTokHost(host: string): boolean {
    return host === 'tiktok.com' || host.endsWith('.tiktok.com');
  }
  var isTikTokPage = isTikTokHost(location.hostname);

  // ── 0. Immediate Dark Canvas at Document Creation (No White Flash) ───────
  if (isTikTokPage) {
    var forceDarkCSS = document.createElement('style');
    forceDarkCSS.id = 'TikTok-Lyte-dark-canvas';
    forceDarkCSS.textContent = 'html, body { background-color: #0d0e15 !important; color: #ffffff !important; }';
    var appendDarkCanvas = function () {
      var root = document.head || document.documentElement;
      if (root && !document.getElementById('TikTok-Lyte-dark-canvas')) {
        root.appendChild(forceDarkCSS);
      }
      if (document.documentElement) {
        document.documentElement.style.backgroundColor = '#0d0e15';
      }
    };
    if (document.documentElement || document.head) {
      appendDarkCanvas();
    } else {
      var darkCanvasObserver = new MutationObserver(function () {
        if (document.documentElement || document.head) {
          darkCanvasObserver.disconnect();
          appendDarkCanvas();
        }
      });
      darkCanvasObserver.observe(document, { childList: true, subtree: true });
      window.addEventListener('beforeunload', function () {
        darkCanvasObserver.disconnect();
      }, { once: true });
    }
  }

  // ── WebView2 H.264 Preview Guard (Avoids Black Screen on HEVC/AV1) ──────
  // Keep raw TikTok JSON unmutated so the downloader still sees 2K/HEVC/AV1.
  function isNonAvcPreviewCodecType(typeStr: unknown): boolean {
    if (typeof typeStr !== 'string') return false;
    var lower = typeStr.toLowerCase();
    if (lower.indexOf('video/') === -1 && lower.indexOf('codecs') === -1) return false;
    if (/\b(?:avc1|avc3|h264|h\.264)\b/i.test(lower)) return false;
    return /(?:hvc1|hev1|hevc|h265|h\.265|bytevc|av01|\bav1\b)/i.test(lower);
  }

  if (isTikTokPage && !window.__ttnowPreviewH264GuardInstalled) {
    window.__ttnowPreviewH264GuardInstalled = true;
    try {
      if (typeof HTMLMediaElement !== 'undefined' && typeof HTMLMediaElement.prototype.canPlayType === 'function') {
        var origCanPlayType = HTMLMediaElement.prototype.canPlayType;
        HTMLMediaElement.prototype.canPlayType = function (type: string) {
          if (isNonAvcPreviewCodecType(type)) return '';
          return origCanPlayType.call(this, type);
        };
      }
      if (typeof MediaSource !== 'undefined' && typeof MediaSource.isTypeSupported === 'function') {
        var origMseSupported = MediaSource.isTypeSupported;
        MediaSource.isTypeSupported = function (type: string) {
          if (isNonAvcPreviewCodecType(type)) return false;
          return origMseSupported.call(this, type);
        };
      }
      var managedMse = (window as unknown as { ManagedMediaSource?: typeof MediaSource }).ManagedMediaSource;
      if (managedMse && typeof managedMse.isTypeSupported === 'function') {
        var origManagedSupported = managedMse.isTypeSupported;
        managedMse.isTypeSupported = function (type: string) {
          if (isNonAvcPreviewCodecType(type)) return false;
          return origManagedSupported.call(this, type);
        };
      }
      if (navigator.mediaCapabilities && typeof navigator.mediaCapabilities.decodingInfo === 'function') {
        var origDecodingInfo = navigator.mediaCapabilities.decodingInfo.bind(navigator.mediaCapabilities);
        navigator.mediaCapabilities.decodingInfo = function (config: MediaDecodingConfiguration) {
          var contentType = config && config.video && config.video.contentType;
          if (isNonAvcPreviewCodecType(contentType)) {
            return Promise.resolve({
              supported: false,
              smooth: false,
              powerEfficient: false,
              keySystemAccess: null
            });
          }
          return origDecodingInfo(config);
        };
      }
    } catch (_) {}
  }

  // ── Network Cache Hook (Early, catches TikTok feed/detail JSON) ──────────
  var _ttnowItemCache = new Map<string, { payload: string; ts: number }>();
  var _ttnowCacheBytes = 0;
  var _TTNOW_CACHE_TTL_MS = 5 * 60 * 1000;
  var _TTNOW_CACHE_MAX_ITEMS = 40;
  var _TTNOW_CACHE_MAX_BYTES = 2 * 1024 * 1024;
  var _TTNOW_MAX_SINGLE_PAYLOAD_BYTES = 512 * 1024;
  var _TTNOW_MAX_INGEST_TEXT_BYTES = 4 * 1024 * 1024;

  function pickRecordFields(src: TikTokApiRecord | null, keys: readonly string[]): TikTokApiRecord | undefined {
    if (!src) return undefined;
    var out: TikTokApiRecord = {};
    var hasAny = false;
    for (var i = 0; i < keys.length; i++) {
      var k = keys[i];
      if (src[k] !== undefined) {
        out[k] = src[k];
        hasAny = true;
      }
    }
    return hasAny ? out : undefined;
  }

  function compactImagePostForCache(raw: unknown): TikTokApiRecord | undefined {
    var post = asTikTokApiRecord(raw);
    if (!post) return undefined;
    var images = asUnknownArray(post.images);
    if (!images) return undefined;
    var compactImages: TikTokApiRecord[] = [];
    for (var i = 0; i < images.length; i++) {
      var entry = pickRecordFields(asTikTokApiRecord(images[i]), [
        'imageWidth', 'width', 'imageHeight', 'height',
        'imageURL', 'display_image', 'imageUrl', 'thumbnail'
      ]);
      if (entry) compactImages.push(entry);
    }
    return compactImages.length ? { images: compactImages } : undefined;
  }

  function compactTikTokItemForCache(rawItem: TikTokApiRecord): TikTokApiRecord | null {
    var item = asTikTokApiRecord(rawItem.itemInfo?.itemStruct) || rawItem;
    var id = String(item.id || item.aweme_id || '');
    if (!/^\d{15,22}$/.test(id)) return null;
    if (!item.video && !item.imagePost && !item.image_post_info) return null;

    var compact: TikTokApiRecord = {};
    var scalarKeys = [
      'id', 'aweme_id', 'videoId', 'desc', 'caption', 'title',
      'createTime', 'create_time', 'nickname', 'authorName',
      'authorUniqueId', 'username'
    ];
    for (var i = 0; i < scalarKeys.length; i++) {
      var sk = scalarKeys[i];
      if (item[sk] !== undefined) compact[sk] = item[sk];
    }
    if (typeof item.author === 'string') {
      compact.author = item.author;
    } else {
      var slimAuthor = pickRecordFields(asTikTokApiRecord(item.author), [
        'uniqueId', 'unique_id', 'shortId', 'nickname', 'name'
      ]);
      if (slimAuthor) compact.author = slimAuthor;
    }
    var slimMusic = pickRecordFields(asTikTokApiRecord(item.music), [
      'title', 'authorName', 'author', 'playUrl', 'play_url'
    ]);
    if (slimMusic) compact.music = slimMusic;
    var slimVideo = pickRecordFields(asTikTokApiRecord(item.video), [
      'width', 'Width', 'height', 'Height', 'bitrate',
      'originCover', 'cover', 'dynamicCover', 'origin_cover',
      'bitrateInfo', 'bit_rate', 'video_dash_manifest', 'dashManifest',
      'downloadAddr', 'download_addr', 'playAddr', 'play_addr'
    ]);
    if (slimVideo) compact.video = slimVideo;
    var slimImagePost = compactImagePostForCache(item.imagePost);
    if (slimImagePost) compact.imagePost = slimImagePost;
    var slimImageInfo = compactImagePostForCache(item.image_post_info);
    if (slimImageInfo) compact.image_post_info = slimImageInfo;
    return compact;
  }

  function deleteCacheEntry(id: string): void {
    var prev = _ttnowItemCache.get(id);
    if (!prev) return;
    _ttnowItemCache.delete(id);
    _ttnowCacheBytes = Math.max(0, _ttnowCacheBytes - prev.payload.length);
  }

  function pruneTikTokItemCache(
    maxItems: number = _TTNOW_CACHE_MAX_ITEMS,
    maxBytes: number = _TTNOW_CACHE_MAX_BYTES
  ): void {
    if (_ttnowItemCache.size === 0) return;
    var now = Date.now();
    _ttnowItemCache.forEach(function (entry, key) {
      if (now - entry.ts > _TTNOW_CACHE_TTL_MS) {
        deleteCacheEntry(key);
      }
    });
    while (_ttnowItemCache.size > maxItems || _ttnowCacheBytes > maxBytes) {
      var oldest = _ttnowItemCache.keys().next().value;
      if (oldest === undefined) break;
      deleteCacheEntry(oldest);
    }
  }

  function cacheTikTokItem(item: TikTokApiRecord): void {
    if (!item || typeof item !== 'object') return;
    var slim = compactTikTokItemForCache(item);
    if (!slim) return;
    var id = String(slim.id || slim.aweme_id || '');
    var payload = '';
    try {
      payload = JSON.stringify(slim);
    } catch (_) {
      return;
    }
    if (!payload || payload.length > _TTNOW_MAX_SINGLE_PAYLOAD_BYTES) return;
    deleteCacheEntry(id);
    _ttnowItemCache.set(id, { payload: payload, ts: Date.now() });
    _ttnowCacheBytes += payload.length;
    pruneTikTokItemCache(_TTNOW_CACHE_MAX_ITEMS, _TTNOW_CACHE_MAX_BYTES);
  }

  function getCachedTikTokItem(id: string): string {
    if (!id) return '';
    var entry = _ttnowItemCache.get(id);
    if (!entry) return '';
    if (Date.now() - entry.ts > _TTNOW_CACHE_TTL_MS) {
      deleteCacheEntry(id);
      return '';
    }
    return entry.payload || '';
  }

  function cacheRecordList(value: unknown): void {
    const entries = asUnknownArray(value);
    if (!entries) return;
    for (let i = 0; i < entries.length; i++) {
      const item = asTikTokApiRecord(entries[i]);
      if (item) cacheTikTokItem(item);
    }
  }

  function ingestTikTokJsonText(text: string): void {
    if (!text || text.length < 40 || text.length > _TTNOW_MAX_INGEST_TEXT_BYTES || text.charAt(0) !== '{') {
      return;
    }
    try {
      const parsed: unknown = JSON.parse(text);
      const data = asTikTokApiRecord(parsed);
      if (!data) return;
      if (data.itemInfo?.itemStruct) cacheTikTokItem(data.itemInfo.itemStruct);
      cacheRecordList(data.itemList);
      cacheRecordList(data.aweme_list);
      const detail = asTikTokApiRecord(data.aweme_detail);
      if (detail) cacheTikTokItem(detail);
      const dataEntries = asUnknownArray(data.data);
      if (dataEntries) {
        for (let k = 0; k < dataEntries.length; k++) {
          const entry = asTikTokApiRecord(dataEntries[k]);
          const item = entry ? asTikTokApiRecord(entry.item) : null;
          if (item) cacheTikTokItem(item);
        }
      }
    } catch (_) {}
  }

  if (isTikTokPage && typeof window.fetch === 'function' && !window.__ttnowFetchHooked) {
    window.__ttnowFetchHooked = true;
    var origFetch = window.fetch;
    window.fetch = function (input: RequestInfo | URL, init?: RequestInit) {
      return origFetch.call(this, input, init).then(function (res) {
        try {
          var url = (res && res.url) || '';
          if (res && res.ok && /\/api\/(?:post|item|recommend|user|search|related|aweme)/i.test(url)) {
            var ctype = '';
            try { ctype = res.headers.get('content-type') || ''; } catch (_) {}
            if (/json/i.test(ctype)) {
              var clone = res.clone();
              clone.text().then(ingestTikTokJsonText).catch(function () {});
            }
          }
        } catch (_) {}
        return res;
      });
    };
  }

  if (isTikTokPage && typeof window.XMLHttpRequest === 'function' && !window.__ttnowXhrHooked) {
    window.__ttnowXhrHooked = true;
    var origXhrOpen = XMLHttpRequest.prototype.open;
    var origXhrSend = XMLHttpRequest.prototype.send;
    XMLHttpRequest.prototype.open = function (
      method: string,
      url: string | URL,
      async?: boolean,
      username?: string | null,
      password?: string | null
    ) {
      this._ttnowUrl = url;
      return origXhrOpen.call(this, method, url, async ?? true, username, password);
    };
    XMLHttpRequest.prototype.send = function (body?: Document | XMLHttpRequestBodyInit | null) {
      try {
        if (!this._ttnowLoadBound) {
          this._ttnowLoadBound = true;
          this.addEventListener('load', function () {
            try {
              var reqUrl = String(this._ttnowUrl || this.responseURL || '');
              if (this.status >= 200 && this.status < 300 &&
                  /\/api\/(?:post|item|recommend|user|search|related|aweme)/i.test(reqUrl) &&
                  (!this.responseType || this.responseType === 'text')) {
                ingestTikTokJsonText(this.responseText);
              }
            } catch (_) {}
          });
        }
      } catch (_) {}
      return origXhrSend.call(this, body ?? null);
    };
  }

  function start() {
    if (window.__tiktoklyteEngineStarted) return;
    window.__tiktoklyteEngineStarted = true;
    const pageAbort = typeof AbortController === 'function' ? new AbortController() : null;
    const pageSignal = pageAbort?.signal;
    try {
      window.__tiktoklyte_is_dm = function () {
        return location.pathname === '/messages' || location.pathname.indexOf('/messages/') === 0;
      };

      function getInvoke(): NativeInvoke | null {
        const internalInvoke = window.__TAURI_INTERNALS__?.invoke;
        if (typeof internalInvoke === 'function') {
          return (cmd: string, args?: Record<string, unknown>) => internalInvoke(cmd, args);
        }
        const coreInvoke = window.__TAURI__?.core?.invoke;
        if (typeof coreInvoke === 'function') {
          return (cmd: string, args?: Record<string, unknown>) => coreInvoke(cmd, args);
        }
        return null;
      }

      function nativeInvoke(cmd: string, args: Record<string, unknown> = {}): Promise<unknown> {
        var fn = getInvoke();
        if (!fn) return Promise.reject(new Error('TikTok-Lyte native bridge unavailable'));
        return fn(cmd, args);
      }

      // Export the downloader bridge FIRST — everything below runs inside one
      // big try/catch, so a throw later in start() must never leave the
      // Rust-side probe waiting 15s on a window where __tiktoklyteTools is
      // undefined. Function declarations hoist, so this is safe to assign now.
      try {
        window.__tiktoklyteGetUserHandle = getTikTokUserHandle;
        window.__tiktoklyteTools = {
          openDownloader: openNativeDownloader,
          probePostForDownloader: probePostForDownloader
        };
      } catch (_) {}

      // ── Platform & Motion Helpers ────────────────────────────────────────
      function isLinuxWebKitRuntime() {
        return /Linux/i.test(String((navigator && navigator.platform) || ''))
          && !/(?:Chrome|Chromium|Edg)\//i.test(String((navigator && navigator.userAgent) || ''));
      }

      function prefersReducedMotion() {
        return typeof window.matchMedia === 'function'
          && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      }

      function isWindowForeground() {
        return !document.hidden && (typeof document.hasFocus !== 'function' || document.hasFocus());
      }

      // ── Handle Extraction ────────────────────────────────────────────────
      function getTikTokUserHandle(): string | null {
        const getHandle = (userValue: unknown): string | null => {
          const user = asTikTokApiRecord(userValue);
          const uniqueId = user?.uniqueId;
          return typeof uniqueId === 'string' && uniqueId.length > 0 && !/^\d+$/.test(uniqueId)
            ? uniqueId
            : null;
        };

        const universal = asTikTokApiRecord(window.__UNIVERSAL_DATA_FOR_REHYDRATION__);
        const scope = asTikTokApiRecord(universal?.__DEFAULT_SCOPE__);
        const legacyState = asTikTokApiRecord(window.SIGI_STATE);
        const initialState = asTikTokApiRecord(window.__INITIAL_STATE__);
        const userSources: unknown[] = [
          asTikTokApiRecord(scope?.['webapp.app-context'])?.user,
          asTikTokApiRecord(asTikTokApiRecord(scope?.['webapp.user-detail'])?.userInfo)?.user,
          asTikTokApiRecord(legacyState?.AppContext)?.user,
          asTikTokApiRecord(initialState?.appContext)?.user
        ];
        for (const source of userSources) {
          const handle = getHandle(source);
          if (handle) return handle;
        }

        try {
          // Ordered by priority: first selector that matches wins.
          let navProfile: Element | null = null;
          for (const selector of [
            'a[data-e2e="nav-profile"]',
            'a[data-e2e="profile-icon"]',
            'a[data-e2e="user-profile"]',
            'a[href^="/@"][class*="SideNav"]',
            '[class*="HeaderRight"] a[href*="/@"]',
            '[class*="DivHeaderRight"] a[href*="/@"]'
          ]) {
            navProfile = document.querySelector(selector);
            if (navProfile) break;
          }
          if (navProfile) {
            const href = navProfile.getAttribute('href') || '';
            const match = href.match(/\/@([a-zA-Z0-9_.]+)/);
            if (match?.[1] && !/^\d+$/.test(match[1])) return match[1].replace(/\/$/, '');
          }

          if (location.pathname.indexOf('/@') === 0) {
            const isMyProfile = document.querySelector('[data-e2e="edit-profile-entrance"]')
              || Array.from(document.querySelectorAll('button')).some(button =>
                button.textContent?.includes('Edit profile') ?? false
              );
            if (isMyProfile) {
              const pathHandle = location.pathname.split('/@')[1]?.split('/')[0];
              if (pathHandle && !/^\d+$/.test(pathHandle)) return pathHandle;
            }
          }
        } catch (_) {
          // TikTok may replace its profile markup while navigation is in progress.
        }
        return null;
      }

      // ── 0b. Targeted Auth Toast Detection (No innerText Reflow Jank!) ────
      function checkAuthToastNodes(root: ParentNode): boolean {
        if (!root || !root.querySelectorAll) return false;
        var candidates = root.querySelectorAll('[role="alert"], [role="status"], [class*="Toast"], [class*="toast"], [class*="Notice"], [data-e2e*="modal"], [class*="Modal"], [role="dialog"]');
        for (var i = 0; i < candidates.length; i++) {
          var txt = candidates[i].textContent || '';
          if (txt.length < 160 && (txt.indexOf('Logged in') !== -1 || txt.indexOf('Login success') !== -1)) {
            return true;
          }
        }
        return false;
      }

      // ── 0c. Captcha & Slider Dragging Fix ────────────────────────────────
      document.addEventListener('dragstart', function (e) {
        if (_carouselDrag) {
          e.preventDefault();
          return;
        }
        const target = asElement(e.target);
        if (!target) return;
        if (target.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"]')) return;
        var tag = target.tagName.toUpperCase();
        if (tag === 'IMG' || tag === 'SVG'
          || target.closest('[class*="captcha"]')
          || target.closest('[class*="sec-captcha"]')
          || target.closest('[class*="slider"]')
          || target.closest('[class*="verify"]')
          || target.closest('[class*="puzzle"]')) {
          e.preventDefault();
        }
      }, { capture: true, signal: pageSignal });

      var styleParent = document.head || document.documentElement;
      if (styleParent && !document.getElementById('TikTok-Lyte-captcha-fix')) {
        var captchaCSS = document.createElement('style');
        captchaCSS.id = 'TikTok-Lyte-captcha-fix';
        captchaCSS.textContent =
          'input, textarea, select, [contenteditable=""], [contenteditable="true"] {\n' +
          '  -webkit-user-select: text !important;\n' +
          '  user-select: text !important;\n' +
          '  touch-action: auto !important;\n' +
          '  -webkit-user-drag: auto !important;\n' +
          '}\n' +
          '[class*="captcha"]:not(input):not(textarea):not(select),\n' +
          '[class*="sec-captcha"]:not(input):not(textarea):not(select),\n' +
          '[class*="slider"]:not(input):not(textarea):not(select),\n' +
          '[class*="verify"]:not(input):not(textarea):not(select),\n' +
          '[class*="puzzle"]:not(input):not(textarea):not(select) {\n' +
          '  -webkit-user-drag: none !important;\n' +
          '  user-select: none !important;\n' +
          '  -webkit-user-select: none !important;\n' +
          '  touch-action: none !important;\n' +
          '}\n' +
          '[class*="captcha"] img, [class*="sec-captcha"] img, [class*="captcha"] svg, [class*="sec-captcha"] svg {\n' +
          '  -webkit-user-drag: none !important;\n' +
          '  pointer-events: none !important;\n' +
          '}\n';
        styleParent.appendChild(captchaCSS);
      }

      window.autoScrollEnabled = false;
      window.__tiktoklyte_typing = false;

      // ── 1. Bottom-Center Floating Toast Notification ─────────────────────
      function showToast(msg: string): void {
        var root = document.body || document.documentElement;
        if (!root) return;
        var t = document.getElementById('TikTok-Lyte-toast');
        if (!t) {
          t = document.createElement('div');
          t.id = 'TikTok-Lyte-toast';
          t.style.cssText =
            'position: fixed;' +
            'bottom: 28px;' +
            'left: 50%;' +
            'transform: translateX(-50%) translateY(8px);' +
            'opacity: 0;' +
            'background: rgba(13, 14, 21, 0.94);' +
            'color: #00F2FE;' +
            'border: 1px solid rgba(255, 0, 127, 0.72);' +
            'padding: 10px 20px;' +
            'border-radius: 9999px;' +
            'font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;' +
            'font-weight: 600;' +
            'font-size: 13px;' +
            'z-index: 2147483647;' +
            'box-shadow: 0 10px 26px rgba(0, 0, 0, 0.72);' +
            'transition: ' + (prefersReducedMotion() ? 'none' : 'opacity 0.22s ease, transform 0.22s ease') + ';' +
            'pointer-events: none;' +
            'white-space: nowrap;' +
            'max-width: 86vw;' +
            'overflow: hidden;' +
            'text-overflow: ellipsis;';
          root.appendChild(t);
        }
        if (!t) return;
        const toast = t;
        toast.textContent = msg;
        toast.style.opacity = '1';
        toast.style.transform = 'translateX(-50%) translateY(0)';
        window.clearTimeout(window._toastTimeout);
        window._toastTimeout = window.setTimeout(function () {
          toast.style.opacity = '0';
          toast.style.transform = 'translateX(-50%) translateY(8px)';
        }, 2200);
      }
      window.showToast = showToast;

      window.toggleAutoScroll = function () {
        if (window.__tiktoklyte_is_dm()) {
          showToast('Không thể tự động chuyển video trong mục Tin nhắn');
          return false;
        }
        window.autoScrollEnabled = !window.autoScrollEnabled;
        showToast(window.autoScrollEnabled
          ? 'Tự động chuyển video: BẬT (khi video kết thúc)'
          : 'Tự động chuyển video: TẮT');
        return true;
      };

      // ── 2. Desktop Styles, Double-Click Selection Fix & Stage Button CSS ──
      if (styleParent && !document.getElementById('TikTok-Lyte-desktop-styles')) {
        var style = document.createElement('style');
        style.id = 'TikTok-Lyte-desktop-styles';
        style.textContent =
          '[class*="DivBannerContainer"],\n' +
          '[class*="DivAppDownload"],\n' +
          '[class*="ButtonGetApp"],\n' +
          '[data-e2e="open-app-btn"],\n' +
          '.tiktok-banner-container,\n' +
          'div[class*="tiktok-download"] {\n' +
          '  display: none !important;\n' +
          '}\n' +
          '/* Prevent double-click-to-like blue selection highlight on video/photo player surfaces */\n' +
          'video,\n' +
          '[class*="DivPlayerContainer"],\n' +
          '[class*="DivVideoWrapper"],\n' +
          '[class*="DivBasicPlayerWrapper"],\n' +
          '[class*="DivPhotoContainer"],\n' +
          '[class*="DivImageContainer"],\n' +
          '[data-e2e="feed-video"] {\n' +
          '  -webkit-user-select: none !important;\n' +
          '  user-select: none !important;\n' +
          '}\n' +
          '/* Keep comments, captions, descriptions, and DMs selectable */\n' +
          '[data-e2e*="comment"], [data-e2e*="desc"],\n' +
          '[class*="DivCommentContentWrapper"], [class*="DivMessage"],\n' +
          '[class*="CommentItem"], [class*="VideoDesc"] {\n' +
          '  -webkit-user-select: text !important;\n' +
          '  user-select: text !important;\n' +
          '}\n' +
          '/* Video mount guard: avoid black flash frame while <video> decodes first frame */\n' +
          '[data-ttnow-mount-wait="1"] {\n' +
          '  visibility: hidden !important;\n' +
          '}\n' +
          '::-webkit-scrollbar { width: 8px; height: 8px; }\n' +
          '::-webkit-scrollbar-track { background: #0d0e15; }\n' +
          '::-webkit-scrollbar-thumb { background: #00F2FE; border-radius: 4px; }\n';
        styleParent.appendChild(style);
      }

      // Linux WebKitGTK CPU SkBlurEngine mitigation
      if (isLinuxWebKitRuntime() && styleParent && !document.getElementById('ttnow-linux-perf')) {
        var linuxPerfStyle = document.createElement('style');
        linuxPerfStyle.id = 'ttnow-linux-perf';
        linuxPerfStyle.textContent =
          '[class*="Blur"], [class*="Backdrop"], [class*="DivBlur"], [class*="Modal"] {\n' +
          '  backdrop-filter: none !important;\n' +
          '  -webkit-backdrop-filter: none !important;\n' +
          '}\n' +
          'video ~ img, [class*="DivPlayerContainer"] img[class*="Blur"] {\n' +
          '  filter: none !important;\n' +
          '  -webkit-filter: none !important;\n' +
          '}\n';
        styleParent.appendChild(linuxPerfStyle);
      }

      // Capture selectstart + dblclick selection cleanup for clean double-click-to-like
      var PLAYER_SEL = 'video, [class*="DivPlayerContainer"], [class*="DivVideoWrapper"], [class*="DivBasicPlayerWrapper"], [class*="DivPhotoContainer"], [class*="DivImageContainer"], [data-e2e="feed-video"]';
      var TEXT_EXEMPT_SEL = 'input, textarea, select, [contenteditable=""], [contenteditable="true"], [data-e2e*="comment"], [data-e2e*="desc"], [class*="Comment"], [class*="Caption"], [class*="Description"], [class*="Message"]';

      document.addEventListener('selectstart', function (e) {
        if (window.__tiktoklyte_is_dm()) return;
        var t = asElement(e.target);
        if (!t) return;
        if (t.closest(TEXT_EXEMPT_SEL)) return;
        if (t.tagName === 'VIDEO' || t.closest(PLAYER_SEL)) {
          e.preventDefault();
        }
      }, { capture: true, signal: pageSignal });

      document.addEventListener('dblclick', function (e) {
        if (window.__tiktoklyte_is_dm()) return;
        var t = asElement(e.target);
        if (!t) return;
        if (t.closest(TEXT_EXEMPT_SEL)) return;
        if (t.tagName === 'VIDEO' || t.closest(PLAYER_SEL)) {
          e.preventDefault();
          try {
            var sel = window.getSelection();
            if (sel) sel.removeAllRanges();
          } catch (_) {}
        }
      }, { capture: true, signal: pageSignal });

      // ── 3. Smart Scroll Targeting ────────────────────────────────────────
      var _scrollContainerCache: { el: Element | null; at: number } = { el: null, at: 0 };
      function findScrollContainer(): Element | null {
        var now = Date.now();
        var cached = _scrollContainerCache.el;
        if (cached && cached.isConnected && now - _scrollContainerCache.at < 2000) {
          return cached;
        }
        var candidates = document.querySelectorAll('main, [id*="main-content"], [class*="DivFeed"], [class*="DivList"], [class*="ColumnList"], [data-e2e="recommend-list-item-container"]');
        var best: Element | null = null;
        var bestHeight = 0;
        for (var i = 0; i < candidates.length; i++) {
          var el = candidates[i];
          var cur: Element | null = el;
          for (var hop = 0; cur && cur !== document.body && cur !== document.documentElement && hop < 5; hop++, cur = cur.parentElement) {
            try {
              var cs = getComputedStyle(cur);
              if ((cs.overflowY === 'auto' || cs.overflowY === 'scroll') && cur.scrollHeight > cur.clientHeight + 40) {
                if (cur.clientHeight > bestHeight) {
                  bestHeight = cur.clientHeight;
                  best = cur;
                }
              }
            } catch (_) {}
          }
        }
        _scrollContainerCache = { el: best, at: now };
        return best;
      }

      window.scrollFeedBy = function (deltaY: number) {
        var behavior: ScrollBehavior = prefersReducedMotion() ? 'auto' : 'smooth';
        var container = findScrollContainer();
        if (container && typeof container.scrollBy === 'function') {
          var before = container.scrollTop;
          container.scrollBy({ top: deltaY, behavior: behavior });
          if (container.scrollHeight > container.clientHeight + 20) return;
          if (container.scrollTop !== before) return;
        }
        window.scrollBy({ top: deltaY, behavior: behavior });
      };

      // ── 4. Video Mount Guard + Observer + Non-Fighting Audio Defaults ────
      var MOUNT_GUARD_ATTR = 'data-ttnow-mount-wait';
      var MOUNT_GUARD_TIMEOUT_MS = 1500;
      var activeVideo: HTMLVideoElement | null = null;
      var _intendedPlaying = false;
      var _resumeOnVisible = false;
      var _wasMutedBeforeHide = false;
      var _mutedByHide = false;
      var _playingAudios: HTMLAudioElement[] = [];
      var _userTouchedAudio = false;
      var _startupGraceUntil = Date.now() + 60000;
      var _programmaticAudio = false;

      function isDarkSurface(color: string): boolean {
        var m = color && color.match(/^rgba?\(\s*(\d+)\s*,\s*(\d+)\s*,\s*(\d+)/);
        if (!m) return false;
        return (0.299 * Number(m[1]) + 0.587 * Number(m[2]) + 0.114 * Number(m[3])) <= 40;
      }

      function mountGuardRelease(el: Element | null): void {
        if (el && el.getAttribute && el.getAttribute(MOUNT_GUARD_ATTR) !== null) {
          el.removeAttribute(MOUNT_GUARD_ATTR);
        }
      }

      function mountGuardCleanup(video: HTMLVideoElement | null): void {
        if (!video) return;
        if (video.__ttnowGuardTimer) {
          window.clearTimeout(video.__ttnowGuardTimer);
          video.__ttnowGuardTimer = 0;
        }
        if (video.__ttnowGuardAbort) {
          video.__ttnowGuardAbort.abort();
          video.__ttnowGuardAbort = null;
        }
      }

      function mountGuardReleaseTree(video: HTMLVideoElement | null): void {
        mountGuardCleanup(video);
        mountGuardRelease(video);
        if (video && video.__ttnowGuardHost) {
          mountGuardRelease(video.__ttnowGuardHost);
          video.__ttnowGuardHost = null;
        }
      }

      function mountGuardMark(video: HTMLVideoElement, force: boolean): void {
        if (!(video instanceof HTMLVideoElement)) return;
        if (video.readyState >= 2) {
          video.__ttnowGuardTimedOut = false;
          mountGuardReleaseTree(video);
          return;
        }
        var curSrc = video.currentSrc || video.src || '';
        if (video.__ttnowGuardTimedOut && curSrc && curSrc === video.__ttnowGuardSrc) return;
        if (video.getAttribute(MOUNT_GUARD_ATTR) !== null) {
          if (!force || (curSrc && curSrc === video.__ttnowGuardSrc)) return;
        }
        mountGuardCleanup(video);
        var gen = (video.__ttnowGuardGen || 0) + 1;
        video.__ttnowGuardGen = gen;
        video.__ttnowGuardSrc = curSrc;
        video.__ttnowGuardTimedOut = false;
        video.setAttribute(MOUNT_GUARD_ATTR, '1');
        // Never hide DivContainer (holds TikTok's poster <img>); only hide an immediate
        // dark xgplayer wrapper if it has no poster <img> inside it.
        if (!video.__ttnowGuardHost) {
          try {
            var p = video.parentElement;
            if (p && !p.querySelector('img') &&
                (p.tagName === 'XG-VIDEO-CONTAINER' || (typeof p.className === 'string' && p.className.indexOf('xgplayer') !== -1)) &&
                isDarkSurface(getComputedStyle(p).backgroundColor)) {
              p.setAttribute(MOUNT_GUARD_ATTR, '1');
              video.__ttnowGuardHost = p;
            }
          } catch (_) {}
        }
        var release = function () {
          if (video.__ttnowGuardGen !== gen) return;
          video.__ttnowGuardTimedOut = false;
          mountGuardReleaseTree(video);
        };
        var ac = typeof AbortController === 'function' ? new AbortController() : null;
        video.__ttnowGuardAbort = ac;
        var opts = ac ? { once: true, signal: ac.signal } : { once: true };
        video.addEventListener('loadeddata', release, opts);
        video.addEventListener('canplay', release, opts);
        video.addEventListener('playing', release, opts);
        video.__ttnowGuardTimer = window.setTimeout(function () {
          if (video.__ttnowGuardGen !== gen) return;
          video.__ttnowGuardTimedOut = true;
          mountGuardReleaseTree(video);
        }, MOUNT_GUARD_TIMEOUT_MS);
      }

      ['loadstart', 'emptied'].forEach(function (type) {
        document.addEventListener(type, function (ev) {
          if (!(ev.target instanceof HTMLVideoElement)) return;
          if (type === 'emptied') {
            ev.target.__ttnowGuardTimedOut = false;
            ev.target.__ttnowGuardSrc = '';
          }
          mountGuardMark(ev.target, true);
        }, { capture: true, signal: pageSignal });
      });

      function maybeStartupUnmute(v: HTMLVideoElement | null): void {
        if (!v || _mutedByHide || document.hidden) return;
        if (_userTouchedAudio || v.dataset.ttnowUserAudio === '1') return;
        if (Date.now() > _startupGraceUntil && v.dataset.ttnowAudioInitialized === '1') return;
        v.dataset.ttnowAudioInitialized = '1';
        _programmaticAudio = true;
        try {
          if (v.muted) v.muted = false;
          // Only rescue a zeroed volume — never override a level the user
          // (or TikTok) already chose, e.g. volume === 1.
          if (v.volume <= 0.005) v.volume = 0.5;
        } finally {
          window.setTimeout(function () { _programmaticAudio = false; }, 0);
        }
      }

      function fallbackActiveVideo(): HTMLVideoElement | null {
        if (activeVideo && activeVideo.isConnected) return activeVideo;
        return document.querySelector<HTMLVideoElement>('video');
      }

      window.__tiktoklyteActiveVideo = function () {
        if (activeVideo && activeVideo.isConnected) return activeVideo;
        var playing = Array.from(document.querySelectorAll('video')).find(function (v) { return !v.paused; });
        return playing || document.querySelector('video') || null;
      };

      window.__tiktoklyteEnsureForegroundAudio = function () {
        try {
          if (!isWindowForeground()) return 'hidden';
          var v = window.__tiktoklyteActiveVideo();
          if (!v) return 'no-video';
          if (_mutedByHide) {
            _programmaticAudio = true;
            try { v.muted = _wasMutedBeforeHide; } finally { _programmaticAudio = false; }
            _mutedByHide = false;
          }
          if (!_userTouchedAudio && v.dataset.ttnowUserAudio !== '1' && !v.paused && v.muted) {
            _programmaticAudio = true;
            try {
              v.muted = false;
              if (v.volume <= 0.005) v.volume = 0.5;
            } finally {
              _programmaticAudio = false;
            }
            return 'unmuted';
          }
          return 'ok';
        } catch (_) {
          return 'error';
        }
      };

      function releaseVideoDecoderBuffer(video: HTMLVideoElement, preserveForRestore: boolean): void {
        try {
          if (!video.paused) video.pause();
        } catch (_) {}
        video.preload = 'none';
        if (!preserveForRestore) {
          observer.unobserve(video);
          mountGuardReleaseTree(video);
          delete video.dataset.ttnowPrunedSrc;
          delete video.dataset.ttnowPrunedTime;
          try {
            if (video.srcObject) video.srcObject = null;
            var hasChildSource = Boolean(video.querySelector('source'));
            if (hasChildSource) {
              video.querySelectorAll('source').forEach(function (srcEl) {
                srcEl.removeAttribute('src');
              });
            }
            if (video.hasAttribute('src') || hasChildSource || video.currentSrc) {
              video.removeAttribute('src');
              video.load();
            }
          } catch (_) {}
          return;
        }
        // Only prune direct HTTP/HTTPS sources on offscreen/hidden connected videos;
        // never detach TikTok's active MSE `blob:` streams.
        var rawSrc = video.getAttribute('src') || '';
        if (rawSrc && /^https?:\/\//i.test(rawSrc) && !video.dataset.ttnowPrunedSrc) {
          video.dataset.ttnowPrunedSrc = rawSrc;
          if (video.currentTime > 0 && Number.isFinite(video.currentTime)) {
            video.dataset.ttnowPrunedTime = String(video.currentTime);
          }
          try {
            video.removeAttribute('src');
            video.load();
          } catch (_) {}
        }
      }

      function restorePrunedVideoSource(video: HTMLVideoElement): void {
        if (video.preload === 'none') video.preload = 'auto';
        var prunedSrc = video.dataset.ttnowPrunedSrc;
        if (!prunedSrc) return;
        delete video.dataset.ttnowPrunedSrc;
        var savedTime = Number(video.dataset.ttnowPrunedTime || '0');
        delete video.dataset.ttnowPrunedTime;
        video.src = prunedSrc;
        if (Number.isFinite(savedTime) && savedTime > 0.25) {
          video.addEventListener('loadedmetadata', function () {
            try {
              if (Number.isFinite(video.duration) && savedTime < video.duration) {
                video.currentTime = savedTime;
              }
            } catch (_) {}
          }, { once: true });
        }
      }

      var observer = new IntersectionObserver(function (entries) {
        entries.forEach(function (entry) {
          if (!(entry.target instanceof HTMLVideoElement)) return;
          var vid = entry.target;
          if (entry.isIntersecting && entry.intersectionRatio >= 0.5) {
            if (activeVideo && activeVideo !== vid) {
              activeVideo.pause();
            }
            restorePrunedVideoSource(vid);
            vid.play().catch(function () {});
            activeVideo = vid;
            _intendedPlaying = true;
            maybeStartupUnmute(vid);
          } else if (!entry.isIntersecting && activeVideo === vid) {
            vid.pause();
            activeVideo = null;
            _intendedPlaying = false;
          }
        });
      }, { threshold: [0.5] });

      function setupVideoListeners(v: HTMLVideoElement): void {
        if (!(v instanceof HTMLVideoElement)) return;
        mountGuardMark(v, false);
        if (Number.isFinite(window.__tiktoklytePlaybackRate)) {
          try { v.playbackRate = window.__tiktoklytePlaybackRate; } catch (_) {}
        }
        observer.observe(v);
        if (!v.dataset.hasEndedListener) {
          v.dataset.hasEndedListener = 'true';
          v.addEventListener('ended', function () {
            if (window.autoScrollEnabled && !window.__tiktoklyte_is_dm()) {
              window.scrollFeedBy(window.innerHeight * 0.85);
            }
          });
          v.addEventListener('play', function () {
            activeVideo = v;
            maybeStartupUnmute(v);
          });
          v.addEventListener('volumechange', function () {
            if (!_programmaticAudio && !_mutedByHide && !document.hidden) {
              _userTouchedAudio = true;
              v.dataset.ttnowUserAudio = '1';
            }
          });
        }
      }

      // TikTok virtualizes and recycles feed videos. Re-scan page nodes so
      // each media element receives its handlers only once and prune distant
      // paused buffers to keep GPU/decoder memory low.
      function scanVideoElements() {
        if (!isTikTokPage || document.hidden || window.__tiktoklyte_is_dm()) return;
        var videos = document.querySelectorAll('video');
        var shouldPruneOffscreen = videos.length > 2;
        var viewportH = window.innerHeight || 800;
        for (var i = 0; i < videos.length; i++) {
          var vid = videos[i];
          setupVideoListeners(vid);
          if (shouldPruneOffscreen && vid !== activeVideo && vid.paused && !vid.dataset.ttnowPrunedSrc) {
            var rect = vid.getBoundingClientRect();
            if (rect.bottom < -viewportH * 1.5 || rect.top > viewportH * 1.5) {
              releaseVideoDecoderBuffer(vid, true);
            }
          }
        }
      }

      // ── Downloader Extraction & Bridge ───────────────────────────────────
      function videoIdFromUrl(url: string): string {
        var m = String(url || '').match(/\/(?:video|photo)\/(\d{15,22})/i);
        return m ? m[1] : '';
      }

      function normalizeTikTokPostUrl(url: string): string {
        var raw = String(url || '').trim();
        if (!raw) return '';
        try {
          var u = new URL(raw, window.location.href);
          if (isTikTokHost(u.hostname)) {
            return u.origin + u.pathname;
          }
        } catch (_) {}
        return '';
      }

      function findPostContainerForMedia(mediaEl: Element | null): Element | null {
        if (!mediaEl || !mediaEl.closest) return null;
        return mediaEl.closest('[data-e2e="recommend-list-item-container"], [data-e2e="browse-video"], [data-e2e="user-post-item"], [class*="DivItemContainer"], [class*="DivBrowserModeContainer"], article') || mediaEl.parentElement;
      }

      function postUrlForMedia(mediaEl: Element | null): string {
        var container = findPostContainerForMedia(mediaEl);
        if (container) {
          var link = container.querySelector<HTMLAnchorElement>('a[href*="/video/"], a[href*="/photo/"]');
          if (link && link.href) {
            var u = normalizeTikTokPostUrl(link.href);
            if (videoIdFromUrl(u)) return u;
          }
        }
        var cur = normalizeTikTokPostUrl(window.location.href);
        return videoIdFromUrl(cur) ? cur : '';
      }

      function idFromXgAttribute(val: string | null): string {
        var s = String(val || '').trim();
        if (!s) return '';
        var m = s.match(/(?:^|-)(\d{15,22})$/);
        return m ? m[1] : '';
      }

      function extractVideoIdFromStageDom(stage: Element | null, mediaEl: Element | null, container: Element | null): string {
        var scopes = [stage, mediaEl && mediaEl.parentElement, container];
        for (var s = 0; s < scopes.length; s++) {
          var sc = scopes[s];
          if (!(sc instanceof Element)) continue;
          var link = sc.querySelector<HTMLAnchorElement>('a[href*="/video/"], a[href*="/photo/"]');
          if (link && link.href) {
            var lid = videoIdFromUrl(link.href);
            if (lid) return lid;
          }
          var ownId = idFromXgAttribute(sc.id) || idFromXgAttribute(sc.getAttribute('data-xgplayerid'));
          if (ownId) return ownId;
          var xg = sc.querySelector('[id^="xgwrapper-"], [data-xgplayerid]');
          if (xg) {
            var xid = idFromXgAttribute(xg.id) || idFromXgAttribute(xg.getAttribute('data-xgplayerid'));
            if (xid) return xid;
          }
        }
        for (var el = mediaEl || stage; el instanceof Element; el = el.parentElement) {
          var aid = idFromXgAttribute(el.id) || idFromXgAttribute(el.getAttribute('data-xgplayerid'));
          if (aid) return aid;
          if (el === container) break;
        }
        return '';
      }

      function extractFromRehydration(targetId: string): string {
        const universal = asTikTokApiRecord(window.__UNIVERSAL_DATA_FOR_REHYDRATION__);
        const scope = asTikTokApiRecord(universal?.__DEFAULT_SCOPE__);
        if (scope) {
          const videoDetail = asTikTokApiRecord(scope['webapp.video-detail']);
          const videoInfo = asTikTokApiRecord(videoDetail?.itemInfo);
          const detail = asTikTokApiRecord(videoInfo?.itemStruct);
          if (detail && (!targetId || String(detail.id ?? '') === targetId)) {
            return JSON.stringify(detail) || '';
          }

          for (const key of Object.keys(scope)) {
            const section = asTikTokApiRecord(scope[key]);
            const itemList = asUnknownArray(section?.itemList);
            if (!itemList) continue;
            for (const candidate of itemList) {
              const item = asTikTokApiRecord(candidate);
              if (item && (!targetId || String(item.id || item.aweme_id || '') === targetId)) {
                return JSON.stringify(item) || '';
              }
            }
          }
        }

        const legacyState = asTikTokApiRecord(window.SIGI_STATE);
        const itemModule = asTikTokApiRecord(legacyState?.ItemModule);
        const legacyItem = targetId ? itemModule?.[targetId] : undefined;
        if (legacyItem !== undefined) return JSON.stringify(legacyItem) || '';
        return '';
      }

      function findReactKeyOnElement(el: Element): string {
        var keys;
        try { keys = Object.keys(el); } catch (_) { return ''; }
        var propsKey = '';
        for (var i = 0; i < keys.length; i++) {
          if (keys[i].indexOf('__reactFiber$') === 0) return keys[i];
          if (!propsKey && keys[i].indexOf('__reactProps$') === 0) propsKey = keys[i];
        }
        return propsKey;
      }

      function extractVideoIdFromReactFiber(anchorEl: Element | null): string {
        if (!(anchorEl instanceof Element)) return '';
        try {
          var pickId = function (obj: TikTokApiRecord): string {
            var dataRecord = asTikTokApiRecord(obj.data);
            var candidates: unknown[] = [
              obj.id, obj.itemId, obj.awemeId, obj.aweme_id, obj.videoId,
              obj.videoSource?.id,
              obj.itemInfo?.itemStruct?.id || obj.itemInfo?.itemStruct?.aweme_id,
              obj.itemStruct?.id || obj.itemStruct?.aweme_id,
              obj.item?.id || obj.item?.aweme_id,
              dataRecord?.id || dataRecord?.aweme_id
            ];
            for (var c = 0; c < candidates.length; c++) {
              var v = String(candidates[c] || '');
              if (/^\d{15,22}$/.test(v)) return v;
            }
            return '';
          };
          for (var el: Element | null = anchorEl, hop = 0; el && hop < 12; el = el.parentElement, hop++) {
            var fKey = findReactKeyOnElement(el);
            if (!fKey) continue;
            var fib = asReactFiberNode((el as unknown as Record<string, unknown>)[fKey]);
            if (fKey.indexOf('__reactProps$') === 0) {
              var direct = pickId(fib || {});
              if (direct) return direct;
              continue;
            }
            for (var depth = 0; fib && depth < 35; depth++, fib = asReactFiberNode(fib.return)) {
              var hit = pickId(asTikTokApiRecord(fib.memoizedProps) || {}) || pickId(asTikTokApiRecord(fib.pendingProps) || {});
              if (hit) return hit;
            }
          }
        } catch (_) {}
        return '';
      }

      function extractFromReactFiber(anchorEl: Element | null, targetId: string): string {
        if (!(anchorEl instanceof Element)) return '';
        try {
          var seen = new Set<object>();
          var looksLikeAweme = function (obj: TikTokApiRecord): boolean {
            var id = String(obj.id || obj.aweme_id || '');
            if (!/^\d{15,22}$/.test(id)) return false;
            if (targetId && id !== targetId) return false;
            return Boolean(obj.video || obj.imagePost || obj.image_post_info || obj.desc || obj.author);
          };
          var bfs = function (root: TikTokApiRecord): TikTokApiRecord | null {
            var q: Array<{ v: unknown; d: number }> = [{ v: root, d: 0 }];
            var count = 0;
            while (q.length && count < 100) {
              var cur = q.shift();
              if (!cur || cur.d > 6) continue;
              const arrayValue = asUnknownArray(cur.v);
              if (arrayValue) {
                if (seen.has(arrayValue)) continue;
                seen.add(arrayValue);
                for (const child of arrayValue.slice(0, 32)) {
                  q.push({ v: child, d: cur.d + 1 });
                }
                continue;
              }
              var v = asTikTokApiRecord(cur.v);
              if (!v || v === (window as unknown) || seen.has(v)) continue;
              seen.add(v);
              count++;
              if (looksLikeAweme(v)) return v;
              var keys: string[];
              try { keys = Object.keys(v); } catch (_) { continue; }
              for (var i = 0; i < Math.min(keys.length, 32); i++) {
                var k = keys[i];
                if (k === 'return' || k === 'child' || k === 'sibling' || k === '_owner' || k === 'stateNode') continue;
                q.push({ v: v[k], d: cur.d + 1 });
              }
            }
            return null;
          };
          for (var el: Element | null = anchorEl, hop = 0; el && hop < 12; el = el.parentElement, hop++) {
            var fKey = findReactKeyOnElement(el);
            if (!fKey) continue;
            var fib = asReactFiberNode((el as unknown as Record<string, unknown>)[fKey]);
            if (fKey.indexOf('__reactProps$') === 0) {
              var pHit = fib ? bfs(fib) : null;
              if (pHit) return JSON.stringify(pHit);
              continue;
            }
            for (var depth = 0; fib && depth < 35; depth++, fib = asReactFiberNode(fib.return)) {
              var hit = bfs(asTikTokApiRecord(fib.memoizedProps ?? fib.pendingProps) || fib);
              if (hit) return JSON.stringify(hit);
            }
          }
        } catch (_) {}
        return '';
      }

      function extractAuthorUsernameFromContainer(container: ParentNode | null): string {
        if (!container || typeof container.querySelector !== 'function') return '';
        var authorEl = container.querySelector('[data-e2e="video-author-uniqueid"], [data-e2e="browse-username"], a[href^="/@"]');
        if (!authorEl) return '';
        var href = authorEl.getAttribute && authorEl.getAttribute('href');
        if (href) {
          var hm = String(href).match(/^\/@([^/?#]+)/);
          if (hm && hm[1] && hm[1] !== 'i') return hm[1].trim();
        }
        var raw = String(authorEl.textContent || '').replace(/^@/, '').trim();
        return raw && raw !== 'i' ? raw : '';
      }

      function extractSeedFromDom(container: Element | null, mediaEl: Element | null, postUrl: string, videoIdOverride: string | null): string {
        var scope: ParentNode = container || mediaEl?.parentElement || document;
        var items = [];
        var seen = new Set();
        var vids = scope.querySelectorAll('video');
        for (var i = 0; i < vids.length; i++) {
          var v = vids[i];
          var source = v.querySelector<HTMLSourceElement>('source');
          var src = v.currentSrc || v.src || source?.src || '';
          if (src && /^https?:\/\//i.test(src) && !seen.has(src)) {
            seen.add(src);
            items.push({ kind: 'video', thumbnailUrl: v.poster || '', urls: [src] });
          }
        }
        if (!items.length) {
          var imgs = scope.querySelectorAll('img');
          for (var j = 0; j < imgs.length; j++) {
            var im = imgs[j];
            if (!isPostImage(im)) continue;
            var isrc = im.currentSrc || im.src || '';
            if (isrc && /^https?:\/\//i.test(isrc) && !seen.has(isrc)) {
              seen.add(isrc);
              items.push({ kind: 'image', thumbnailUrl: isrc, urls: [isrc] });
            }
          }
        }
        var captionEl = scope.querySelector('[data-e2e="video-desc"], [data-e2e="browse-video-desc"]');
        var username = extractAuthorUsernameFromContainer(scope);
        var id = videoIdOverride || videoIdFromUrl(postUrl);
        if (!items.length && !id) return '';
        try {
          return JSON.stringify({
            ttnowSeed: true,
            videoId: id,
            username: username,
            postUrl: postUrl || '',
            caption: captionEl ? (captionEl.textContent || '').trim() : '',
            items: items
          });
        } catch (_) {
          return '';
        }
      }

      async function openNativeDownloader(initialUrl: string | null = "", targetMedia: Element | null = null, stage: Element | null = null): Promise<boolean> {
        var container = findPostContainerForMedia(targetMedia || stage);
        var initNorm = normalizeTikTokPostUrl(initialUrl || "");
        var detectedUrl = (videoIdFromUrl(initNorm) ? initNorm : '')
          || (targetMedia ? postUrlForMedia(targetMedia) : '')
          || (stage ? postUrlForMedia(stage) : '')
          || '';
        var id = videoIdFromUrl(detectedUrl)
          || extractVideoIdFromStageDom(stage, targetMedia, container)
          || extractVideoIdFromReactFiber(targetMedia || stage || container)
          || videoIdFromUrl(window.location.href)
          || '';

        var payloadJson = getCachedTikTokItem(id)
          || extractFromRehydration(id)
          || extractFromReactFiber(targetMedia || stage || container, id)
          || '';

        var parsedUser = '';
        var parsedIsPhoto = false;
        if (payloadJson) {
          try {
            var parsed = JSON.parse(payloadJson);
            if (parsed && typeof parsed === 'object') {
              if (!id) {
                var pid = String(parsed.id || parsed.aweme_id || parsed.videoId || '');
                if (/^\d{15,22}$/.test(pid)) id = pid;
              }
              parsedUser = String(
                (parsed.author && parsed.author.uniqueId) ||
                parsed.authorUniqueId ||
                parsed.username ||
                ''
              ).replace(/^@/, '').trim();
              parsedIsPhoto = Boolean(parsed.imagePost || parsed.image_post_info);
            }
          } catch (_) {}
        }

        if (!parsedUser) {
          parsedUser = extractAuthorUsernameFromContainer(container);
        }
        if (id && !videoIdFromUrl(detectedUrl)) {
          detectedUrl = 'https://www.tiktok.com/@' + (parsedUser || 'i') + '/' + (parsedIsPhoto ? 'photo' : 'video') + '/' + id;
        }
        if (!payloadJson) {
          payloadJson = extractSeedFromDom(container, targetMedia, detectedUrl, id) || '';
        }

        var itemIndex: number | null = null;
        var itemHint = '';
        if (targetMedia instanceof HTMLImageElement) {
          itemHint = targetMedia.currentSrc || targetMedia.src || '';
          var mediaScope = stage || container;
          if (mediaScope) {
            var slideImgs = Array.from(mediaScope.querySelectorAll('img')).filter(isPostImage);
            var matchedIdx = slideImgs.indexOf(targetMedia);
            if (matchedIdx < 0 && itemHint) {
              matchedIdx = slideImgs.findIndex(function (im) {
                return (im.currentSrc || im.src || '') === itemHint;
              });
            }
            if (matchedIdx >= 0 && slideImgs.length > 1) {
              itemIndex = matchedIdx;
            }
          }
        } else if (targetMedia instanceof HTMLVideoElement) {
          itemHint = targetMedia.poster || '';
        }

        if (!getInvoke()) {
          showToast('Cầu nối Trình tải xuống TikTok-Lyte không khả dụng');
          return false;
        }
        try {
          await nativeInvoke('open_downloader_window', {
            url: detectedUrl || null,
            payloadJson: payloadJson || null,
            itemIndex: itemIndex,
            itemHint: itemHint || null,
            theme: 'dark'
          });
          return true;
        } catch (err) {
          var reason = err instanceof Error ? err.message : (typeof err === 'string' ? err : String(err));
          try { console.error('[TikTok-Lyte] open_downloader_window failed:', err); } catch (_) {}
          showToast(reason
            ? ('Không thể mở Trình tải xuống TikTok-Lyte: ' + reason)
            : 'Không thể mở Trình tải xuống TikTok-Lyte');
          return false;
        }
      }

      // A payload is only worth submitting if it plausibly contains post data.
      // TikTok's unsigned /api/item/detail endpoint answers HTTP 200 with an
      // error JSON body — accepting it verbatim would short-circuit every
      // later fallback (page fetch, React fiber) and guarantee probe failure.
      function payloadLooksUseful(raw: string): boolean {
        if (!raw || typeof raw !== 'string') return false;
        return raw.indexOf('itemStruct') !== -1
          || raw.indexOf('aweme_detail') !== -1
          || raw.indexOf('playAddr') !== -1
          || raw.indexOf('bitrateInfo') !== -1
          || raw.indexOf('imagePost') !== -1
          || raw.indexOf('"itemList"') !== -1
          || raw.indexOf('"aweme_list"') !== -1
          || raw.indexOf('SIGI_STATE') !== -1
          || raw.indexOf('__UNIVERSAL_DATA_FOR_REHYDRATION__') !== -1
          || raw.indexOf('"ttnowSeed"') !== -1;
      }

      // Mine the live React tree / DOM around the playing video. The fiber
      // holds the full aweme object (playAddr, bitrateInfo, author) even when
      // rehydration caches and signed API endpoints come up empty.
      function probeFiberPayload(id: string, targetUrl: string): string {
        try {
          var pv: HTMLVideoElement | null = null;
          var allVids = document.querySelectorAll('video');
          for (var vi = 0; vi < allVids.length; vi++) {
            var cand = allVids[vi];
            if (!cand.paused && cand.readyState > 1) { pv = cand; break; }
          }
          pv = pv || allVids[0] || null;
          var anchor = pv ? (findPostContainerForMedia(pv) || pv) : null;
          if (!anchor) return '';
          return extractFromReactFiber(anchor, id)
            || extractSeedFromDom(anchor, pv, targetUrl || '', id)
            || '';
        } catch (_) {
          return '';
        }
      }

      // Fetch text with a hard deadline — the Rust probe budget is 15s and
      // sequential fetches must share ONE budget instead of each getting its
      // own timeout (worst case used to be 7+6=13s plus invoke latency).
      function fetchTextWithTimeout(
        url: string,
        ms: number,
        deadline: number,
        forceRefresh: boolean = false
      ): Promise<string> {
        return new Promise(function (resolve) {
          var remaining = deadline ? (deadline - Date.now()) : ms;
          if (remaining <= 200) { resolve(''); return; }
          if (ms > remaining) ms = remaining;
          var ctrl = typeof AbortController === 'function' ? new AbortController() : null;
          var done = false;
          var finish = function (val: string) {
            if (done) return;
            done = true;
            window.clearTimeout(timer);
            resolve(val || '');
          };
          var timer = window.setTimeout(function () {
            try { if (ctrl) ctrl.abort(); } catch (_) {}
            finish('');
          }, ms);
          var requestInit: RequestInit = {
            credentials: 'include',
            signal: ctrl ? ctrl.signal : undefined
          };
          if (forceRefresh) {
            // Avoid a stale signed URL from the WebView HTTP cache.
            requestInit.cache = 'no-store';
            requestInit.headers = {
              'Cache-Control': 'no-cache',
              'Pragma': 'no-cache'
            };
          }
          window.fetch(url, requestInit).then(function (res) {
            return res && res.ok ? res.text() : '';
          }).then(finish).catch(function () { finish(''); });
        });
      }

      // Try a same-origin JSON endpoint, ingest it into the item cache, and
      // return whichever payload looks useful (cached aweme or raw body).
      async function probeApiEndpoint(
        url: string,
        id: string,
        deadline: number,
        forceRefresh: boolean = false
      ): Promise<string> {
        var txt = await fetchTextWithTimeout(url, 5000, deadline, forceRefresh);
        if (!txt) return '';
        try { ingestTikTokJsonText(txt); } catch (_) {}
        // During a forced refresh, never return an older cache entry.
        if (forceRefresh) return payloadLooksUseful(txt) ? txt : '';
        var cached = id ? getCachedTikTokItem(id) : '';
        if (payloadLooksUseful(cached)) return cached;
        return payloadLooksUseful(txt) ? txt : '';
      }

      async function probePostForDownloader(
        requestId: string,
        targetUrl: string,
        forceRefresh: boolean = false
      ): Promise<boolean> {
        if (!requestId || !getInvoke()) return false;
        var id = videoIdFromUrl(targetUrl);
        var canFetch = typeof window.fetch === 'function';
        // Stay under the 15s Rust-side probe budget with margin for invoke.
        var deadline = Date.now() + 13000;
        var payloadJson = forceRefresh
          ? ''
          : (getCachedTikTokItem(id) || extractFromRehydration(id) || '');

        // Same-origin API endpoints are the only acceptable source for a
        // forced refresh; cached React/re-hydration payloads may contain the
        // exact expired signature that triggered this retry.
        if (id && canFetch) {
          var endpoints = [
            'https://www.tiktok.com/api/item/detail/?itemId=',
            'https://www.tiktok.com/node/share/item/detail/?itemId='
          ];
          for (var ei = 0; !payloadJson && ei < endpoints.length; ei++) {
            payloadJson = await probeApiEndpoint(
              endpoints[ei] + encodeURIComponent(id),
              id,
              deadline,
              forceRefresh
            );
          }
        }
        if (!payloadJson && !forceRefresh) {
          payloadJson = probeFiberPayload(id, targetUrl) || '';
        }
        // HTML fallbacks also use no-store headers on a forced refresh.
        var pages: Array<[string, number]> = [];
        if (/^https?:\/\//i.test(targetUrl || '')) pages.push([targetUrl, 5000]);
        if (id) pages.push(['https://www.tiktok.com/embed/v2/' + encodeURIComponent(id), 4000]);
        for (var pi = 0; canFetch && !payloadJson && pi < pages.length; pi++) {
          var html = await fetchTextWithTimeout(
            pages[pi][0],
            pages[pi][1],
            deadline,
            forceRefresh
          );
          if (payloadLooksUseful(html)) payloadJson = html;
        }
        try {
          await nativeInvoke('submit_downloader_probe', {
            requestId: requestId,
            payloadJson: payloadJson || ''
          });
          return true;
        } catch (_) {
          return false;
        }
      }

      // ── Photo-post Drag Navigation ────────────────────────────────────

      var CAROUSEL_DRAG_THRESHOLD = 60;
      var CAROUSEL_CLAIM_PX = 6;
      var _carouselDrag: CarouselDragState | null = null;
      var _suppressClickUntil = 0;
      var _suppressClickWrap: Element | null = null;

      function findEdgeButtons(wrap: Element, r: DOMRect): { next: HTMLButtonElement; prev: HTMLButtonElement } | null {
        var buttons = wrap.querySelectorAll<HTMLButtonElement>('button');
        var leftBtn: HTMLButtonElement | null = null, rightBtn: HTMLButtonElement | null = null;
        for (var j = 0; j < buttons.length; j++) {
          var br = buttons[j].getBoundingClientRect();
          if (br.width === 0 || br.height === 0) continue;
          var insideX = br.left >= r.left - 10 && br.right <= r.right + 10;
          var vCentered = Math.abs((br.top + br.height / 2) - (r.top + r.height / 2)) <= r.height / 2;
          if (!insideX || !vCentered) continue;
          if (br.right < r.left + r.width / 2 && br.left < r.left + r.width * 0.35) leftBtn = buttons[j];
          if (br.left > r.left + r.width / 2 && br.right > r.right - r.width * 0.35) rightBtn = buttons[j];
        }
        return (leftBtn && rightBtn) ? { next: rightBtn, prev: leftBtn } : null;
      }

      function findCarouselTrack(wrap: Element): HTMLElement | null {
        var t = wrap.querySelector<HTMLElement>('[style*="transform"]');
        if (t && t.querySelectorAll('img').length >= 2) return t;
        var cands = wrap.querySelectorAll<HTMLDivElement>('div');
        for (var i = 0; i < cands.length; i++) {
          var c = cands[i];
          if (c.querySelectorAll('img').length >= 2 && (c.style.transform || c.style.transition)) return c;
        }
        return null;
      }

      function isPostImage(img: Element): img is HTMLImageElement {
        if (!(img instanceof HTMLImageElement) || !img.isConnected) return false;
        if (img.getAttribute('aria-hidden') === 'true' || img.src.startsWith('data:')) return false;
        if (img.closest('header, nav, [class*="Comment"], [class*="SideNav"], [class*="Avatar"], [data-e2e*="avatar"], #__tiktoklyte_about')) return false;
        if (!img.closest('main, [role="dialog"], [class*="DivBrowserModeContainer"]')) return false;
        const width = img.naturalWidth || 0;
        const height = img.naturalHeight || 0;
        if (width > 0 && (width < 160 || height < 160)) return false;
        const style = getComputedStyle(img);
        if (style.display === 'none' || style.visibility === 'hidden') return false;
        const rect = img.getBoundingClientRect();
        return rect.width >= 180 && rect.height >= 150;
      }

      function findPhotoContext(target: Element): PhotoContext | null {
        var el: Element | null = target;
        for (var depth = 0; el && depth < 8; depth++, el = el.parentElement) {
          if (!el.querySelectorAll || el === document.body || el === document.documentElement) continue;
          var next = el.querySelector<HTMLButtonElement>('[data-e2e="arrow-next"]');
          var prev = el.querySelector<HTMLButtonElement>('[data-e2e="arrow-prev"]');
          if (next && prev) {
            return { wrap: el, next: next, prev: prev, track: findCarouselTrack(el), single: false };
          }
          if (el.querySelector('video')) return null;
          var imgs = el.querySelectorAll('img');
          var big = 0;
          for (var i = 0; i < imgs.length; i++) {
            if ((imgs[i].naturalWidth || imgs[i].width || 0) >= 200) big++;
          }
          var r = el.getBoundingClientRect();
          if (r.width > 0 && (r.width < 200 || r.height < 150)) continue;
          if (imgs.length >= 2) {
            if (r.width > 0 && big < 2) continue;
            var fb = findEdgeButtons(el, r);
            if (fb) return { wrap: el, next: fb.next, prev: fb.prev, track: findCarouselTrack(el), single: false };
            continue;
          }
          if (r.width > 0 && big < 1) continue;
          if (imgs.length < 1) continue;
          return { wrap: el, next: null, prev: null, track: null, single: true };
        }
        return null;
      }

      document.addEventListener('pointerdown', function (e) {
        if (window.__tiktoklyte_is_dm()) return;
        const target = asElement(e.target);
        if (!target || target.closest('input, textarea, select, [contenteditable=""], [contenteditable="true"]')) return;
        var ctx = findPhotoContext(target);
        if (!ctx) return;
        _carouselDrag = {
          ctx: ctx,
          startX: e.clientX, startY: e.clientY,
          dx: 0, dy: 0, active: false, bailed: false, moved: false,
          savedTrackStyle: ctx.track ? ctx.track.getAttribute('style') : null
        };
      }, { capture: true, signal: pageSignal });

      document.addEventListener('pointermove', function (e) {
        if (!_carouselDrag) return;
        var d = _carouselDrag;
        d.dx = e.clientX - d.startX;
        d.dy = e.clientY - d.startY;
        if (Math.abs(d.dx) + Math.abs(d.dy) > 6) d.moved = true;
        if (!d.active) {
          if (Math.abs(d.dy) > 14 && Math.abs(d.dy) > Math.abs(d.dx)) {
            d.bailed = true;
            return;
          }
          if (Math.abs(d.dx) <= CAROUSEL_CLAIM_PX || Math.abs(d.dx) <= Math.abs(d.dy)) return;
          d.active = true;
        }
        e.preventDefault();
        if (d.ctx.track) {
          d.ctx.track.style.transition = 'none';
          d.ctx.track.style.transform = 'translateX(' + d.dx + 'px)';
        }
      }, { capture: true, signal: pageSignal });

      function resetCarouselDrag() {
        if (!_carouselDrag) return null;
        var d = _carouselDrag;
        _carouselDrag = null;
        if (d.ctx.track) {
          if (d.savedTrackStyle === null) d.ctx.track.removeAttribute('style');
          else d.ctx.track.setAttribute('style', d.savedTrackStyle);
        }
        return d;
      }

      document.addEventListener('pointerup', function () {
        var d = resetCarouselDrag();
        if (!d) return;
        if (d.bailed || !d.active || Math.abs(d.dx) < CAROUSEL_DRAG_THRESHOLD) {
          if (d.moved) { _suppressClickUntil = Date.now() + 400; _suppressClickWrap = d.ctx.wrap; }
          return;
        }
        if (d.dx < 0 && d.ctx.next) d.ctx.next.click();
        else if (d.dx > 0 && d.ctx.prev) d.ctx.prev.click();
        if (d.moved) { _suppressClickUntil = Date.now() + 400; _suppressClickWrap = d.ctx.wrap; }
      }, { capture: true, signal: pageSignal });

      document.addEventListener('pointercancel', resetCarouselDrag, { capture: true, signal: pageSignal });
      window.addEventListener('blur', resetCarouselDrag, { signal: pageSignal });

      document.addEventListener('click', function (e) {
        const target = asElement(e.target);
        if (target?.closest('[data-e2e="arrow-prev"], [data-e2e="arrow-next"]')) return;
        if (Date.now() < _suppressClickUntil && _suppressClickWrap &&
          target && _suppressClickWrap.contains(target)) {
          e.preventDefault();
          e.stopPropagation();
        }
      }, { capture: true, signal: pageSignal });

      // ── Unified Debounced MutationObserver (Zero full-page innerText) ────
      var _scanTimer: number | null = null;
      var _lastScrollScanAt = 0;
      function scheduleStageScan(delayMs = 0): void {
        if (_scanTimer !== null) return;
        var base = isLinuxWebKitRuntime() ? 450 : 140;
        var wait = typeof delayMs === 'number' ? delayMs : base;
        if (Date.now() - _lastScrollScanAt < 300) {
          wait = Math.max(wait, isLinuxWebKitRuntime() ? 500 : 250);
        }
        _scanTimer = window.setTimeout(function () {
          _scanTimer = null;
          _lastScrollScanAt = Date.now();
          scanVideoElements();
        }, wait);
      }

      function cleanupDetachedMedia(node: Node): void {
        if (!(node instanceof Element)) return;
        const videos = node instanceof HTMLVideoElement
          ? [node]
          : Array.from(node.querySelectorAll<HTMLVideoElement>('video'));
        videos.forEach(function (video) {
          releaseVideoDecoderBuffer(video, false);
          if (activeVideo === video) {
            activeVideo = null;
            _intendedPlaying = false;
          }
        });
        _playingAudios = _playingAudios.filter(function (audio) { return audio.isConnected; });
      }

      var stageMutationObserver = new MutationObserver(function (mutations) {
        var needsScan = false;
        for (var i = 0; i < mutations.length; i++) {
          var removed = mutations[i].removedNodes;
          for (var r = 0; r < removed.length; r++) {
            if (!removed[r].isConnected) cleanupDetachedMedia(removed[r]);
          }
          var added = mutations[i].addedNodes;
          for (var j = 0; j < added.length; j++) {
            var node = added[j];
            if (!(node instanceof Element)) continue;
            if (node.id === 'TikTok-Lyte-toast') continue;
            if (node instanceof HTMLVideoElement) {
              setupVideoListeners(node);
              needsScan = true;
            } else {
              if (!needsScan && node.querySelector('video, img')) needsScan = true;
              if (checkAuthToastNodes(node)) {
                var handle = getTikTokUserHandle();
                var nextTitle = handle ? ('tiktoklyte:' + handle) : 'tiktoklyte_LOGGED_IN';
                if (document.title !== nextTitle) document.title = nextTitle;
              }
            }
          }
        }
        if (needsScan) scheduleStageScan();
      });
      stageMutationObserver.observe(document.documentElement, { childList: true, subtree: true });

      window.addEventListener('beforeunload', function () {
        pageAbort?.abort();
        stageMutationObserver.disconnect();
        observer.disconnect();
        if (_scanTimer !== null) window.clearTimeout(_scanTimer);
        if (_pollTimer !== null) window.clearTimeout(_pollTimer);
        if (window._toastTimeout) window.clearTimeout(window._toastTimeout);
        for (var ti = 0; ti < _themeTimers.length; ti++) {
          window.clearTimeout(_themeTimers[ti]);
        }
        _themeTimers = [];
        document.querySelectorAll<HTMLVideoElement>('video').forEach(mountGuardReleaseTree);
        _ttnowItemCache.clear();
        _ttnowCacheBytes = 0;
        _playingAudios = [];
        _scrollContainerCache = { el: null, at: 0 };
        _suppressClickWrap = null;
        _carouselDrag = null;
        activeVideo = null;
      }, { once: true });

      window.addEventListener('scroll', function () {
        scheduleStageScan();
      }, { capture: true, passive: true, signal: pageSignal });
      window.addEventListener('resize', function () {
        scheduleStageScan();
      }, { passive: true, signal: pageSignal });

      if (document.readyState === 'complete') {
        scanVideoElements();
      } else {
        window.addEventListener('load', scanVideoElements, { once: true, signal: pageSignal });
      }

      // ── 5b. Pause-on-Minimize & Resume-on-Restore ────────────────────────
      window.__onWindowHidden = function () {
        _scrollContainerCache = { el: null, at: 0 };
        pruneTikTokItemCache(8, 512 * 1024);
        var v = fallbackActiveVideo();
        var wasPlaying = !!(v && !v.paused);
        _playingAudios = Array.from(document.querySelectorAll('audio')).filter(function (a) { return !a.paused; });
        _resumeOnVisible = _intendedPlaying || wasPlaying || _playingAudios.length > 0;
        window.pauseAllVideos();
        if (wasPlaying && v && !window.__tiktoklyte_is_dm()) {
          try {
            var r = v.getBoundingClientRect();
            var cx = (r && r.width) ? r.left + r.width / 2 : window.innerWidth / 2;
            var cy = (r && r.height) ? r.top + r.height / 2 : window.innerHeight / 2;
            v.dispatchEvent(new MouseEvent('click', {
              bubbles: true, cancelable: true, clientX: cx, clientY: cy, view: window
            }));
            if (!v.paused) v.pause();
          } catch (_) {}
          _wasMutedBeforeHide = v.muted;
          _mutedByHide = !v.muted;
          if (!v.muted) v.muted = true;
        }
        // Flush decoder/network readahead buffers on non-active/offscreen videos and set
        // preload='none' everywhere so delayed WebView2 suspension drops RAM/VRAM.
        var vh = window.innerHeight || 800;
        document.querySelectorAll<HTMLVideoElement>('video').forEach(function (vid) {
          if (vid !== v) {
            var rect = vid.getBoundingClientRect();
            if (rect.bottom < -vh * 0.25 || rect.top > vh * 1.25) {
              releaseVideoDecoderBuffer(vid, true);
              return;
            }
          }
          vid.preload = 'none';
        });
      };

      window.__resumeIfNeeded = function () {
        var v = fallbackActiveVideo();
        if (v) restorePrunedVideoSource(v);
        if (!_resumeOnVisible) return;
        _resumeOnVisible = false;
        if (v) {
          if (_mutedByHide) {
            _programmaticAudio = true;
            try { v.muted = _wasMutedBeforeHide; } finally { _programmaticAudio = false; }
            _mutedByHide = false;
          }
          if (v.paused) {
            var p2 = v.play();
            if (p2 && p2.catch) p2.catch(function () {});
          }
        }
        var audiosToResume = _playingAudios.filter(function (audio) { return audio.isConnected; });
        _playingAudios = [];
        audiosToResume.forEach(function (audio) {
          if (audio.paused) {
            var p = audio.play();
            if (p && p.catch) p.catch(function () {});
          }
        });
      };

      window.__tiktoklytePauseReport = function () {
        var v = fallbackActiveVideo();
        var media = document.querySelectorAll('video, audio').length;
        return JSON.stringify({
          media: media,
          active: v ? {
            paused: v.paused,
            muted: v.muted,
            time: Math.round((v.currentTime || 0) * 10) / 10
          } : null,
          intended: _intendedPlaying,
          resumeFlag: _resumeOnVisible,
          isDM: window.__tiktoklyte_is_dm()
        });
      };

      document.addEventListener('visibilitychange', function () {
        if (document.hidden) {
          window.__onWindowHidden();
        } else {
          window.__resumeIfNeeded();
          reportThemeBackground(false);
          window.__tiktoklyteEnsureForegroundAudio();
        }
        syncPollTick();
      }, { signal: pageSignal });

      // ── Theme Background Sync (TTNOWBG:r,g,b) ────────────────────────────
      var _lastThemeBgKey: string | null = null;
      var _themeTimers: number[] = [];
      function reportThemeBackground(force: boolean): void {
        try {
          if (!isTikTokPage) return;
          if (!force && document.hidden) return;
          var body = document.body;
          if (!body) return;
          var bg = getComputedStyle(body).backgroundColor;
          if (!bg) return;
          var alpha = bg.match(/^rgba\([^)]*,\s*([\d.]+)\)$/);
          if (alpha && parseFloat(alpha[1]) < 1) return;
          var m = bg.match(/rgba?\((\d+)[,\s]+(\d+)[,\s]+(\d+)/);
          if (!m) return;
          var key = m[1] + ',' + m[2] + ',' + m[3];
          if (key === _lastThemeBgKey) return;
          _lastThemeBgKey = key;
          document.title = 'TTNOWBG:' + key;
        } catch (_) {}
      }
      [400, 1500, 4000].forEach(function (ms) {
        _themeTimers.push(window.setTimeout(function () { reportThemeBackground(false); }, ms));
      });

      // ── Playback Helpers ─────────────────────────────────────────────────
      window.pauseAllVideos = function () {
        document.querySelectorAll<HTMLMediaElement>('video, audio').forEach(function (m) {
          if (!m.paused) m.pause();
        });
      };

      window.togglePlayPause = function () {
        if (window.__tiktoklyte_is_dm()) {
          showToast('Điều khiển phát không khả dụng trong mục Tin nhắn');
          return false;
        }
        var v = fallbackActiveVideo();
        if (!v) {
          showToast('Không tìm thấy video để phát hoặc tạm dừng');
          return false;
        }
        if (v.paused) {
          restorePrunedVideoSource(v);
          var p = v.play();
          if (p && p.catch) {
            p.catch(function () { showToast('TikTok không cho phép phát video này'); });
          }
          _intendedPlaying = true;
          return true;
        }
        v.pause();
        _intendedPlaying = false;
        return true;
      };

      window.toggleMute = function () {
        if (window.__tiktoklyte_is_dm()) {
          showToast('Điều khiển âm thanh không khả dụng trong mục Tin nhắn');
          return false;
        }
        var v = fallbackActiveVideo();
        if (!v) {
          showToast('Không tìm thấy video để bật hoặc tắt tiếng');
          return false;
        }
        _userTouchedAudio = true;
        v.dataset.ttnowUserAudio = '1';
        v.muted = !v.muted;
        showToast(v.muted ? 'Đã tắt tiếng' : 'Đã bật tiếng');
        return true;
      };

      window.seekBy = function (delta) {
        if (window.__tiktoklyte_is_dm()) {
          showToast('Không thể tua video trong mục Tin nhắn');
          return false;
        }
        var v = fallbackActiveVideo();
        if (!v) {
          showToast('Không tìm thấy video để tua');
          return false;
        }
        if (!isFinite(v.duration) || v.duration <= 0) {
          showToast('Video này không hỗ trợ tua thời gian');
          return false;
        }
        try {
          v.currentTime = Math.min(Math.max(0, v.currentTime + delta), v.duration);
          showToast(delta > 0 ? 'Đã tua tới 5 giây' : 'Đã tua lùi 5 giây');
          return true;
        } catch (_) {
          showToast('Không thể tua video tại thời điểm này');
          return false;
        }
      };

      window.togglePip = function () {
        var v = fallbackActiveVideo();
        if (!v) {
          showToast('Không tìm thấy video để bật hình trong hình');
          return false;
        }
        if (document.pictureInPictureElement) {
          document.exitPictureInPicture().then(function () {
            showToast('Đã tắt hình trong hình');
          }).catch(function () {
            showToast('Không thể thoát chế độ hình trong hình');
          });
          return true;
        }
        if (!document.pictureInPictureEnabled || !v.requestPictureInPicture) {
          showToast('Trình duyệt hoặc video này không hỗ trợ hình trong hình');
          return false;
        }
        v.requestPictureInPicture().then(function () {
          showToast('Đã bật hình trong hình');
        }).catch(function () {
          showToast('TikTok không cho phép mở hình trong hình cho video này');
        });
        return true;
      };

      window.setPlaybackRate = function (rate: number) {
        if (!Number.isFinite(rate) || rate < 0.25 || rate > 4) {
          showToast('Tốc độ phát không hợp lệ');
          return false;
        }
        window.__tiktoklytePlaybackRate = rate;
        var videos = document.querySelectorAll<HTMLVideoElement>('video');
        videos.forEach(function (video) {
          try { video.playbackRate = rate; } catch (_) {}
        });
        if (videos.length === 0) {
          showToast('Đã lưu tốc độ ' + rate.toFixed(1) + 'x cho video tiếp theo');
        } else {
          showToast('Tốc độ phát: ' + rate.toFixed(1) + 'x');
        }
        return true;
      };

      function triggerPngDownload(dataUrl: string): void {
        var a = document.createElement('a');
        a.href = dataUrl;
        a.download = 'TikTok-Lyte-frame-' + Date.now() + '.png';
        document.body.appendChild(a);
        a.click();
        a.remove();
        showToast('Đã chụp khung hình');
      }

      function notifyCorsFrameBlocked(): void {
        showToast('TikTok CORS đã chặn thao tác chụp khung hình');
      }

      window.captureFrame = function () {
        const v = fallbackActiveVideo();
        if (!v || !v.videoWidth || !v.videoHeight) {
          showToast('Không có khung hình video khả dụng');
          return;
        }
        try {
          var c = document.createElement('canvas');
          c.width = v.videoWidth;
          c.height = v.videoHeight;
          const context = c.getContext('2d');
          if (!context) throw new Error('Canvas 2D context is unavailable');
          context.drawImage(v, 0, 0);
          triggerPngDownload(c.toDataURL('image/png'));
        } catch (_) {
          // CORS-tainted video element fallback: retry via temporary CORS-enabled clone at currentTime
          var src = v.currentSrc || v.src;
          if (!src || src.indexOf('blob:') === 0) {
            notifyCorsFrameBlocked();
            return;
          }
          try {
            var tmp = document.createElement('video');
            tmp.crossOrigin = 'anonymous';
            tmp.muted = true;
            tmp.preload = 'auto';
            var done = false;
            var cleanup = function () {
              tmp.removeAttribute('src');
              tmp.load();
            };
            var timer = window.setTimeout(function () {
              if (!done) {
                done = true;
                cleanup();
                notifyCorsFrameBlocked();
              }
            }, 3500);
            tmp.addEventListener('seeked', function () {
              if (done) return;
              done = true;
              window.clearTimeout(timer);
              try {
                var c2 = document.createElement('canvas');
                c2.width = tmp.videoWidth || v.videoWidth;
                c2.height = tmp.videoHeight || v.videoHeight;
                const context = c2.getContext('2d');
                if (!context) throw new Error('Canvas 2D context is unavailable');
                context.drawImage(tmp, 0, 0);
                triggerPngDownload(c2.toDataURL('image/png'));
              } catch (_) {
                notifyCorsFrameBlocked();
              } finally {
                cleanup();
              }
            }, { once: true });
            tmp.addEventListener('loadeddata', function () {
              try { tmp.currentTime = v.currentTime || 0; } catch (_) {}
            }, { once: true });
            tmp.addEventListener('error', function () {
              if (!done) {
                done = true;
                window.clearTimeout(timer);
                cleanup();
                notifyCorsFrameBlocked();
              }
            }, { once: true });
            tmp.src = src;
          } catch (_) {
            notifyCorsFrameBlocked();
          }
        }
      };

      window.copyCurrentUrl = function () {
        var url = window.location.href;
        function reportCopyResult(ok: boolean): void {
          showToast(ok ? 'Đã sao chép URL' : 'Không thể sao chép — hãy chọn và sao chép URL trên thanh địa chỉ');
        }
        function fallbackCopy(): void {
          var ta = document.createElement('textarea');
          ta.value = url;
          ta.style.position = 'fixed';
          ta.style.opacity = '0';
          document.body.appendChild(ta);
          ta.select();
          var ok = false;
          try { ok = document.execCommand('copy'); } catch (_) {}
          ta.remove();
          reportCopyResult(ok);
        }
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(url).then(
            function () { reportCopyResult(true); },
            fallbackCopy
          );
        } else {
          fallbackCopy();
        }
      };

      // ── 6. Native Desktop Navigation Engine ──────────────────────────────
      function isTextField(el: Element | null): boolean {
        return !!el && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT'
          || (el instanceof HTMLElement
            && (el.isContentEditable || el.getAttribute('contenteditable') === 'true')));
      }

      window.addEventListener('keydown', function (e) {
        var ae = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        if (isTextField(ae) || isTextField(asElement(e.target))) {
          window.__tiktoklyte_typing = true;
          if (e.key === 'Escape' && ae) {
            try { ae.blur(); } catch (_) {}
            window.__tiktoklyte_typing = false;
          }
          return;
        }
        window.__tiktoklyte_typing = false;
        if (e.ctrlKey || e.metaKey || e.altKey) return;

        if (ae?.tagName === 'BUTTON') {
          if (e.key === 'Escape') {
            try { ae.blur(); } catch (_) {}
          }
          return;
        }

        var key = e.key.toLowerCase();
        if (e.key === 'ArrowDown' || key === 'j') {
          window.scrollFeedBy(window.innerHeight * 0.85);
        } else if (e.key === 'ArrowUp' || key === 'k') {
          window.scrollFeedBy(-window.innerHeight * 0.85);
        } else if (e.code === 'Space') {
          e.preventDefault();
          window.togglePlayPause();
        } else if (e.key === 'ArrowLeft') {
          window.seekBy(-5);
        } else if (e.key === 'ArrowRight') {
          window.seekBy(5);
        } else if (key === 'm') {
          window.toggleMute();
        } else if (key === 'p') {
          window.togglePip();
        } else if (key === 's') {
          window.captureFrame();
        } else if (key === 'a') {
          window.toggleAutoScroll();
        } else if (key === 'r') {
          window.location.reload();
        }
      }, { capture: true, signal: pageSignal });

      window.addEventListener('focusout', function (e) {
        if (isTextField(asElement(e.target)) && !isTextField(asElement(document.activeElement))) {
          window.__tiktoklyte_typing = false;
        }
      }, { capture: true, signal: pageSignal });

      // ── 7. Adaptive Idle-Aware Polling (Handle + Stage + BG Sync) ────────
      var POLL_ACTIVE_MS = 1000;
      var POLL_IDLE_MS = 5000;
      var POLL_DEEP_IDLE_MS = 15000;
      var USER_IDLE_AFTER_MS = 15000;
      var USER_DEEP_IDLE_AFTER_MS = 60000;
      var _lastActivity = Date.now();
      var _pollTimer: number | null = null;
      var _pollRunning = false;
      var _lastRoute = window.location.href;
      var _lastReportedHandle = '';

      function pollIntervalMs() {
        var idleFor = Date.now() - _lastActivity;
        if (idleFor >= USER_DEEP_IDLE_AFTER_MS) return POLL_DEEP_IDLE_MS;
        if (idleFor >= USER_IDLE_AFTER_MS) return POLL_IDLE_MS;
        return POLL_ACTIVE_MS;
      }

      function pollTick() {
        _pollTimer = null;
        if (document.hidden || _pollRunning) return;
        _pollRunning = true;
        try {
          var handle = getTikTokUserHandle();
          if (handle && handle !== _lastReportedHandle) {
            _lastReportedHandle = handle;
            document.title = 'tiktoklyte:' + handle;
          }
          var curRoute = window.location.href;
          if (curRoute !== _lastRoute) {
            _lastRoute = curRoute;
            scheduleStageScan(100);
          }
          var startupVideo = (activeVideo && activeVideo.isConnected)
            ? activeVideo
            : (Date.now() <= _startupGraceUntil ? document.querySelector<HTMLVideoElement>('video') : null);
          maybeStartupUnmute(startupVideo);
        } catch (_) {
        } finally {
          _pollRunning = false;
        }
        armPollTick();
      }

      function armPollTick() {
        if (_pollTimer !== null || document.hidden) return;
        _pollTimer = window.setTimeout(pollTick, pollIntervalMs());
      }

      function syncPollTick() {
        if (_pollTimer !== null) {
          window.clearTimeout(_pollTimer);
          _pollTimer = null;
        }
        armPollTick();
      }

      function markUserActive() {
        _lastActivity = Date.now();
        syncPollTick();
      }

      window.addEventListener('pointerdown', markUserActive, { capture: true, passive: true, signal: pageSignal });
      window.addEventListener('keydown', markUserActive, { capture: true, passive: true, signal: pageSignal });
      window.addEventListener('wheel', markUserActive, { capture: true, passive: true, signal: pageSignal });
      armPollTick();

      // ── 8. Global External Link Opener ───────────────────────────────────
      window.__tiktoklyte_open = function (url) {
        const invoke = getInvoke();
        if (invoke) {
          invoke('open_external_url', { url: url }).catch(function () {
            window.open(url, '_blank');
          });
        } else {
          window.open(url, '_blank');
        }
      };

      // ── 9. Link-Aware External Handler ───────────────────────────────────
      document.addEventListener('click', function (e) {
        var target = asElement(e.target);
        var a = target?.closest<HTMLAnchorElement>('a') || null;
        if (!a) return;
        var href = a.getAttribute('href') || a.href || '';
        if (!href || href.indexOf('#') === 0 || href.indexOf('javascript:') === 0) return;

        var isExternal = false;
        try {
          var u = new URL(href, window.location.href);
          var host = u.hostname.toLowerCase();
          var isTikTok = isTikTokHost(host);
          var isLocal = host === 'localhost' || host === '127.0.0.1' || host === '[::1]'
            || host === 'tauri.localhost' || host === 'ipc.localhost' || host.endsWith('.localhost')
            || u.protocol === 'file:' || u.protocol === 'tauri:';

          // Keep relationship links in this WebView without forcing a
          // document navigation. TikTok owns these client-side routes; a
          // location.assign() can be redirected back to the profile after
          // the SPA hydrates. Let TikTok's router process the click normally.
          var isRelationshipRoute = /^\/@[^/]+\/(?:followers|following)\/?$/i.test(u.pathname);
          if (isTikTok && isRelationshipRoute && a.target.toLowerCase() === '_blank') {
            a.target = '_self';
          }
          if (!isTikTok && !isLocal && (u.protocol === 'http:' || u.protocol === 'https:')) {
            isExternal = true;
          }
        } catch (_) {}

        if (isExternal) {
          e.preventDefault();
          e.stopImmediatePropagation();
          window.__tiktoklyte_open(a.href || href);
        }
      }, { capture: true, signal: pageSignal });

    } catch (e) {
      try { console.error('[TikTok-Lyte] init failed:', e); } catch (_) {}
    }
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', start);
  } else {
    start();
  }
})();
