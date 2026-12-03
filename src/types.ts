export type TriggerMode = "modifier" | "auto" | "both";
export type ModifierKey = "alt" | "ctrl" | "shift" | "win";
export type LookupGranularity = "word" | "sentence" | "both";
export type CaptureScope = "line" | "paragraph";
export type CaptureSource = "selection" | "ui_automation" | "ocr" | "mock";
export type SnipHotkey = "ctrl_shift_t" | "ctrl_shift_x" | "alt_shift_t" | "alt_s";
export type ThemeMode = "system" | "light" | "dark";

export interface AppSettings {
  enabled: boolean;
  trigger_mode: TriggerMode;
  modifier_key: ModifierKey;
  pause_delay_ms: number;
  granularity: LookupGranularity;
  capture_scope: CaptureScope;
  auto_dismiss_enabled: boolean;
  auto_dismiss_ms: number;
  show_capture_highlight: boolean;
  show_touch_bubble: boolean;
  touch_bubble_size: number;
  touch_bubble_opacity: number;
  auto_translate_selection: boolean;
  launch_at_startup: boolean;
  check_updates_on_startup: boolean;
  source_lang: string;
  target_lang: string;
  snip_hotkey: SnipHotkey;
  theme: ThemeMode;
}

export interface UpdateInfo {
  available: boolean;
  current_version: string;
  version: string | null;
  body: string | null;
}

export interface TranslationPayload {
  word_en: string | null;
  word_ar: string | null;
  sentence_en: string | null;
  sentence_ar: string | null;
  source: CaptureSource;
  granularity: LookupGranularity;
  source_lang: string;
  target_lang: string;
  auto_dismiss_ms: number;
}

export interface LoadingPayload {
  source: CaptureSource;
  source_lang: string;
  target_lang: string;
  preview_text: string;
}

export interface ErrorPayload {
  message: string;
  auto_dismiss_ms: number;
}

const RTL_LANGS = new Set(["ar", "he", "fa", "ur", "yi", "ps", "sd", "ug"]);

export function isRtlLang(code: string): boolean {
  const base = code.trim().toLowerCase().split("-")[0];
  return RTL_LANGS.has(base);
}

export function applyTheme(theme: ThemeMode) {
  document.documentElement.dataset.theme = theme;
}
