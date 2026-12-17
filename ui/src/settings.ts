// TikTok-Lyte settings page — TypeScript via window.__TAURI__ (withGlobalTauri).
import { invoke } from "@tauri-apps/api/core";

interface Settings {
  zoom?: number;
  alwaysOnTop?: boolean;
  closeToTray?: boolean;
  keepAwake?: boolean;
  adblock?: boolean;
  downloadDir?: string;
  summonShortcut?: string;
  syncEnabled?: boolean;
  syncManifestUrl?: string;
  syncIntervalMinutes?: number;
  syncEpoch?: number;
  updateFeedUrl?: string;
  updateAuto?: boolean;
}

interface CheckResult {
  state: string;
  message?: string;
}

const form = document.getElementById("form") as HTMLElement;
const status = document.getElementById("status") as HTMLElement;
let patch: Partial<Settings> = {};
let fieldId = 0;

function showStatus(message: string, state: "info" | "success" | "error" = "info"): void {
  status.textContent = message;
  status.dataset.state = state;
}

function formatError(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function el<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className?: string,
  text?: string
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function row(label: string, control: HTMLElement): HTMLElement {
  const wrap = el("label", "row");
  wrap.append(el("span", "row-label", label), control);
  return wrap;
}

function field(label: string, input: HTMLElement, hint?: string): HTMLElement {
  const wrap = el("div", "field");
  const id = `setting-field-${++fieldId}`;
  input.id = id;
  const labelElement = el("label", "field-label", label);
  labelElement.htmlFor = id;
  wrap.append(labelElement, input);
  if (hint) wrap.append(el("div", "field-hint", hint));
  return wrap;
}

function toggle(checked: boolean | undefined, onChange: (v: boolean) => void): HTMLInputElement {
  const input = el("input");
  input.type = "checkbox";
  // `?? true`: unset settings default to enabled, matching backend defaults.
  input.checked = checked ?? true;
  input.addEventListener("change", () => onChange(input.checked));
  return input;
}

function text(
  value: string | undefined,
  onChange: (v: string) => void,
  placeholder?: string
): HTMLInputElement {
  const input = el("input");
  input.type = "text";
  input.value = value ?? "";
  if (placeholder) input.placeholder = placeholder;
  input.addEventListener("change", () => onChange(input.value.trim()));
  return input;
}

function actionButton(label: string, run: (btn: HTMLButtonElement) => Promise<void>): HTMLButtonElement {
  const btn = el("button", "ghost", label);
  btn.type = "button";
  btn.addEventListener("click", () => {
    btn.disabled = true;
    void run(btn)
      .catch((error: unknown) => {
        showStatus(`Thao tác thất bại: ${formatError(error)}`, "error");
      })
      .finally(() => {
        btn.disabled = false;
      });
  });
  return btn;
}

/// Persist pending edits so actions below run against saved settings.
async function savePatch(): Promise<void> {
  if (Object.keys(patch).length === 0) return;
  await invoke("settings_set", { patch });
  patch = {};
}

function checkActionButton(
  label: string,
  pendingText: string,
  failPrefix: string,
  command: "sync_check" | "update_check",
  args?: Record<string, unknown>
): HTMLButtonElement {
  return actionButton(label, async () => {
    showStatus(pendingText);
    try {
      await savePatch();
      const r = await invoke<CheckResult>(command, args);
      showStatus(r.message || r.state, r.state === "error" ? "error" : "success");
    } catch (e) {
      showStatus(`${failPrefix}: ${formatError(e)}`, "error");
    }
  });
}

async function main(): Promise<void> {
  let settings: Settings;
  try {
    settings = await invoke<Settings>("settings_get");
  } catch (error) {
    showStatus(`Không thể tải cài đặt: ${formatError(error)}`, "error");
    return;
  }

  const zoom = el("select");
  for (const v of [50, 75, 100, 125, 150]) {
    const opt = el("option", "", `${v}%`);
    opt.value = String(v);
    if (v === (settings.zoom || 100)) opt.selected = true;
    zoom.appendChild(opt);
  }
  zoom.addEventListener("change", () => {
    patch.zoom = Number(zoom.value);
  });
  form.append(field("Tỷ lệ thu phóng", zoom));

  form.append(row("Chặn quảng cáo", toggle(settings.adblock, (v) => (patch.adblock = v))));
  form.append(row("Luôn hiển thị trên cùng", toggle(settings.alwaysOnTop, (v) => (patch.alwaysOnTop = v))));
  form.append(row("Thu nhỏ xuống khay hệ thống khi đóng", toggle(settings.closeToTray, (v) => (patch.closeToTray = v))));
  form.append(row("Ngăn máy tính ngủ khi đang phát", toggle(settings.keepAwake, (v) => (patch.keepAwake = v))));

  form.append(
    field(
      "Thư mục tải xuống",
      text(settings.downloadDir, (v) => (patch.downloadDir = v), "Mặc định: thư mục Tải xuống của hệ thống"),
      "Để trống để dùng thư mục ~/Downloads"
    )
  );

  // --- Sync ---
  form.append(el("h2", "", "Đồng bộ"));
  form.append(row("Bật đồng bộ từ xa", toggle(settings.syncEnabled, (v) => (patch.syncEnabled = v))));
  form.append(
    field(
      "URL tệp cấu hình đồng bộ",
      text(settings.syncManifestUrl, (v) => (patch.syncManifestUrl = v), "https://example.com/manifest.json")
    )
  );
  const interval = el("input");
  interval.type = "number";
  interval.min = "5";
  interval.value = String(settings.syncIntervalMinutes || 30);
  interval.addEventListener("change", () => {
    patch.syncIntervalMinutes = Math.max(5, Number(interval.value) || 30);
  });
  form.append(field("Chu kỳ đồng bộ (phút)", interval, "Tối thiểu 5 phút"));

  form.append(
    checkActionButton(
      "Đồng bộ ngay",
      "Đang lưu và đồng bộ...",
      "Đồng bộ thất bại",
      "sync_check",
      { manual: true }
    )
  );

  // --- Updates ---
  form.append(el("h2", "", "Cập nhật"));
  form.append(
    field(
      "URL nguồn cập nhật",
      text(settings.updateFeedUrl, (v) => (patch.updateFeedUrl = v), "https://example.com/releases"),
      "Thư mục chứa tệp latest.yml"
    )
  );
  form.append(row("Kiểm tra cập nhật khi khởi động", toggle(settings.updateAuto, (v) => (patch.updateAuto = v))));

  form.append(
    checkActionButton(
      "Kiểm tra cập nhật",
      "Đang lưu và kiểm tra cập nhật...",
      "Kiểm tra thất bại",
      "update_check"
    )
  );
}

const saveBtn = document.getElementById("save");
if (saveBtn) {
  saveBtn.addEventListener("click", () => {
    // Flush a focused input whose 'change' hasn't fired yet (Save clicked
    // before blur) so its value is not silently dropped.
    const active = document.activeElement;
    if (active instanceof HTMLElement) {
      active.dispatchEvent(new Event("change", { bubbles: true }));
    }
    const btn = saveBtn as HTMLButtonElement;
    btn.disabled = true;
    showStatus("Đang lưu thay đổi...");
    void savePatch()
      .then(() => {
        showStatus("Đã lưu cài đặt.", "success");
      })
      .catch((error: unknown) => {
        showStatus(`Lưu cài đặt thất bại: ${formatError(error)}`, "error");
      })
      .finally(() => {
        btn.disabled = false;
      });
  });
}

void main().catch((error: unknown) => {
  showStatus(`Không thể khởi tạo trang cài đặt: ${formatError(error)}`, "error");
});
