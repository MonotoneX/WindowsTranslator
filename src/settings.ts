import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  applyTheme,
  type AppSettings,
  type CaptureScope,
  type LookupGranularity,
  type ModifierKey,
  type SnipHotkey,
  type ThemeMode,
  type TriggerMode,
  type UpdateInfo,
} from "./types";

const enabledToggle = document.getElementById("enabled-toggle") as HTMLInputElement;
const sourceLangSelect = document.getElementById("source-lang") as HTMLSelectElement;
const targetLangSelect = document.getElementById("target-lang") as HTMLSelectElement;
const swapLangsBtn = document.getElementById("swap-langs-btn") as HTMLButtonElement;

const triggerModeGroup = document.getElementById("trigger-mode-group") as HTMLDivElement;
const modifierKeyField = document.getElementById("modifier-key-field") as HTMLDivElement;
const modifierKeySelect = document.getElementById("modifier-key") as HTMLSelectElement;
const pauseDelayField = document.getElementById("pause-delay-field") as HTMLDivElement;
const pauseDelaySlider = document.getElementById("pause-delay") as HTMLInputElement;
const pauseDelayValue = document.getElementById("pause-delay-value") as HTMLSpanElement;

const snipHotkeySelect = document.getElementById("snip-hotkey") as HTMLSelectElement;
const snipNowBtn = document.getElementById("snip-now-btn") as HTMLButtonElement;

const touchBubbleToggle = document.getElementById("touch-bubble-toggle") as HTMLInputElement;
const touchSizeField = document.getElementById("touch-size-field") as HTMLDivElement;
const touchSizeSlider = document.getElementById("touch-size") as HTMLInputElement;
const touchSizeValue = document.getElementById("touch-size-value") as HTMLSpanElement;
const touchOpacityField = document.getElementById("touch-opacity-field") as HTMLDivElement;
const touchOpacitySlider = document.getElementById("touch-opacity") as HTMLInputElement;
const touchOpacityValue = document.getElementById("touch-opacity-value") as HTMLSpanElement;
const autoSelectionToggle = document.getElementById("auto-selection-toggle") as HTMLInputElement;
const startupToggle = document.getElementById("startup-toggle") as HTMLInputElement;

const appVersionBadge = document.getElementById("app-version") as HTMLSpanElement;
const updatesStartupToggle = document.getElementById("updates-startup-toggle") as HTMLInputElement;
const checkUpdatesBtn = document.getElementById("check-updates-btn") as HTMLButtonElement;
const updateStatus = document.getElementById("update-status") as HTMLSpanElement;
const updateBanner = document.getElementById("update-banner") as HTMLDivElement;
const updateBannerText = document.getElementById("update-banner-text") as HTMLSpanElement;
const installUpdateBtn = document.getElementById("install-update-btn") as HTMLButtonElement;

const themeGroup = document.getElementById("theme-group") as HTMLDivElement;
const granularityGroup = document.getElementById("granularity-group") as HTMLDivElement;
const captureScopeField = document.getElementById("capture-scope-field") as HTMLDivElement;
const captureScopeGroup = document.getElementById("capture-scope-group") as HTMLDivElement;
const highlightToggle = document.getElementById("highlight-toggle") as HTMLInputElement;
const autoDismissToggle = document.getElementById("auto-dismiss-toggle") as HTMLInputElement;
const autoDismissSliderField = document.getElementById("auto-dismiss-slider-field") as HTMLDivElement;
const autoDismissSlider = document.getElementById("auto-dismiss") as HTMLInputElement;
const autoDismissValue = document.getElementById("auto-dismiss-value") as HTMLSpanElement;

const testWordInput = document.getElementById("test-word") as HTMLInputElement;
const testSentenceInput = document.getElementById("test-sentence") as HTMLInputElement;
const testBtn = document.getElementById("test-btn") as HTMLButtonElement;
const statusMsg = document.getElementById("status-msg") as HTMLSpanElement;

let currentSettings: AppSettings = {
  enabled: true,
  trigger_mode: "modifier",
  modifier_key: "alt",
  pause_delay_ms: 450,
  granularity: "both",
  capture_scope: "paragraph",
  auto_dismiss_enabled: true,
  auto_dismiss_ms: 6000,
  show_capture_highlight: true,
  show_touch_bubble: false,
  touch_bubble_size: 52,
  touch_bubble_opacity: 90,
  auto_translate_selection: false,
  launch_at_startup: true,
  check_updates_on_startup: true,
  source_lang: "en",
  target_lang: "ar",
  snip_hotkey: "ctrl_shift_t",
  theme: "system",
};
let settingsLoaded = false;

function setSegmentedActive(container: HTMLElement, value: string) {
  container.querySelectorAll<HTMLButtonElement>("button").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.value === value);
  });
}

