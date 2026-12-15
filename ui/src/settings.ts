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

function showStatus(message: string, state: "info" | "success" | "error" = "info"): void {
  status.textContent = message;
  status.dataset.state = state;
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
  const id = `setting-${label.toLowerCase().replace(/[^a-z0-9]+/g, "-")}`;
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
        showStatus(`Action failed: ${error instanceof Error ? error.message : String(error)}`, "error");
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

async function main(): Promise<void> {
  let settings: Settings;
  try {
    settings = await invoke<Settings>("settings_get");
  } catch (error) {
    showStatus(`Failed to load settings: ${String(error)}`, "error");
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
  form.append(field("Zoom", zoom));

  form.append(row("Ad blocking", toggle(settings.adblock, (v) => (patch.adblock = v))));
  form.append(row("Always on top", toggle(settings.alwaysOnTop, (v) => (patch.alwaysOnTop = v))));
  form.append(row("Close to tray", toggle(settings.closeToTray, (v) => (patch.closeToTray = v))));
  form.append(row("Keep awake while playing", toggle(settings.keepAwake, (v) => (patch.keepAwake = v))));

  form.append(
    field(
      "Download folder",
      text(settings.downloadDir, (v) => (patch.downloadDir = v), "Default: system Downloads folder"),
      "Leave empty for ~/Downloads"
    )
  );

  // --- Sync ---
  form.append(el("h2", "", "Sync"));
  form.append(row("Enable remote sync", toggle(settings.syncEnabled, (v) => (patch.syncEnabled = v))));
  form.append(
    field(
      "Sync manifest URL",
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
  form.append(field("Sync interval (minutes)", interval, "Minimum 5"));

  form.append(
    actionButton("Sync now", async () => {
      showStatus("Saving and syncing...");
      try {
        await savePatch();
        const r = await invoke<CheckResult>("sync_check", { manual: true });
        showStatus(r.message || r.state, r.state === "error" ? "error" : "success");
      } catch (e) {
        showStatus(`Sync failed: ${String(e)}`, "error");
      }
    })
  );

  // --- Updates ---
  form.append(el("h2", "", "Updates"));
  form.append(
    field(
      "Update feed URL",
      text(settings.updateFeedUrl, (v) => (patch.updateFeedUrl = v), "https://example.com/releases"),
      "Folder containing latest.yml"
    )
  );
  form.append(row("Check for updates on start", toggle(settings.updateAuto, (v) => (patch.updateAuto = v))));

  form.append(
    actionButton("Check for updates", async () => {
      showStatus("Saving and checking for updates...");
      try {
        await savePatch();
        const r = await invoke<CheckResult>("update_check");
        showStatus(r.message || r.state, r.state === "error" ? "error" : "success");
      } catch (e) {
        showStatus(`Check failed: ${String(e)}`, "error");
      }
    })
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
    showStatus("Saving changes...");
    void savePatch()
      .then(() => {
        showStatus("Settings saved.", "success");
      })
      .catch((error: unknown) => {
        showStatus(
          `Save failed: ${error instanceof Error ? error.message : String(error)}`,
          "error"
        );
      })
      .finally(() => {
        btn.disabled = false;
      });
  });
}

void main().catch((error: unknown) => {
  showStatus(
    `Settings failed to initialize: ${error instanceof Error ? error.message : String(error)}`,
    "error"
  );
});
