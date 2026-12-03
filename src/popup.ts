import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import {
  applyTheme,
  isRtlLang,
  type AppSettings,
  type CaptureSource,
  type ErrorPayload,
  type LoadingPayload,
  type TranslationPayload,
} from "./types";

const card = document.getElementById("card") as HTMLDivElement;
const sourceBadge = document.getElementById("source-badge") as HTMLSpanElement;
const langBadge = document.getElementById("lang-badge") as HTMLSpanElement;
const snipBtn = document.getElementById("snip-btn") as HTMLButtonElement;
const copyBtn = document.getElementById("copy-btn") as HTMLButtonElement;
const closeBtn = document.getElementById("close-btn") as HTMLButtonElement;

const loadingState = document.getElementById("loading-state") as HTMLDivElement;
const loadingText = document.getElementById("loading-text") as HTMLSpanElement;
const errorState = document.getElementById("error-state") as HTMLDivElement;
const resultState = document.getElementById("result-state") as HTMLDivElement;

const wordBlock = document.getElementById("word-block") as HTMLDivElement;
const wordTranslated = document.getElementById("word-translated") as HTMLDivElement;
const wordOriginal = document.getElementById("word-original") as HTMLDivElement;
const divider = document.getElementById("divider") as HTMLDivElement;
const sentenceBlock = document.getElementById("sentence-block") as HTMLDivElement;
const sentenceTranslated = document.getElementById("sentence-translated") as HTMLDivElement;
const sentenceOriginal = document.getElementById("sentence-original") as HTMLDivElement;

let dismissTimer: number | null = null;
let isHovered = false;
let latestTranslatedText = "";
let lastDismissMs = 6000;

function clearDismissTimer() {
  if (dismissTimer !== null) {
    window.clearTimeout(dismissTimer);
    dismissTimer = null;
  }
}

function scheduleDismiss(ms: number) {
  lastDismissMs = ms;
  clearDismissTimer();
  if (ms <= 0 || isHovered) return;
  dismissTimer = window.setTimeout(() => {
    void hidePopup();
  }, ms);
}

async function hidePopup() {
  clearDismissTimer();
  await invoke("hide_popup");
}

function updateSourceBadge(source: CaptureSource) {
  sourceBadge.classList.remove("is-ocr", "is-selection");
  if (source === "ocr") {
    sourceBadge.textContent = "OCR";
    sourceBadge.classList.add("is-ocr");
  } else if (source === "selection") {
    sourceBadge.textContent = "SELECTED";
    sourceBadge.classList.add("is-selection");
  } else if (source === "ui_automation") {
    sourceBadge.textContent = "TEXT";
  } else {
    sourceBadge.textContent = "PREVIEW";
  }
}

function updateLangBadge(sourceLang: string, targetLang: string) {
  langBadge.textContent = `${sourceLang.toUpperCase()} → ${targetLang.toUpperCase()}`;
}

async function fitWindowToCard() {
  // IMPORTANT: Never use requestAnimationFrame here (WebView2 throttles rAF on unfocused
  // WS_EX_NOACTIVATE overlay windows, causing the popup to stay stuck on "Translating...").
  // Force synchronous layout instead.
  void card.offsetHeight;
  const rect = card.getBoundingClientRect();
  const width = 396;
  const height = Math.max(96, Math.min(540, Math.ceil(rect.height + 14)));
  try {
    await getCurrentWindow().setSize(new LogicalSize(width, height));
  } catch {
    // Ignore resize errors on platforms that constrain popup sizes
  }
}

async function handleCopy() {
  if (!latestTranslatedText) return;
  try {
    await navigator.clipboard.writeText(latestTranslatedText);
    copyBtn.textContent = "Copied!";
    window.setTimeout(() => {
      copyBtn.textContent = "Copy";
    }, 1200);
  } catch {
    copyBtn.textContent = "Failed";
    window.setTimeout(() => {
      copyBtn.textContent = "Copy";
    }, 1200);
  }
}

async function handleSnip() {
  clearDismissTimer();
  isHovered = false;
  await invoke("start_region_snip");
}

snipBtn.addEventListener("pointerdown", (e) => {
  e.preventDefault();
  e.stopPropagation();
  void handleSnip();
});

snipBtn.addEventListener("click", (e) => {
  e.preventDefault();
  e.stopPropagation();
  void handleSnip();
});

copyBtn.addEventListener("pointerdown", (e) => {
  e.preventDefault();
  e.stopPropagation();
  void handleCopy();
});

