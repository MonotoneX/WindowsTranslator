export type TriggerMode = "modifier" | "auto" | "both";
export type ModifierKey = "alt" | "ctrl" | "shift" | "win";
export type LookupGranularity = "word" | "sentence" | "both";
export type CaptureSource = "ui_automation" | "ocr" | "mock";

export interface AppSettings {
  enabled: boolean;
  trigger_mode: TriggerMode;
  modifier_key: ModifierKey;
  pause_delay_ms: number;
  granularity: LookupGranularity;
  auto_dismiss_ms: number;
}

export interface TranslationPayload {
  word_en: string | null;
  word_ar: string | null;
  sentence_en: string | null;
  sentence_ar: string | null;
  source: CaptureSource;
  granularity: LookupGranularity;
  auto_dismiss_ms: number;
}

export interface LoadingPayload {
  source: CaptureSource;
  preview_text: string;
}

export interface ErrorPayload {
  message: string;
  auto_dismiss_ms: number;
}