function renderSettings(settings: AppSettings) {
  currentSettings = settings;
  settingsLoaded = true;
  applyTheme(settings.theme);

  enabledToggle.checked = settings.enabled;
  sourceLangSelect.value = settings.source_lang;
  targetLangSelect.value = settings.target_lang;
  swapLangsBtn.disabled = settings.source_lang === "auto";

  setSegmentedActive(triggerModeGroup, settings.trigger_mode);
  modifierKeySelect.value = settings.modifier_key;

  pauseDelaySlider.value = String(settings.pause_delay_ms);
  pauseDelayValue.textContent = `${settings.pause_delay_ms} ms`;

  snipHotkeySelect.value = settings.snip_hotkey;
  touchBubbleToggle.checked = settings.show_touch_bubble;
  touchSizeSlider.value = String(settings.touch_bubble_size);
  touchSizeValue.textContent = `${settings.touch_bubble_size} px`;
  touchOpacitySlider.value = String(settings.touch_bubble_opacity);
  touchOpacityValue.textContent = `${settings.touch_bubble_opacity}%`;
  touchSizeField.classList.toggle("disabled", !settings.show_touch_bubble);
  touchOpacityField.classList.toggle("disabled", !settings.show_touch_bubble);
  autoSelectionToggle.checked = settings.auto_translate_selection;
  startupToggle.checked = settings.launch_at_startup;
  updatesStartupToggle.checked = settings.check_updates_on_startup;
  setSegmentedActive(themeGroup, settings.theme);
  setSegmentedActive(granularityGroup, settings.granularity);
  setSegmentedActive(captureScopeGroup, settings.capture_scope);
  captureScopeField.classList.toggle("disabled", settings.granularity === "word");

  highlightToggle.checked = settings.show_capture_highlight;
  autoDismissToggle.checked = settings.auto_dismiss_enabled;
  autoDismissSlider.value = String(settings.auto_dismiss_ms);
  autoDismissValue.textContent = settings.auto_dismiss_enabled
    ? `${(settings.auto_dismiss_ms / 1000).toFixed(1)} s`
    : "Off";
  autoDismissSliderField.classList.toggle("disabled", !settings.auto_dismiss_enabled);

  modifierKeyField.classList.toggle("disabled", settings.trigger_mode === "auto");
  pauseDelayField.classList.toggle("disabled", settings.trigger_mode === "modifier");
}

async function refreshSettings(retries = 3): Promise<boolean> {
  for (let attempt = 0; attempt < retries; attempt++) {
    try {
      const latest = await invoke<AppSettings>("get_settings");
      renderSettings(latest);
      return true;
    } catch (err) {
      if (attempt === retries - 1) {
        statusMsg.textContent = `Failed to load settings: ${String(err)}`;
      } else {
        await new Promise((r) => window.setTimeout(r, 150 * (attempt + 1)));
      }
    }
  }
  return false;
}

async function saveSettings(patch: Partial<AppSettings>) {
  if (!settingsLoaded) {
    await refreshSettings(2);
  }
  const next: AppSettings = { ...currentSettings, ...patch };
  renderSettings(next);
  try {
    const saved = await invoke<AppSettings>("update_settings", { newSettings: next });
    renderSettings(saved);
    statusMsg.textContent = "Settings saved";
    window.setTimeout(() => {
      if (statusMsg.textContent === "Settings saved") {
        statusMsg.textContent = "";
      }
    }, 1500);
  } catch (err) {
    statusMsg.textContent = `Save error: ${String(err)}`;
  }
}

enabledToggle.addEventListener("change", () => {
  void saveSettings({ enabled: enabledToggle.checked });
});

sourceLangSelect.addEventListener("change", () => {
  void saveSettings({ source_lang: sourceLangSelect.value });
});

targetLangSelect.addEventListener("change", () => {
  void saveSettings({ target_lang: targetLangSelect.value });
});

swapLangsBtn.addEventListener("click", () => {
  if (currentSettings.source_lang === "auto") return;
  void saveSettings({
    source_lang: currentSettings.target_lang,
    target_lang: currentSettings.source_lang,
  });
});

triggerModeGroup.addEventListener("click", (e) => {
  const btn = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-value]");
  if (!btn?.dataset.value) return;
  void saveSettings({ trigger_mode: btn.dataset.value as TriggerMode });
});

modifierKeySelect.addEventListener("change", () => {
  void saveSettings({ modifier_key: modifierKeySelect.value as ModifierKey });
});

pauseDelaySlider.addEventListener("input", () => {
  pauseDelayValue.textContent = `${pauseDelaySlider.value} ms`;
});

pauseDelaySlider.addEventListener("change", () => {
  void saveSettings({ pause_delay_ms: Number(pauseDelaySlider.value) });
});

snipHotkeySelect.addEventListener("change", () => {
  void saveSettings({ snip_hotkey: snipHotkeySelect.value as SnipHotkey });
});

