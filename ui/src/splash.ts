// Splash/bootstrap page. The main TikTok WebView uses the full window.
const statusText = document.getElementById("status-text");
const retryBtn = document.getElementById("retry-btn") as HTMLButtonElement | null;
const taglineText = document.getElementById("tagline-text");

const CAPTIONS = [
  "Mang âm nhạc đến màn hình máy tính của bạn",
  "Lướt vô tận, giao diện gọn gàng",
  "Sẵn sàng cho trải nghiệm giải trí mỗi ngày?",
  "Nhanh, nhẹ và vận hành bởi Rust",
  "Trải nghiệm TikTok với hiệu suất tối ưu",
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
  if (statusText) statusText.textContent = "Đang chuyển đến TikTok...";
  window.setTimeout(() => window.location.replace("https://www.tiktok.com/"), 350);
}

function prepareAndLaunch(): void {
  if (!isOnline()) {
    if (statusText) statusText.textContent = "Không phát hiện kết nối Internet.";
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
