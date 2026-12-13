// Splash/bootstrap page — TypeScript. Shows the animated splash while warming
// the connection to TikTok, then redirects into the feed.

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
  window.removeEventListener("online", launch);
  onlineListenerAdded = false;
  if (statusText) statusText.textContent = "Redirecting to TikTok...";
  // `location.replace` keeps the splash out of session history so Back never
  // lands on a page that immediately re-redirects.
  window.setTimeout(() => {
    window.location.replace("https://www.tiktok.com/");
  }, 350);
}

function checkOnlineAndRedirect(): void {
  if (isOnline()) {
    launch();
    return;
  }
  if (statusText) statusText.textContent = "No internet connection detected.";
  if (retryBtn) retryBtn.style.display = "inline-block";
  if (!onlineListenerAdded) {
    onlineListenerAdded = true;
    window.addEventListener("online", launch);
  }
}

if (retryBtn) {
  retryBtn.addEventListener("click", () => {
    if (launched) return;
    if (statusText) statusText.textContent = "Checking connection...";
    checkOnlineAndRedirect();
  });
}

checkOnlineAndRedirect();