snipNowBtn.addEventListener("click", () => {
  void invoke("start_region_snip");
});

touchBubbleToggle.addEventListener("change", () => {
  void saveSettings({ show_touch_bubble: touchBubbleToggle.checked });
});

touchSizeSlider.addEventListener("input", () => {
  touchSizeValue.textContent = `${touchSizeSlider.value} px`;
});

touchSizeSlider.addEventListener("change", () => {
  void saveSettings({ touch_bubble_size: Number(touchSizeSlider.value) });
});

touchOpacitySlider.addEventListener("input", () => {
  touchOpacityValue.textContent = `${touchOpacitySlider.value}%`;
});

touchOpacitySlider.addEventListener("change", () => {
  void saveSettings({ touch_bubble_opacity: Number(touchOpacitySlider.value) });
});

autoSelectionToggle.addEventListener("change", () => {
  void saveSettings({ auto_translate_selection: autoSelectionToggle.checked });
});

startupToggle.addEventListener("change", () => {
  void saveSettings({ launch_at_startup: startupToggle.checked });
});

updatesStartupToggle.addEventListener("change", () => {
  void saveSettings({ check_updates_on_startup: updatesStartupToggle.checked });
});

function showUpdateAvailable(info: UpdateInfo) {
  if (!info.available || !info.version) return;
  updateBannerText.textContent = `Version v${info.version} is available!`;
  updateBanner.classList.remove("hidden");
  updateStatus.textContent = `Update ready (v${info.version})`;
}

checkUpdatesBtn.addEventListener("click", async () => {
  checkUpdatesBtn.disabled = true;
  updateStatus.textContent = "Checking for updates...";
  try {
    const info = await invoke<UpdateInfo>("check_for_updates");
    if (info.available && info.version) {
      showUpdateAvailable(info);
    } else {
      updateBanner.classList.add("hidden");
      updateStatus.textContent = `You're up to date (v${info.current_version})`;
    }
  } catch (err) {
    updateStatus.textContent = String(err);
  } finally {
    checkUpdatesBtn.disabled = false;
  }
});

installUpdateBtn.addEventListener("click", async () => {
  installUpdateBtn.disabled = true;
  installUpdateBtn.textContent = "Downloading...";
  updateStatus.textContent = "Downloading and installing update...";
  try {
    await invoke("install_update");
  } catch (err) {
    updateStatus.textContent = String(err);
    installUpdateBtn.disabled = false;
    installUpdateBtn.textContent = "Install & Restart";
  }
});

themeGroup.addEventListener("click", (e) => {
  const btn = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-value]");
  if (!btn?.dataset.value) return;
  void saveSettings({ theme: btn.dataset.value as ThemeMode });
});

granularityGroup.addEventListener("click", (e) => {
  const btn = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-value]");
  if (!btn?.dataset.value) return;
  void saveSettings({ granularity: btn.dataset.value as LookupGranularity });
});

captureScopeGroup.addEventListener("click", (e) => {
  const btn = (e.target as HTMLElement).closest<HTMLButtonElement>("button[data-value]");
  if (!btn?.dataset.value) return;
  void saveSettings({ capture_scope: btn.dataset.value as CaptureScope });
});

highlightToggle.addEventListener("change", () => {
  void saveSettings({ show_capture_highlight: highlightToggle.checked });
});

autoDismissToggle.addEventListener("change", () => {
  void saveSettings({ auto_dismiss_enabled: autoDismissToggle.checked });
});

autoDismissSlider.addEventListener("input", () => {
  autoDismissValue.textContent = `${(Number(autoDismissSlider.value) / 1000).toFixed(1)} s`;
});

autoDismissSlider.addEventListener("change", () => {
  void saveSettings({ auto_dismiss_ms: Number(autoDismissSlider.value) });
});

testBtn.addEventListener("click", async () => {
  testBtn.disabled = true;
  statusMsg.textContent = "Translating...";
  try {
    const word = testWordInput.value.trim() || null;
    const sentence = testSentenceInput.value.trim() || null;
    await invoke("test_translate_popup", { word, sentence });
    statusMsg.textContent = "Popup shown";
  } catch (err) {
    statusMsg.textContent = String(err);
  } finally {
    testBtn.disabled = false;
  }
});

async function init() {
  await listen<AppSettings>("settings-changed", ({ payload }) => {
    renderSettings(payload);
  });

  await listen<UpdateInfo>("update-available", ({ payload }) => {
    showUpdateAvailable(payload);
  });

  window.addEventListener("focus", () => {
    void refreshSettings(1);
  });

  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) {
      void refreshSettings(1);
    }
  });

  try {
    const version = await invoke<string>("get_app_version");
    appVersionBadge.textContent = `v${version}`;
  } catch {
    // Keep fallback badge text
  }

  await refreshSettings(4);
}

void init();
