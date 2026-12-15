// Sao chépright (c) 2026 Benedictus Reynaldo Hartanto (@benedictusrey). All rights reserved.
// TikTok-Lyte — High-performance desktop client for TikTok (https://github.com/benedictusrey/TikTok-Lyte)
// Licensed under the MIT License.

(() => {
  function requiredElement<T extends HTMLElement>(id: string): T {
    const element = document.getElementById(id);
    if (!element) throw new Error(`Thiếu thành phần bắt buộc của trình tải xuống: #${id}`);
    return element as T;
  }

  const urlInput = requiredElement<HTMLInputElement>("url-input");
  const clearUrlBtn = requiredElement<HTMLButtonElement>("clear-url-btn");
  const urlHint = requiredElement<HTMLSpanElement>("url-hint");
  const pasteBtn = requiredElement<HTMLButtonElement>("paste-btn");
  const inspectBtn = requiredElement<HTMLButtonElement>("inspect-btn");
  const openFolderBtn = requiredElement<HTMLButtonElement>("open-folder-btn");
  const slideStrip = requiredElement<HTMLDivElement>("slide-strip");
  const slideSelect = requiredElement<HTMLSelectElement>("slide-select");
  const prevSlideBtn = requiredElement<HTMLButtonElement>("prev-slide-btn");
  const nextSlideBtn = requiredElement<HTMLButtonElement>("next-slide-btn");
  const formatSelect = requiredElement<HTMLSelectElement>("format-select");
  const captionInput = requiredElement<HTMLTextAreaElement>("caption-input");
  const captionCount = requiredElement<HTMLSpanElement>("caption-count");
  const copyCaptionBtn = requiredElement<HTMLButtonElement>("copy-caption-btn");
  const saveCaptionBtn = requiredElement<HTMLButtonElement>("save-caption-btn");
  const downloadSelectedBtn = requiredElement<HTMLButtonElement>("download-selected-btn");
  const downloadSelectedLabel = requiredElement<HTMLSpanElement>("download-selected-label");
  const downloadAudioBtn = requiredElement<HTMLButtonElement>("download-audio-btn");
  const downloadAudioLabel = requiredElement<HTMLSpanElement>("download-audio-label");
  const downloadBundleBtn = requiredElement<HTMLButtonElement>("download-bundle-btn");
  const downloadBundleLabel = requiredElement<HTMLSpanElement>("download-bundle-label");
  const actionsGrid = document.querySelector<HTMLElement>(".actions-grid");
  const actionsNote = requiredElement<HTMLElement>("actions-note");
  const postSummary = requiredElement<HTMLDivElement>("post-summary");
  const engineBadge = requiredElement<HTMLSpanElement>("engine-badge");
  const postSection = requiredElement<HTMLElement>("post-section");
  const statusFooter = requiredElement<HTMLElement>("status-footer");
  const statusBox = requiredElement<HTMLDivElement>("status-box");
  const statusOpenBtn = requiredElement<HTMLButtonElement>("status-open-btn");
  const progressTrack = requiredElement<HTMLDivElement>("progress-track");
  const progressFill = requiredElement<HTMLDivElement>("progress-fill");
  const previewBox = requiredElement<HTMLDivElement>("preview-box");
  const previewEmpty = requiredElement<HTMLDivElement>("preview-empty");
  const previewEmptyText = requiredElement<HTMLSpanElement>("preview-empty-text");
  const previewTag = requiredElement<HTMLSpanElement>("preview-tag");
  const previewZoomBar = requiredElement<HTMLDivElement>("preview-zoom-bar");
  const previewZoomSlider = requiredElement<HTMLInputElement>("preview-zoom-slider");
  const previewZoomLabel = requiredElement<HTMLSpanElement>("preview-zoom-label");
  const previewZoomOutBtn = requiredElement<HTMLButtonElement>("preview-zoom-out-btn");
  const previewZoomInBtn = requiredElement<HTMLButtonElement>("preview-zoom-in-btn");
  const previewZoomResetBtn = requiredElement<HTMLButtonElement>("preview-zoom-reset-btn");
  const outputNamePreview = requiredElement<HTMLSpanElement>("output-name-preview");
  const copyStemBtn = requiredElement<HTMLButtonElement>("copy-stem-btn");
  const audioSpecPreview = requiredElement<HTMLSpanElement>("audio-spec-preview");

  const isMac = /mac/i.test(
    navigator.platform || navigator.userAgent || ""
  );
  const linkShortcutLabel = isMac ? "Cmd+L" : "Ctrl+L";
  const pasteShortcutLabel = isMac ? "Cmd+V" : "Ctrl+V";

  let currentPost: TikTokLyteInspectedPost | null = null;
  let busy = false;
  let activeDownloadMode = "";
  let previewThumb: HTMLImageElement | null = null;
  let previewZoom = 1;
  let previewPanX = 0;
  let previewPanY = 0;
  let lastAutoClipboardUrl = "";
  let queuedContext: TikTokLyteDownloaderContext | null = null;

  function getErrorMessage(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  interface TikTokLyteDownloaderProgress {
    phase?: "bytes" | string;
    done?: number;
    speedBps?: number;
    completed?: number;
    total?: number;
  }

  function invoke<T = unknown>(command: string, args: Record<string, unknown> = {}): Promise<T> {
    const fn = window.__TAURI__?.core?.invoke;
    if (typeof fn !== "function") {
      return Promise.reject(new Error("Cầu nối gốc của TikTok-Lyte hiện không khả dụng."));
    }
    return fn<T>(command, args);
  }

  function isTikTokPostLink(text: string) {
    const clean = String(text || "").trim();
    if (/^\d{15,22}$/.test(clean)) return true;
    return /https?:\/\/(?:www\.|m\.|vm\.|vt\.)?tiktok\.com\/(?:@[^/\s]+\/(?:video|photo)\/\d+|t\/[A-Za-z0-9_-]+|[A-Za-z0-9_-]{6,})/i.test(clean);
  }

  const TIKTOK_MEDIA_HOST_SUFFIXES = [
    "tiktokcdn.com",
    "tiktokcdn-us.com",
    "tiktokcdn-eu.com",
    "tiktokcdn-in.com",
    "tiktokv.com",
    "tiktokv.us",
    "tiktokv.eu",
    "muscdn.com",
    "byteoversea.com",
    "ibytedtos.com",
    "ibyteimg.com",
    "byteimg.com",
    "ttwstatic.com",
    "pstatp.com",
    "snssdk.com",
    "amemv.com"
  ];

  function isDirectAudioUrl(raw: string | null | undefined): boolean {
    if (!raw) return false;
    try {
      const url = new URL(raw);
      const trustedHost = TIKTOK_MEDIA_HOST_SUFFIXES.some(
        suffix => url.hostname === suffix || url.hostname.endsWith("." + suffix)
      );
      return url.protocol === "https:"
        && trustedHost
        && /\\.(mp3|m4a)$/i.test(url.pathname);
    } catch {
      return false;
    }
  }

  function formatBytes(n: number) {
    if (!Number.isFinite(n) || n < 0) return "0 B";
    if (n >= 1024 * 1024 * 1024) return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
    if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
    if (n >= 1024) return `${(n / 1024).toFixed(1)} KB`;
    return `${Math.round(n)} B`;
  }

  function setStatus(message: string, tone = "", showOpenFolder = false) {
    statusBox.textContent = String(message || "");
    if (tone) statusBox.setAttribute("data-tone", tone);
    else statusBox.removeAttribute("data-tone");
    if (statusOpenBtn) statusOpenBtn.hidden = !showOpenFolder;
  }

  function setProgress(completed: number, total: number) {
    if (!progressTrack || !progressFill) return;
    if (!Number.isFinite(completed) || !Number.isFinite(total) || total <= 0) {
      progressTrack.hidden = true;
      progressFill.style.width = "0%";
      return;
    }
    const pct = Math.max(0, Math.min(100, Math.round((completed / total) * 100)));
    progressTrack.hidden = false;
    progressFill.style.width = `${pct}%`;
  }

  function setPreviewEmptyMessage(text: string, state = "idle") {
    if (previewBox) previewBox.setAttribute("data-state", state);
    if (previewEmptyText) {
      previewEmptyText.textContent = text;
    } else if (previewEmpty) {
      previewEmpty.textContent = text;
    }
  }

  function updateUrlControls() {
    const val = urlInput.value.trim();
    if (clearUrlBtn) clearUrlBtn.hidden = !val;
    if (urlHint) {
      if (!val) {
        urlHint.textContent = `Tự động phân tích khi mở hoặc dán liên kết (${linkShortcutLabel})`;
      } else if (isTikTokPostLink(val)) {
        urlHint.textContent = "Đã nhận diện liên kết bài đăng TikTok";
      } else {
        urlHint.textContent = "Nhập liên kết tiktok.com/@user/video/... hoặc /photo/...";
      }
    }
  }

  function updateCaptionCounter() {
    if (!captionCount) return;
    const len = captionInput.value.length;
    captionCount.textContent = `${len.toLocaleString()} ký tự`;
  }

  function formatOutputPattern(post: TikTokLyteInspectedPost | null, item: TikTokLyteMediaItem | null, slideIndex: number) {
    if (!post || !item) return "username-YYYYMMDD-videoId.mp4";
    const user = String(post.username || "tiktok")
      .trim()
      .replace(/[^A-Za-z0-9._]+/g, "_")
      .replace(/^[._]+|[._]+$/g, "")
      .slice(0, 36) || "tiktok";
    const isoDigits = String(post.createdAt || "").slice(0, 10).replace(/\D+/g, "");
    const datePart = isoDigits.length === 8
      ? isoDigits
      : new Date().toISOString().slice(0, 10).replace(/\D+/g, "");
    const idPart = post.videoId || "post";
    const fmt = selectedFormatForItem(item);
    const ext = fmt?.ext || (item.kind === "image" ? "jpg" : item.kind === "gif" ? "gif" : "mp4");
    const total = post.items?.length || 0;
    const slideNum = total >= 10 ? String(slideIndex + 1).padStart(2, "0") : String(slideIndex + 1);
    const suffix = total > 1 ? `-slide-${slideNum}` : "";
    return `${user}-${datePart}-${idPart}${suffix}.${ext}`;
  }

  function currentSlideIndex() {
    return Math.max(0, Number(slideSelect.value) || 0);
  }

  function currentSlideItem() {
    const idx = currentSlideIndex();
    return currentPost?.items?.[idx] || currentPost?.items?.[0] || null;
  }

  function selectedFormatForItem(item: TikTokLyteMediaItem | null): TikTokLyteMediaFormat | null {
    if (!item || !Array.isArray(item.formats) || !item.formats.length) return null;
    return item.formats.find(f => f.id === formatSelect.value) || item.formats[0] || null;
  }

  // Badge text over the preview: "GIF" / "MP4" / image ext, prefixed with the
  // slide position ("2 / 5 JPG") for multi-item posts.
  function previewTagText(item: TikTokLyteMediaItem, slideIndex: number): string {
    const fmt = selectedFormatForItem(item);
    const kindTag = fmt?.ext === "gif" || item.kind === "gif"
      ? "GIF"
      : item.kind === "video"
        ? "MP4"
        : (fmt?.ext || "JPG").toUpperCase();
    const postItemCount = currentPost?.items.length ?? 0;
    return postItemCount > 1 ? `${slideIndex + 1} / ${postItemCount} ${kindTag}` : kindTag;
  }

  function updateAudioAndFormatSpec(item: TikTokLyteMediaItem | null) {
    if (!audioSpecPreview || !item) return;
    const fmt = selectedFormatForItem(item);
    const dims = fmt?.width && fmt?.height ? `${fmt.width}\u00d7${fmt.height}` : "";
    if (fmt?.ext === "gif" || item.kind === "gif") {
      const desc = fmt?.ext === "gif" ? "GIF động (FFmpeg)" : "Video MP4 lặp";
      audioSpecPreview.textContent = dims ? `${dims} (${desc})` : desc;
    } else if (item.kind === "video") {
      const codec = fmt?.codecs ? fmt.codecs.toUpperCase() : "";
      const bitrate = fmt && fmt.bandwidth >= 1000 ? `${Math.round(fmt.bandwidth / 1000)} kbps` : "";
      const meta = [codec, bitrate].filter(Boolean).join(" \u00b7 ")
        || (currentPost?.ffmpegAvailable ? "AAC 192 kbps \u00b7 MP4 / M4A" : "Luồng MP4");
      audioSpecPreview.textContent = dims ? `${dims} (${meta})` : meta;
    } else {
      audioSpecPreview.textContent = dims ? `${dims} Ảnh tĩnh` : "Ảnh ở độ phân giải gốc";
    }
    if (outputNamePreview) {
      outputNamePreview.textContent = formatOutputPattern(currentPost, item, currentSlideIndex());
    }
  }

  function setBusy(nextBusy: boolean, labelMode = "") {
    busy = nextBusy;
    if (statusFooter) statusFooter.setAttribute("data-busy", nextBusy ? "1" : "0");
    if (postSection) postSection.setAttribute("aria-busy", nextBusy ? "true" : "false");
    if (!nextBusy) setProgress(0, 0);
    inspectBtn.disabled = nextBusy;
    inspectBtn.textContent = nextBusy && labelMode === "inspect" ? "Đang phân tích..." : "Phân tích liên kết";
    updateActionButtons();
  }

  async function drainQueuedContext() {
    if (!queuedContext || busy) return;
    const next = queuedContext;
    queuedContext = null;
    urlInput.value = next.url || "";
    updateUrlControls();
    await inspectUrl(next.url || "", next.payloadJson || null, next);
  }

  function setBundleButtonLabel(text: string) {
    if (downloadBundleLabel) {
      downloadBundleLabel.textContent = text;
    } else if (downloadBundleBtn) {
      downloadBundleBtn.textContent = text;
    }
  }

  function updateActionButtons() {
    const items = currentPost?.items || [];
    const hasPost = Boolean(currentPost && Array.isArray(items) && items.length);
    const slideIdx = currentSlideIndex();
    const hasAnyVideo = hasPost && items.some(item => item.kind === "video");
    const isImageOnlyPost = Boolean(hasPost && !items.some(item => item.kind === "video" || item.kind === "gif"));

    slideSelect.disabled = busy || !hasPost;
    formatSelect.disabled = busy || !hasPost;
    if (prevSlideBtn) prevSlideBtn.disabled = busy || !hasPost || items.length <= 1 || slideIdx <= 0;
    if (nextSlideBtn) nextSlideBtn.disabled = busy || !hasPost || items.length <= 1 || slideIdx >= items.length - 1;
    downloadSelectedBtn.disabled = busy || !hasPost;
    downloadBundleBtn.disabled = busy || !hasPost;
    if (actionsGrid) {
      if (!hasAnyVideo) actionsGrid.setAttribute("data-image-only", "1");
      else actionsGrid.removeAttribute("data-image-only");
    }
    if (downloadAudioBtn) {
      const hasAudioSource = hasAnyVideo
        || Boolean(currentPost?.musicUrl)
        || items.some(item => item.formats.some(format => Boolean(format.audioUrl)));
      const directAudio = isDirectAudioUrl(currentPost?.musicUrl)
        || items.some(item => item.formats.some(format => isDirectMp3MusicUrl(format.audioUrl)));
      const canDownloadAudio = Boolean(currentPost?.ffmpegAvailable || directAudio);
      // Keep the action visible for every inspected post so users can see
      // why audio export is unavailable instead of silently losing the button.
      downloadAudioBtn.hidden = !currentPost;
      downloadAudioBtn.disabled = busy || !hasAudioSource || !canDownloadAudio;
      downloadAudioLabel.textContent = "Tải nhạc (.mp3)";
      downloadAudioBtn.title = !hasAudioSource
        ? "Không tìm thấy nguồn âm thanh trong bài đăng TikTok này"
        : !canDownloadAudio
          ? "Cần FFmpeg để trích xuất từ video; luồng MP3/M4A trực tiếp không cần FFmpeg"
          : directAudio && !currentPost?.ffmpegAvailable
            ? "Lưu luồng âm thanh MP3/M4A gốc từ TikTok mà không cần FFmpeg"
            : "Chuyển đổi và lưu âm thanh thành MP3 (192 kbps) bằng FFmpeg";
    }
    if (isImageOnlyPost) {
      if (items.length > 1) {
        setBundleButtonLabel(`Lưu tất cả ${items.length} ảnh và chú thích`);
        if (actionsNote) {
          actionsNote.textContent = `Lưu toàn bộ ${items.length} ảnh theo thứ tự cùng caption.txt và metadata.json vào một thư mục.`;
        }
      } else {
        setBundleButtonLabel("Lưu ảnh và chú thích");
        if (actionsNote) {
          actionsNote.textContent = "Lưu ảnh ở độ phân giải gốc cùng caption.txt và metadata.json.";
        }
      }
    } else if (items.length > 1) {
      setBundleButtonLabel(`Lưu toàn bộ bài đăng (${items.length} mục)`);
      if (actionsNote) {
        actionsNote.textContent = `Lưu toàn bộ ${items.length} mục nội dung cùng caption.txt và metadata.json vào một thư mục.`;
      }
    } else {
      setBundleButtonLabel("Lưu toàn bộ bài đăng");
      if (actionsNote) {
        actionsNote.textContent = "Lưu toàn bộ nội dung cùng caption.txt và metadata.json vào một thư mục.";
      }
    }
    if (slideStrip) {
      slideStrip.querySelectorAll<HTMLButtonElement>("button[data-slide-idx]").forEach(btn => {
        btn.disabled = busy;
      });
    }
    if (copyStemBtn) copyStemBtn.disabled = busy || !hasPost;
    const hasCaptionOrPost = Boolean(currentPost || captionInput.value.trim());
    copyCaptionBtn.disabled = busy || !captionInput.value.trim();
    saveCaptionBtn.disabled = busy || !hasCaptionOrPost;
    updateCaptionCounter();
  }

  function applyPreviewZoomTransform() {
    if (previewThumb) {
      previewThumb.style.transform = previewZoom > 1.001
        ? `translate(${previewPanX}px, ${previewPanY}px) scale(${previewZoom})`
        : "";
    }
    const pct = Math.round(previewZoom * 100);
    if (previewZoomSlider) previewZoomSlider.value = String(pct);
    if (previewZoomLabel) previewZoomLabel.textContent = `${pct}%`;
    if (previewZoomResetBtn) previewZoomResetBtn.disabled = pct <= 100;
    if (previewBox) {
      previewBox.classList.toggle("is-zoomable", Boolean(previewThumb) && pct > 100);
    }
  }

  function resetPreviewZoom() {
    previewZoom = 1;
    previewPanX = 0;
    previewPanY = 0;
    applyPreviewZoomTransform();
  }

  function clampPreviewPan() {
    if (!previewBox || previewZoom <= 1.001) {
      previewPanX = 0;
      previewPanY = 0;
      return;
    }
    const rect = previewBox.getBoundingClientRect();
    const maxX = Math.max(0, ((previewZoom - 1) * rect.width) / 2);
    const maxY = Math.max(0, ((previewZoom - 1) * rect.height) / 2);
    previewPanX = Math.max(-maxX, Math.min(maxX, previewPanX));
    previewPanY = Math.max(-maxY, Math.min(maxY, previewPanY));
  }

  function setPreviewZoom(nextZoom: number) {
    if (!previewThumb || currentSlideItem()?.kind !== "image") return;
    const clamped = Math.max(1, Math.min(4, Math.round(nextZoom * 100) / 100));
    previewZoom = clamped;
    if (clamped <= 1.001) {
      previewPanX = 0;
      previewPanY = 0;
    } else {
      clampPreviewPan();
    }
    applyPreviewZoomTransform();
  }

  function syncPreviewZoomBar(showZoom: boolean) {
    if (!previewZoomBar) return;
    previewZoomBar.hidden = !showZoom;
    if (!showZoom) {
      previewBox?.classList.remove("is-panning", "is-zoomable");
      resetPreviewZoom();
    }
  }

  function removePreviewThumb() {
    if (previewThumb) {
      previewThumb.remove();
      previewThumb = null;
    }
    syncPreviewZoomBar(false);
  }

  function updatePreview(item: TikTokLyteMediaItem | null, slideIndex: number) {
    if (!previewBox || !previewEmpty || !previewTag) return;
    resetPreviewZoom();
    if (!item) {
      removePreviewThumb();
      previewEmpty.hidden = false;
      previewTag.hidden = true;
      setPreviewEmptyMessage("Bản xem trước sẽ tự động tải khi phân tích", "idle");
      if (outputNamePreview) outputNamePreview.textContent = "username-YYYYMMDD-videoId.mp4";
      if (audioSpecPreview) audioSpecPreview.textContent = "Độ phân giải gốc";
      return;
    }

    previewTag.textContent = previewTagText(item, slideIndex);
    previewTag.hidden = false;
    const isImageItem = item.kind === "image";

    const thumbCandidates = [
      item.thumbnailUrl,
      ...(item.kind === "image" ? item.formats.map(f => f.videoUrl) : [])
    ].filter((url): url is string => typeof url === "string" && /^https?:\/\//i.test(url))
      .filter((url, index, all) => all.indexOf(url) === index);
    let thumbIdx = 0;

    if (thumbCandidates.length) {
      if (!previewThumb) {
        previewThumb = document.createElement("img");
        previewThumb.id = "preview-thumb";
        previewThumb.alt = "Bản xem trước nội dung TikTok đã chọn";
        previewBox.prepend(previewThumb);
      }
      previewThumb.onload = () => {
        if (previewThumb) previewThumb.hidden = false;
        previewEmpty.hidden = true;
        previewBox.setAttribute("data-state", "ready");
        syncPreviewZoomBar(isImageItem);
      };
      previewThumb.onerror = () => {
        thumbIdx += 1;
        if (thumbIdx < thumbCandidates.length && previewThumb) {
          previewThumb.src = thumbCandidates[thumbIdx];
          return;
        }
        removePreviewThumb();
        previewEmpty.hidden = false;
        setPreviewEmptyMessage("Không có bản xem trước. Các định dạng đã sẵn sàng để lưu.", "unavailable");
      };
      previewThumb.src = thumbCandidates[0];
      previewThumb.hidden = false;
      previewEmpty.hidden = true;
      previewBox.setAttribute("data-state", "ready");
      syncPreviewZoomBar(isImageItem);
    } else {
      removePreviewThumb();
      previewEmpty.hidden = false;
      setPreviewEmptyMessage("Không có bản xem trước. Các định dạng đã sẵn sàng để lưu.", "unavailable");
    }

    updateAudioAndFormatSpec(item);
  }

  function setPrimaryDownloadLabel(text: string) {
    if (downloadSelectedLabel) {
      downloadSelectedLabel.textContent = text;
    } else {
      downloadSelectedBtn.textContent = text;
    }
  }

  function syncSlideStrip(slideIndex: number) {
    if (!slideStrip) return;
    slideStrip.querySelectorAll("button[data-slide-idx]").forEach(btn => {
      const isSelected = Number(btn.getAttribute("data-slide-idx")) === slideIndex;
      btn.setAttribute("aria-pressed", isSelected ? "true" : "false");
      if (isSelected) btn.scrollIntoView?.({ block: "nearest", inline: "center" });
    });
  }

  function renderSlideStrip(items: TikTokLyteMediaItem[]) {
    if (!slideStrip) return;
    slideStrip.replaceChildren();
    if (!Array.isArray(items) || items.length <= 1) {
      slideStrip.hidden = true;
      return;
    }
    slideStrip.hidden = false;
    items.forEach((item, idx) => {
      const btn = document.createElement("button");
      btn.type = "button";
      btn.className = "slide-strip__btn";
      btn.setAttribute("data-slide-idx", String(idx));
      btn.setAttribute("aria-pressed", "false");
      btn.setAttribute("aria-label", `Select slide ${idx + 1}`);
      btn.title = `Trang ${idx + 1} (${item.kind})`;
      const thumbSrc = item.thumbnailUrl || (item.kind === "image" ? item.formats?.[0]?.videoUrl : "") || "";
      if (/^https?:\/\//i.test(thumbSrc)) {
        const img = document.createElement("img");
        img.className = "slide-strip__thumb";
        img.alt = "";
        img.loading = "lazy";
        img.src = thumbSrc;
        btn.appendChild(img);
      }
      const num = document.createElement("span");
      num.className = "slide-strip__num";
      num.textContent = String(idx + 1);
      btn.appendChild(num);
      if (item.kind === "video" || item.kind === "gif") {
        const badge = document.createElement("span");
        badge.className = "slide-strip__video";
        const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
        svg.setAttribute("viewBox", "0 0 24 24");
        svg.setAttribute("width", "9");
        svg.setAttribute("height", "9");
        svg.setAttribute("fill", "currentColor");
        svg.setAttribute("aria-hidden", "true");
        const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
        path.setAttribute("d", "m8 5 11 7-11 7z");
        svg.appendChild(path);
        badge.appendChild(svg);
        btn.appendChild(badge);
      }
      btn.addEventListener("click", () => {
        if (busy) return;
        slideSelect.value = String(idx);
        renderFormatsForSlide(idx);
      });
      slideStrip.appendChild(btn);
    });
  }

  function resolveInitialItemIndex(post: TikTokLyteInspectedPost, rawUrl: string, ctx: TikTokLyteDownloaderContext | null = null) {
    const items = post?.items || [];
    if (items.length <= 1) return 0;
    const hint = String(ctx?.itemHint || "").trim();
    if (hint) {
      const exactIdx = items.findIndex(item =>
        item.thumbnailUrl === hint || (item.formats || []).some(f => f.videoUrl === hint)
      );
      if (exactIdx >= 0) return exactIdx;
    }
    const requestedItemIndex = ctx?.itemIndex;
    if (typeof requestedItemIndex === "number"
      && Number.isInteger(requestedItemIndex)
      && requestedItemIndex >= 0
      && requestedItemIndex < items.length) {
      return requestedItemIndex;
    }
    const idxMatch = String(rawUrl || "").match(/[?&]img_index=(\d+)/i);
    if (idxMatch) {
      const parsed = Number(idxMatch[1]) - 1;
      if (parsed >= 0 && parsed < items.length) return parsed;
    }
    return 0;
  }

  function formatReadyStatus(post: TikTokLyteInspectedPost, slideIndex: number) {
    const items = post?.items || [];
    const total = items.length;
    const videoCount = items.filter(i => i.kind === "video" || i.kind === "gif").length;
    const itemNum = slideIndex + 1;
    if (videoCount === 0 && total > 1) {
      return `Đã sẵn sàng: tìm thấy ${total} ảnh trong bộ ảnh. Đang xem ảnh ${itemNum}.`;
    }
    if (videoCount === 0) {
      return "Đã sẵn sàng: phát hiện ảnh ở độ phân giải gốc.";
    }
    if (total > 1) {
      return `Đã sẵn sàng: phát hiện ${total} mục nội dung. Đang xem mục ${itemNum}.`;
    }
    return items[0].kind === "gif"
      ? "Đã sẵn sàng: phát hiện GIF động."
      : "Đã sẵn sàng: phát hiện luồng video.";
  }

  function updatePrimaryButtonForSelection(item: TikTokLyteMediaItem, slideIndex: number) {
    const totalSlides = currentPost?.items?.length || 0;
    const fmt = selectedFormatForItem(item);
    const ext = fmt?.ext || (item.kind === "image" ? "jpg" : item.kind === "gif" ? "gif" : "mp4");
    if (totalSlides > 1) {
      setPrimaryDownloadLabel(`Tải mục ${slideIndex + 1} (.${ext})`);
    } else if (ext === "gif" || item.kind === "gif") {
      setPrimaryDownloadLabel(`Tải GIF (.${ext})`);
    } else if (item.kind === "video") {
      setPrimaryDownloadLabel(`Tải video (.${ext})`);
    } else {
      setPrimaryDownloadLabel(`Tải ảnh (.${ext})`);
    }
  }

  function renderFormatsForSlide(slideIndex: number) {
    formatSelect.replaceChildren();
    const item = currentPost?.items?.[slideIndex] || currentPost?.items?.[0];
    if (!item || !Array.isArray(item.formats) || !item.formats.length) {
      const opt = document.createElement("option");
      opt.value = "";
      opt.textContent = "Không tìm thấy định dạng phù hợp";
      formatSelect.appendChild(opt);
      setPrimaryDownloadLabel("Tải mục đã chọn");
      syncSlideStrip(slideIndex);
      updatePreview(item || null, slideIndex);
      updateActionButtons();
      return;
    }
    item.formats.forEach((fmt, idx) => {
      const opt = document.createElement("option");
      opt.value = fmt.id;
      opt.textContent = fmt.label || `${fmt.ext?.toUpperCase() || "MP4"} #${idx + 1}`;
      formatSelect.appendChild(opt);
    });
    updatePrimaryButtonForSelection(item, slideIndex);
    syncSlideStrip(slideIndex);
    updatePreview(item, slideIndex);
    updateActionButtons();
    if (!busy && currentPost && /^Đã sẵn sàng:/i.test(statusBox.textContent || "")) {
      setStatus(formatReadyStatus(currentPost, slideIndex), "ok");
    }
  }

  function renderMetaChips(post: TikTokLyteInspectedPost) {
    postSummary.replaceChildren();
    const total = post.items.length;
    const chips = [
      post.username ? `@${post.username}` : "@tiktok",
      post.videoId ? `Bài đăng ${post.videoId}` : "Bài đăng TikTok",
      `${total} mục`
    ];
    chips.forEach(text => {
      const chip = document.createElement("span");
      chip.className = "meta-chip";
      chip.textContent = text;
      postSummary.appendChild(chip);
    });
  }

  function renderPost(post: TikTokLyteInspectedPost, rawUrl = "", ctx: TikTokLyteDownloaderContext | null = null) {
    currentPost = post;
    const currentInput = urlInput.value.trim();
    if (
      post.postUrl &&
      (!currentInput || !isTikTokPostLink(currentInput) || /\/@i\/(?:video|photo)\//i.test(currentInput))
    ) {
      urlInput.value = post.postUrl;
      updateUrlControls();
    }
    renderMetaChips(post);
    engineBadge.textContent = post.ffmpegAvailable
      ? "FFmpeg đã sẵn sàng xử lý âm thanh và GIF"
      : "MP4 trực tiếp";
    engineBadge.setAttribute("data-ready", post.ffmpegAvailable ? "ffmpeg" : "progressive");
    captionInput.value = post.caption || "";

    slideSelect.replaceChildren();
    const total = post.items.length;
    post.items.forEach((item, idx) => {
      const opt = document.createElement("option");
      opt.value = String(idx);
      const kindLabel = item.kind === "gif" ? "GIF" : item.kind === "video" ? "Video" : "Ảnh";
      opt.textContent = total > 1
        ? `Mục ${idx + 1} / ${total} (${kindLabel})`
        : `Mục 1 (${kindLabel})`;
      slideSelect.appendChild(opt);
    });
    renderSlideStrip(post.items);
    const startIdx = resolveInitialItemIndex(post, rawUrl, ctx);
    slideSelect.value = String(startIdx);
    renderFormatsForSlide(startIdx);
    updateActionButtons();
  }

  async function inspectUrl(rawUrl = urlInput.value, seedPayloadJson: string | null = null, ctx: TikTokLyteDownloaderContext | null = null) {
    if (busy) return;
    const targetUrl = String(rawUrl ?? urlInput.value ?? "").trim();
    if (!targetUrl && !seedPayloadJson) {
      setStatus("Vui lòng dán liên kết bài đăng TikTok trước.", "warn");
      return;
    }
    if (currentPost && targetUrl !== currentPost.postUrl) {
      currentPost = null;
      slideSelect.replaceChildren();
      formatSelect.replaceChildren();
      updateActionButtons();
    }
    setBusy(true, "inspect");
    if (previewBox && !previewThumb && previewBox.getAttribute("data-state") !== "ready") {
      previewEmpty.hidden = false;
      setPreviewEmptyMessage("Đang phân tích nội dung và chú thích bài đăng...", "loading");
    }
    setStatus("Đang phân tích định dạng, các mức độ phân giải và chú thích của bài đăng TikTok...");
    try {
      const post = await invoke<TikTokLyteInspectedPost>("inspect_tiktok_post", {
        url: targetUrl,
        seedPayloadJson: seedPayloadJson || null
      });
      renderPost(post, targetUrl, ctx);
      setStatus(formatReadyStatus(post, currentSlideIndex()), "ok");
    } catch (error: unknown) {
      if (previewBox && previewBox.getAttribute("data-state") === "loading") {
        setPreviewEmptyMessage("Bản xem trước sẽ tự động tải khi phân tích", "idle");
      }
      setStatus(getErrorMessage(error), "err");
    } finally {
      setBusy(false);
      await drainQueuedContext();
    }
  }

  async function tryAutoInspectClipboard() {
    if (busy || urlInput.value.trim()) return false;
    try {
      const clip = await navigator.clipboard?.readText?.();
      const clean = String(clip || "").trim();
      if (clean && clean !== lastAutoClipboardUrl && isTikTokPostLink(clean)) {
        lastAutoClipboardUrl = clean;
        urlInput.value = clean;
        updateUrlControls();
        await inspectUrl(clean);
        return true;
      }
    } catch {
      // Clipboard read can require active focus on some platforms.
    }
    return false;
  }

  async function loadPendingContext() {
    try {
      const ctx = await invoke<TikTokLyteDownloaderContext | null>("take_pending_downloader_context");
      if (ctx && (ctx.url || ctx.payloadJson)) {
        if (busy) {
          queuedContext = {
            url: ctx.url || "",
            payloadJson: ctx.payloadJson || null,
            itemIndex: ctx.itemIndex ?? null,
            itemHint: ctx.itemHint || null,
            theme: ctx.theme || null
          };
          return;
        }
        urlInput.value = ctx.url || "";
        updateUrlControls();
        await inspectUrl(ctx.url || "", ctx.payloadJson || null, ctx);
        return;
      }
    } catch {
      // Standalone open without pending context.
    }
    await tryAutoInspectClipboard();
  }

  pasteBtn.addEventListener("click", async () => {
    if (busy) return;
    try {
      const clip = await navigator.clipboard?.readText?.();
      if (clip && clip.trim()) {
        urlInput.value = clip.trim();
        updateUrlControls();
        await inspectUrl(clip.trim());
        return;
      }
    } catch {}
    urlInput.focus();
    setStatus(`Nhấn ${pasteShortcutLabel} để dán liên kết; quá trình phân tích sẽ tự động bắt đầu.`);
  });

  if (clearUrlBtn) {
    clearUrlBtn.addEventListener("click", () => {
      if (busy) return;
      urlInput.value = "";
      updateUrlControls();
      urlInput.focus();
    });
  }

  urlInput.addEventListener("input", updateUrlControls);

  urlInput.addEventListener("paste", () => {
    window.setTimeout(() => {
      updateUrlControls();
      const pasted = urlInput.value.trim();
      if (pasted && !busy && isTikTokPostLink(pasted)) {
        inspectUrl(pasted);
      }
    }, 25);
  });

  inspectBtn.addEventListener("click", () => inspectUrl());
  urlInput.addEventListener("keydown", event => {
    if (event.key === "Enter") {
      event.preventDefault();
      inspectUrl();
    }
  });

  if (previewZoomSlider) {
    previewZoomSlider.addEventListener("input", () => setPreviewZoom(Number(previewZoomSlider.value) / 100));
  }
  if (previewZoomOutBtn) {
    previewZoomOutBtn.addEventListener("click", () => setPreviewZoom(previewZoom - 0.15));
  }
  if (previewZoomInBtn) {
    previewZoomInBtn.addEventListener("click", () => setPreviewZoom(previewZoom + 0.15));
  }
  if (previewZoomResetBtn) {
    previewZoomResetBtn.addEventListener("click", resetPreviewZoom);
  }
  if (previewBox) {
    previewBox.addEventListener("wheel", event => {
      if (!previewThumb || currentSlideItem()?.kind !== "image") return;
      if (previewZoom <= 1 && event.deltaY > 0) return;
      event.preventDefault();
      setPreviewZoom(previewZoom + (event.deltaY < 0 ? 0.15 : -0.15));
    }, { passive: false });
    previewBox.addEventListener("dblclick", event => {
      if (event.target instanceof Element && event.target.closest(".preview-zoom-bar")) return;
      if (!previewThumb || currentSlideItem()?.kind !== "image") return;
      if (previewZoom > 1.05) resetPreviewZoom();
      else setPreviewZoom(2);
    });
    let panning = false;
    let panStartX = 0;
    let panStartY = 0;
    const endPan = (pointerId?: number) => {
      if (!panning) return;
      panning = false;
      previewBox.classList.remove("is-panning");
      if (pointerId !== undefined) previewBox.releasePointerCapture?.(pointerId);
    };
    previewBox.addEventListener("pointerdown", event => {
      if (event.button !== 0 || previewZoom <= 1.001 || (event.target instanceof Element && event.target.closest(".preview-zoom-bar"))) return;
      panning = true;
      panStartX = event.clientX - previewPanX;
      panStartY = event.clientY - previewPanY;
      previewBox.classList.add("is-panning");
      previewBox.setPointerCapture?.(event.pointerId);
    });
    previewBox.addEventListener("pointermove", event => {
      if (!panning) return;
      previewPanX = event.clientX - panStartX;
      previewPanY = event.clientY - panStartY;
      clampPreviewPan();
      applyPreviewZoomTransform();
    });
    previewBox.addEventListener("pointerup", event => endPan(event.pointerId));
    previewBox.addEventListener("pointercancel", event => endPan(event.pointerId));
    previewBox.addEventListener("lostpointercapture", () => endPan());
    window.addEventListener("blur", () => endPan());
  }

  window.addEventListener("keydown", event => {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "l") {
      event.preventDefault();
      urlInput.focus();
      urlInput.select();
      return;
    }
    const activeEl = document.activeElement;
    const activeTag = activeEl?.tagName;
    const inRange = activeEl instanceof HTMLInputElement && activeEl.type === "range";
    if (!event.altKey && !event.ctrlKey && !event.metaKey
      && activeTag !== "TEXTAREA" && activeTag !== "SELECT" && (activeTag !== "INPUT" || inRange)) {
      const canZoom = Boolean(previewThumb && currentSlideItem()?.kind === "image");
      if (canZoom && (event.key === "+" || event.key === "=" || event.code === "NumpadAdd")) {
        event.preventDefault();
        setPreviewZoom(previewZoom + 0.15);
        return;
      }
      if (canZoom && (event.key === "-" || event.key === "_" || event.code === "NumpadSubtract")) {
        event.preventDefault();
        setPreviewZoom(previewZoom - 0.15);
        return;
      }
      if (canZoom && (event.key === "0" || event.key === "f" || event.key === "F")) {
        event.preventDefault();
        resetPreviewZoom();
        return;
      }
      if (canZoom && previewZoom > 1.001 && !inRange
        && ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(event.key)) {
        event.preventDefault();
        if (event.key === "ArrowUp") previewPanY += 32;
        else if (event.key === "ArrowDown") previewPanY -= 32;
        else if (event.key === "ArrowLeft") previewPanX += 32;
        else previewPanX -= 32;
        clampPreviewPan();
        applyPreviewZoomTransform();
        return;
      }
      if (!inRange && event.key === "ArrowLeft") {
        event.preventDefault();
        stepSlide(-1);
      } else if (!inRange && event.key === "ArrowRight") {
        event.preventDefault();
        stepSlide(1);
      }
    }
  });

  function stepSlide(delta: number) {
    const items = currentPost?.items || [];
    if (busy || items.length <= 1) return;
    const nextIdx = Math.max(0, Math.min(items.length - 1, currentSlideIndex() + delta));
    if (nextIdx !== currentSlideIndex()) {
      slideSelect.value = String(nextIdx);
      renderFormatsForSlide(nextIdx);
    }
  }

  slideSelect.addEventListener("change", () => renderFormatsForSlide(currentSlideIndex()));
  if (prevSlideBtn) prevSlideBtn.addEventListener("click", () => stepSlide(-1));
  if (nextSlideBtn) nextSlideBtn.addEventListener("click", () => stepSlide(1));

  formatSelect.addEventListener("change", () => {
    const item = currentSlideItem();
    if (item) {
      const idx = currentSlideIndex();
      if (previewTag) previewTag.textContent = previewTagText(item, idx);
      updatePrimaryButtonForSelection(item, idx);
      updateAudioAndFormatSpec(item);
    }
  });

  captionInput.addEventListener("input", updateActionButtons);

  if (copyStemBtn) {
    copyStemBtn.addEventListener("click", async () => {
      const stem = outputNamePreview?.textContent?.trim();
      if (!stem) return;
      try {
        await navigator.clipboard?.writeText?.(stem);
        copyStemBtn.textContent = "Đã sao chép";
        window.setTimeout(() => { copyStemBtn.textContent = "Sao chép"; }, 1200);
      } catch {
        setStatus("Không thể ghi vào bộ nhớ tạm.", "warn");
      }
    });
  }

  copyCaptionBtn.addEventListener("click", async () => {
    const text = captionInput.value;
    if (!text.trim()) return;
    try {
      await navigator.clipboard?.writeText?.(text);
      setStatus("Đã sao chép chú thích bài đăng vào bộ nhớ tạm.", "ok");
    } catch {
      setStatus("Không thể ghi vào bộ nhớ tạm.", "warn");
    }
  });

  saveCaptionBtn.addEventListener("click", async () => {
    if (busy) return;
    const postPayload = currentPost || {
      videoId: "",
      username: "",
      displayName: "",
      postUrl: urlInput.value.trim(),
      createdAt: "",
      caption: captionInput.value,
      ffmpegAvailable: false,
      items: []
    };
    setBusy(true, "save");
    setStatus("Đang lưu chú thích (.txt) vào Tải xuống/TikTok-Lyte...");
    try {
      const savedPath = await invoke("save_caption_file", {
        post: postPayload,
        customCaption: captionInput.value,
        subfolder: null,
        fileStem: null
      });
      setStatus(`Đã lưu chú thích tại ${savedPath}`, "ok", true);
    } catch (error: unknown) {
      setStatus(getErrorMessage(error), "err");
    } finally {
      setBusy(false);
      await drainQueuedContext();
    }
  });

  async function runDownload(mode: "single" | "audio" | "bundle") {
    if (busy || !currentPost) return;
    const itemIndex = currentSlideIndex();
    const formatId = formatSelect.value || null;
    activeDownloadMode = mode;
    setBusy(true, "download");
    if (mode === "audio") {
      const directAudio = !currentPost.ffmpegAvailable && (
        isDirectMp3MusicUrl(currentPost.musicUrl)
        || currentPost.items.some(item => item.formats.some(format => isDirectMp3MusicUrl(format.audioUrl)))
      );
      setStatus(directAudio
        ? "Đang tải luồng âm thanh gốc (MP3/M4A) vào Tải xuống/TikTok-Lyte..."
        : "Đang trích xuất âm thanh và lưu MP3 (192 kbps) vào Tải xuống/TikTok-Lyte...");
    } else if (mode === "bundle") {
      setProgress(0, currentPost.items.length);
      setStatus(`Đang lưu toàn bộ bài đăng (0/${currentPost.items.length} mục)...`);
    } else {
      const item = currentSlideItem();
      const fmt = selectedFormatForItem(item);
      if (fmt?.ext === "gif") {
        setStatus("Đang chuyển video thành GIF động bằng FFmpeg...");
      } else {
        setStatus("Đang tải nội dung đã chọn vào Tải xuống/TikTok-Lyte...");
      }
    }
    try {
      const initialPost = currentPost;
      let downloadPost = initialPost;
      let downloadItemIndex = itemIndex;
      let downloadFormatId = formatId;
      let result: TikTokLyteDownloadOutcome;
      try {
        result = await invoke<TikTokLyteDownloadOutcome>("download_post_selection", {
          post: downloadPost,
          itemIndex: downloadItemIndex,
          formatId: downloadFormatId,
          mode,
          customCaption: captionInput.value
        });
      } catch (firstError) {
        // CDN signatures can expire between inspection and download. Refresh
        // the post once (without the cached WebView seed) and retry a single
        // file action using the newly resolved media URLs.
        if (mode === "bundle" || !/\\b403\\b/.test(getErrorMessage(firstError))) {
          throw firstError;
        }
        setStatus("Liên kết media đã hết hạn hoặc bị CDN từ chối. Đang phân tích lại bài đăng và thử tải lại...", "warn");
        const freshUrl = urlInput.value.trim() || initialPost.postUrl;
        const freshPost = await invoke<TikTokLyteInspectedPost>("inspect_tiktok_post", {
          url: freshUrl,
          seedPayloadJson: null
        });
        renderPost(freshPost, freshUrl);
        downloadPost = freshPost;
        downloadItemIndex = Math.min(itemIndex, Math.max(0, freshPost.items.length - 1));
        downloadFormatId = formatSelect.value || null;
        result = await invoke<TikTokLyteDownloadOutcome>("download_post_selection", {
          post: downloadPost,
          itemIndex: downloadItemIndex,
          formatId: downloadFormatId,
          mode,
          customCaption: captionInput.value
        });
      }
      if (mode === "bundle") {
        setProgress(downloadPost.items.length, downloadPost.items.length);
        const dest = result.subfolder ? `Downloads/TikTok-Lyte/${result.subfolder}` : "Downloads/TikTok-Lyte";
        const msg = `Đã lưu ${result.savedPaths.length} tệp${result.captionPath ? " + caption.txt" : ""} tại ${dest}`;
        setStatus(result.warning ? `${msg}\nLưu ý: ${result.warning}` : msg, result.warning ? "warn" : "ok", true);
      } else {
        const msg = `Đã lưu ${result.savedPaths[0] || "tệp"}`;
        setStatus(result.warning ? `${msg}\nLưu ý: ${result.warning}` : msg, result.warning ? "warn" : "ok", true);
      }
    } catch (error) {
      setStatus(getErrorMessage(error), "err");
    } finally {
      activeDownloadMode = "";
      setBusy(false);
      await drainQueuedContext();
    }
  }

  downloadSelectedBtn.addEventListener("click", () => runDownload("single"));
  if (downloadAudioBtn) {
    downloadAudioBtn.addEventListener("click", () => runDownload("audio"));
  }
  downloadBundleBtn.addEventListener("click", () => runDownload("bundle"));

  const tauriEvent = window.__TAURI__?.event;
  if (typeof tauriEvent?.listen === "function") {
    // Tauri listeners are native registrations: release them when this WebView
    // navigates or reloads, including while the async registration is pending.
    let progressPageUnloading = false;
    let unlistenProgress: TikTokLyteUnlisten | null = null;
    window.addEventListener("beforeunload", () => {
      progressPageUnloading = true;
      unlistenProgress?.();
      unlistenProgress = null;
    }, { once: true });

    void tauriEvent.listen<TikTokLyteDownloaderProgress>("downloader-progress", event => {
      const payload = event?.payload || {};

      // Single-file byte progress: "12.4 MB \u2014 3.8 MB/s" (total unknown, bar hidden).
      if (payload.phase === "bytes") {
        if (!busy || activeDownloadMode === "bundle") return;
        const done = Number(payload.done);
        const speed = Number(payload.speedBps);
        if (Number.isFinite(done) && done > 0) {
          setProgress(0, 0);
          const speedTxt = Number.isFinite(speed) && speed > 0
            ? ` \u2014 ${formatBytes(speed)}/s`
            : "";
          setStatus(`Đang tải\u2026 ${formatBytes(done)}${speedTxt}`);
        }
        return;
      }

      // Bundle progress: count-based completed/total items.
      if (!busy || activeDownloadMode !== "bundle") return;
      const completed = Number(payload.completed);
      const total = Number(payload.total);
      if (Number.isFinite(completed) && Number.isFinite(total) && total > 0) {
        setProgress(completed, total);
        setStatus(`Đang lưu toàn bộ bài đăng (${completed}/${total} mục)...`);
      }
    }).then((unlisten: TikTokLyteUnlisten) => {
      if (progressPageUnloading) unlisten();
      else unlistenProgress = unlisten;
    }).catch(() => {});
  }

  const openFolderHandler = () => {
    invoke("open_downloads_folder").catch(error => {
      setStatus(error?.message || String(error), "err");
    });
  };
  openFolderBtn.addEventListener("click", openFolderHandler);
  if (statusOpenBtn) statusOpenBtn.addEventListener("click", openFolderHandler);

  window.__tiktoklyteLoadDownloaderContext = loadPendingContext;
  updateUrlControls();
  updateActionButtons();
  loadPendingContext();
})();
