import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow, LogicalSize } from "@tauri-apps/api/window";
import type { CaptureSource, ErrorPayload, LoadingPayload, TranslationPayload } from "./types";

const card = document.getElementById("card") as HTMLDivElement;
const sourceBadge = document.getElementById("source-badge") as HTMLSpanElement;
const copyBtn = document.getElementById("copy-btn") as HTMLButtonElement;
const closeBtn = document.getElementById("close-btn") as HTMLButtonElement;

const loadingState = document.getElementById("loading-state") as HTMLDivElement;
const loadingText = document.getElementById("loading-text") as HTMLSpanElement;
const errorState = document.getElementById("error-state") as HTMLDivElement;
const resultState = document.getElementById("result-state") as HTMLDivElement;

const wordBlock = document.getElementById("word-block") as HTMLDivElement;
const wordAr = document.getElementById("word-ar") as HTMLDivElement;
const wordEn = document.getElementById("word-en") as HTMLDivElement;
const divider = document.getElementById("divider") as HTMLDivElement;
const sentenceBlock = document.getElementById("sentence-block") as HTMLDivElement;
const sentenceAr = document.getElementById("sentence-ar") as HTMLDivElement;
const sentenceEn = document.getElementById("sentence-en") as HTMLDivElement;

let dismissTimer: number | null = null;
let isHovered = false;
let latestArabicText = "";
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
  if (isHovered) return;
  dismissTimer = window.setTimeout(() => {
    void hidePopup();
  }, ms);
}

async function hidePopup() {
  clearDismissTimer();
  await invoke("hide_popup");
}

function updateSourceBadge(source: CaptureSource) {
  if (source === "ocr") {
    sourceBadge.textContent = "OCR";
    sourceBadge.classList.add("is-ocr");
  } else if (source === "ui_automation") {
    sourceBadge.textContent = "TEXT";
    sourceBadge.classList.remove("is-ocr");
  } else {
    sourceBadge.textContent = "PREVIEW";
    sourceBadge.classList.remove("is-ocr");
  }
}

async function fitWindowToCard() {
  await new Promise((r) => requestAnimationFrame(r));
  const rect = card.getBoundingClientRect();
  const width = 376;
  const height = Math.max(96, Math.min(460, Math.ceil(rect.height + 14)));
  try {
    await getCurrentWindow().setSize(new LogicalSize(width, height));
  } catch {
    // Ignore resize errors on platforms that constrain popup sizes
  }
}

async function handleCopy() {
  if (!latestArabicText) return;
  try {
    await navigator.clipboard.writeText(latestArabicText);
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
  scheduleDismiss(Math.min(lastDismissMs, 2500));
});

async function initListeners() {
  await listen<LoadingPayload>("translation-loading", ({ payload }) => {
    clearDismissTimer();
    updateSourceBadge(payload.source);
    latestArabicText = "";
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
    loadingState.classList.add("hidden");
    errorState.classList.add("hidden");
    resultState.classList.remove("hidden");

    const hasWord = Boolean(payload.word_ar);
    const hasSentence = Boolean(payload.sentence_ar);

    if (hasWord) {
      wordAr.textContent = payload.word_ar ?? "";
      wordEn.textContent = payload.word_en ?? "";
      wordBlock.classList.remove("hidden");
    } else {
      wordBlock.classList.add("hidden");
    }

    if (hasSentence) {
      sentenceAr.textContent = payload.sentence_ar ?? "";
      sentenceEn.textContent = payload.sentence_en ?? "";
      sentenceBlock.classList.remove("hidden");
    } else {
      sentenceBlock.classList.add("hidden");
    }

    if (hasWord && hasSentence) {
      divider.classList.remove("hidden");
      latestArabicText = `${payload.word_ar}\n${payload.sentence_ar}`;
    } else {
      divider.classList.add("hidden");
      latestArabicText = payload.word_ar ?? payload.sentence_ar ?? "";
    }

    copyBtn.disabled = !latestArabicText;
    copyBtn.textContent = "Copy";

    void fitWindowToCard();
    scheduleDismiss(payload.auto_dismiss_ms);
  });

  await listen<ErrorPayload>("translation-error", ({ payload }) => {
    loadingState.classList.add("hidden");
    resultState.classList.add("hidden");
    errorState.classList.remove("hidden");
    errorState.textContent = payload.message;
    latestArabicText = "";
    copyBtn.disabled = true;

    void fitWindowToCard();
    scheduleDismiss(Math.min(payload.auto_dismiss_ms, 3500));
  });
  await listen("translation-hidden", () => {
    isHovered = false;
    clearDismissTimer();
  });
}

void initListeners();