copyBtn.addEventListener("click", (e) => {
  e.preventDefault();
  e.stopPropagation();
  void handleCopy();
});

closeBtn.addEventListener("pointerdown", (e) => {
  e.preventDefault();
  e.stopPropagation();
  void hidePopup();
});

closeBtn.addEventListener("click", (e) => {
  e.preventDefault();
  e.stopPropagation();
  void hidePopup();
});

window.addEventListener("keydown", (e) => {
  if (e.key === "Escape") {
    void hidePopup();
  }
});

card.addEventListener("mouseenter", () => {
  isHovered = true;
  clearDismissTimer();
  void invoke("set_popup_hovered", { hovered: true });
});

card.addEventListener("mouseleave", () => {
  isHovered = false;
  void invoke("set_popup_hovered", { hovered: false });
  if (lastDismissMs > 0) {
    scheduleDismiss(Math.min(lastDismissMs, 2500));
  }
});

async function initListeners() {
  await listen<AppSettings>("settings-changed", ({ payload }) => {
    applyTheme(payload.theme);
  });

  await listen<LoadingPayload>("translation-loading", ({ payload }) => {
    clearDismissTimer();
    updateSourceBadge(payload.source);
    updateLangBadge(payload.source_lang, payload.target_lang);
    latestTranslatedText = "";
    copyBtn.textContent = "Copy";
    copyBtn.disabled = true;

    loadingText.textContent = payload.preview_text
      ? `Translating "${payload.preview_text}"...`
      : "Translating...";

    loadingState.classList.remove("hidden");
    errorState.classList.add("hidden");
    resultState.classList.add("hidden");
    void fitWindowToCard();
  });

  await listen<TranslationPayload>("translation-result", ({ payload }) => {
    updateSourceBadge(payload.source);
    updateLangBadge(payload.source_lang, payload.target_lang);
    loadingState.classList.add("hidden");
    errorState.classList.add("hidden");
    resultState.classList.remove("hidden");

    const targetDir = isRtlLang(payload.target_lang) ? "rtl" : "ltr";
    const sourceDir = isRtlLang(payload.source_lang) ? "rtl" : "ltr";

    const hasWord = Boolean(payload.word_ar);
    const hasSentence = Boolean(payload.sentence_ar);

    if (hasWord) {
      wordTranslated.dir = targetDir;
      wordTranslated.lang = payload.target_lang;
      wordTranslated.textContent = payload.word_ar ?? "";
      wordOriginal.dir = sourceDir;
      wordOriginal.textContent = payload.word_en ?? "";
      wordBlock.classList.remove("hidden");
    } else {
      wordBlock.classList.add("hidden");
    }

    if (hasSentence) {
      sentenceTranslated.dir = targetDir;
      sentenceTranslated.lang = payload.target_lang;
      sentenceTranslated.textContent = payload.sentence_ar ?? "";
      sentenceOriginal.dir = sourceDir;
      sentenceOriginal.textContent = payload.sentence_en ?? "";
      sentenceBlock.classList.remove("hidden");
    } else {
      sentenceBlock.classList.add("hidden");
    }

    if (hasWord && hasSentence) {
      divider.classList.remove("hidden");
      latestTranslatedText = `${payload.word_ar}\n${payload.sentence_ar}`;
    } else {
      divider.classList.add("hidden");
      latestTranslatedText = payload.word_ar ?? payload.sentence_ar ?? "";
    }

    copyBtn.disabled = !latestTranslatedText;
    copyBtn.textContent = "Copy";

    void fitWindowToCard();
    scheduleDismiss(payload.auto_dismiss_ms);
  });

  await listen<ErrorPayload>("translation-error", ({ payload }) => {
    loadingState.classList.add("hidden");
    resultState.classList.add("hidden");
    errorState.classList.remove("hidden");
    errorState.textContent = payload.message;
    latestTranslatedText = "";
    copyBtn.disabled = true;

    void fitWindowToCard();
    scheduleDismiss(payload.auto_dismiss_ms > 0 ? Math.min(payload.auto_dismiss_ms, 3500) : 0);
  });

  await listen("translation-hidden", () => {
    isHovered = false;
    clearDismissTimer();
  });

  try {
    const initial = await invoke<AppSettings>("get_settings");
    applyTheme(initial.theme);
    updateLangBadge(initial.source_lang, initial.target_lang);
  } catch {
    // Keep system default theme
  }
}

void initListeners();
