// Splash/bootstrap page plus the native 48px sidebar child WebView.
// The TikTok WebView itself is never recreated, preserving its existing profile/session.
import { emit } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { LogicalPosition, LogicalSize } from "@tauri-apps/api/dpi";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getAllWebviews, getCurrentWebview, Webview } from "@tauri-apps/api/webview";

const SIDEBAR_WIDTH = 48;
const SIDEBAR_LABEL = "native-sidebar";
const brandLogo = new URL("../assets/brand.svg", import.meta.url).href;
const isSidebarDocument = new URLSearchParams(window.location.search).get("__native_sidebar") === "1";

function renderNativeSidebar(): void {
  document.title = "TikTok-Lyte";
  document.documentElement.style.cssText = "width:48px;height:100%;overflow:hidden;background:#0b0d14;";
  document.body.style.cssText = "display:flex;flex-direction:column;align-items:center;justify-content:flex-start;width:48px;height:100%;margin:0;overflow:hidden;background:#0b0d14;color:#f7f8fc;font-family:Inter,Segoe UI,Arial,sans-serif;user-select:none;";
  const style = document.createElement("style");
  style.textContent = `
    *{box-sizing:border-box} body{display:flex;flex-direction:column;align-items:center;border-right:1px solid rgba(255,255,255,.07);background:linear-gradient(180deg,#111522 0%,#0b0d14 52%,#10101a 100%)}
    .brand{flex:0 0 auto;width:34px;height:34px;margin:11px 0 16px;object-fit:contain;filter:drop-shadow(0 5px 12px #00d9ee26)}
    .nav{display:flex;flex:1 1 auto;flex-direction:column;align-items:center;gap:8px;width:100%;min-height:0;overflow-y:auto;overflow-x:hidden;scrollbar-width:none}
    .nav::-webkit-scrollbar{display:none}
    .divider{flex:0 0 auto;width:24px;height:1px;background:#ffffff24;margin:10px 0}
    button{position:relative;flex:0 0 38px;width:38px;height:38px;min-height:38px;border:1px solid transparent;border-radius:11px;background:transparent;color:#c3cada;display:grid;place-items:center;font-size:19px;cursor:pointer;transition:background .16s,border-color .16s,color .16s,transform .16s}
    button:hover{background:#ffffff14;border-color:#ffffff20;color:#fff;transform:translateY(-1px)}button.active{color:#fff;background:linear-gradient(135deg,#00d9ee30,#ff287d28);border-color:#00d9ee70;box-shadow:inset 0 0 16px #00d9ee12}
    button:focus-visible{outline:2px solid #00d9ee;outline-offset:1px}button span{font-size:19px;line-height:1}
    .bottom{flex:0 0 auto;width:100%;margin-top:auto;display:flex;flex-direction:column;align-items:center;gap:7px;padding:8px 0 max(12px,env(safe-area-inset-bottom));background:linear-gradient(180deg,transparent,#10101a 18%)}
    .tip{position:absolute;left:43px;top:50%;transform:translateY(-50%);padding:6px 9px;border-radius:7px;background:#191e2b;color:#f8fafc;font-size:11px;white-space:nowrap;opacity:0;pointer-events:none;box-shadow:0 8px 24px #0008;z-index:10}
    button:hover .tip{opacity:1}
  `;
  document.head.append(style);
  document.body.innerHTML = `
    <img class="brand" src="${brandLogo}" alt="" title="TikTok-Lyte">
    <nav class="nav" aria-label="TikTok navigation">
      <button class="active" data-nav="for_you" aria-label="For You"><span>⌂</span><i class="tip">For You</i></button>
      <button data-nav="following" aria-label="Following"><span>◎</span><i class="tip">Following</i></button>
      <button data-nav="friends" aria-label="Friends"><span>♧</span><i class="tip">Friends</i></button>
      <button data-nav="explore" aria-label="Explore"><span>⌕</span><i class="tip">Explore</i></button>
      <button data-nav="live" aria-label="LIVE"><span>◉</span><i class="tip">LIVE</i></button>
      <button data-nav="messages" aria-label="Messages"><span>✉</span><i class="tip">Messages</i></button>
      <button data-nav="upload" aria-label="Upload"><span>＋</span><i class="tip">Upload</i></button>
    </nav>
    <div class="divider"></div>
    <div class="bottom">
      <button data-action="downloader" aria-label="Media Downloader"><span>⇩</span><i class="tip">Media Downloader</i></button>
      <button data-action="downloads" aria-label="Downloads"><span>▤</span><i class="tip">Downloads</i></button>
      <button data-action="settings" aria-label="Settings"><span>⚙</span><i class="tip">Settings</i></button>
    </div>
  `;
  document.querySelectorAll<HTMLButtonElement>("[data-nav]").forEach((button) => {
    button.addEventListener("click", async () => {
      document.querySelectorAll("[data-nav]").forEach((item) => item.classList.remove("active"));
      button.classList.add("active");
      const target = button.dataset.nav;
      if (target) await emit("tiktoklyte:sidebar:navigate", target);
    });
  });
  document.querySelectorAll<HTMLButtonElement>("[data-action]").forEach((button) => {
    button.addEventListener("click", async () => {
      try {
        switch (button.dataset.action) {
          case "downloader": await invoke("open_downloader_window", {}); break;
          case "downloads": await invoke("open_downloads_folder", {}); break;
          case "settings": await invoke("open_settings", {}); break;
        }
      } catch (error) {
        console.error("[TikTok-Lyte] Sidebar action failed:", error);
      }
    });
  });
}

