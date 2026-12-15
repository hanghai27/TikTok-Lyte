// Splash/bootstrap page. The main TikTok WebView uses the full window.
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
  launch();
}

function onOnline(): void {
  prepareAndLaunch();
}

if (retryBtn) retryBtn.addEventListener("click", prepareAndLaunch);
prepareAndLaunch();