async function prepareNativeShell(): Promise<void> {
  const all = await getAllWebviews();
  let sidebar = all.find((webview) => webview.label === SIDEBAR_LABEL);
  if (!sidebar) {
    sidebar = new Webview(getCurrentWindow(), SIDEBAR_LABEL, {
      url: new URL("index.html?__native_sidebar=1", window.location.href).toString(),
      x: 0,
      y: 0,
      width: SIDEBAR_WIDTH,
      height: Math.max(window.innerHeight, 1),
    });
    // WebView creation is asynchronous. Bound the wait so a missed native
    // event cannot leave the splash screen running forever.
    const creationResult = await new Promise<"created" | "error" | "timeout">((resolve) => {
      let settled = false;
      const finish = (result: "created" | "error" | "timeout") => {
        if (settled) return;
        settled = true;
        window.clearTimeout(timeoutId);
        resolve(result);
      };
      const timeoutId = window.setTimeout(() => finish("timeout"), 5000);
      void sidebar?.once("tauri://created", () => finish("created"));
      void sidebar?.once("tauri://error", (event) => {
        console.error("[TikTok-Lyte] Native sidebar WebView failed:", event);
        finish("error");
      });
    });

    if (creationResult === "error") {
      throw new Error("Native sidebar WebView creation failed.");
    }
    if (creationResult === "timeout") {
      // The created event can race listener registration. Verify native state
      // before deciding that creation actually failed.
      const webviews = await getAllWebviews();
      if (!webviews.some((webview) => webview.label === SIDEBAR_LABEL)) {
        throw new Error("Native sidebar WebView was not created within 5 seconds.");
      }
    }
  }

  // Move the existing TikTok WebView; do not reload or replace its session.
  const main = getCurrentWebview();
  await Promise.all([
    sidebar.setPosition(new LogicalPosition(0, 0)),
    sidebar.setSize(new LogicalSize(SIDEBAR_WIDTH, Math.max(window.innerHeight, 1))),
    main.setPosition(new LogicalPosition(SIDEBAR_WIDTH, 0)),
    main.setSize(new LogicalSize(Math.max(window.innerWidth - SIDEBAR_WIDTH, 1), Math.max(window.innerHeight, 1))),
  ]);
}

if (isSidebarDocument) {
  console.info("[TikTok-Lyte] Native sidebar document loaded:", window.location.href);
  renderNativeSidebar();
} else {
  const statusText = document.getElementById("status-text");
  const retryBtn = document.getElementById("retry-btn") as HTMLButtonElement | null;
  const taglineText = document.getElementById("tagline-text");
  const CAPTIONS = [
    "Bringing the beat to your desktop",
    "Infinite scroll, zero clutter",
    "Ready for your daily dose of dopamine?",
    "Fast, lightweight & powered by Rust",
    "Experience TikTok at peak performance",
  ];
  let captionIdx = 0;
  let swapTimer: number | null = null;
  const taglineTimer = window.setInterval(() => {
    if (!taglineText) return;
    taglineText.style.opacity = "0";
    swapTimer = window.setTimeout(() => {
      swapTimer = null;
      captionIdx = (captionIdx + 1) % CAPTIONS.length;
      taglineText.textContent = CAPTIONS[captionIdx];
      taglineText.style.opacity = "1";
    }, 400);
  }, 2000);

  let launched = false;
  let onlineListenerAdded = false;
  let shellPrepared = false;

  function isOnline(): boolean {
    return typeof navigator === "undefined" || navigator.onLine !== false;
  }

  function launch(): void {
    if (launched) return;
    launched = true;
    window.clearInterval(taglineTimer);
    if (swapTimer !== null) {
      window.clearTimeout(swapTimer);
      swapTimer = null;
    }
    window.removeEventListener("online", onOnline);
    onlineListenerAdded = false;
    if (statusText) statusText.textContent = "Redirecting to TikTok...";
    window.setTimeout(() => window.location.replace("https://www.tiktok.com/"), 350);
  }

  function prepareAndLaunch(): void {
    if (!isOnline()) {
      if (statusText) statusText.textContent = "No internet connection detected.";
      if (retryBtn) retryBtn.style.display = "inline-block";
      if (!onlineListenerAdded) {
        onlineListenerAdded = true;
        window.addEventListener("online", onOnline);
      }
      return;
    }
    if (shellPrepared) { launch(); return; }
    shellPrepared = true;
    void prepareNativeShell().catch((error: unknown) => {
      console.error("[TikTok-Lyte] Native sidebar initialization failed:", error);
    }).finally(launch);
  }

  function onOnline(): void { prepareAndLaunch(); }
  if (retryBtn) retryBtn.addEventListener("click", prepareAndLaunch);
  prepareAndLaunch();
}
