use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    Modifier,
    Auto,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModifierKey {
    Alt,
    Ctrl,
    Shift,
    Win,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LookupGranularity {
    Word,
    Sentence,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureScope {
    Line,
    Paragraph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnipHotkey {
    CtrlShiftT,
    CtrlShiftX,
    AltShiftT,
    AltS,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub enabled: bool,
    pub trigger_mode: TriggerMode,
    pub modifier_key: ModifierKey,
    pub pause_delay_ms: u64,
    pub granularity: LookupGranularity,
    pub capture_scope: CaptureScope,
    pub auto_dismiss_enabled: bool,
    pub auto_dismiss_ms: u64,
    pub show_capture_highlight: bool,
    pub show_touch_bubble: bool,
    pub touch_bubble_size: u32,
    pub touch_bubble_opacity: u8,
    pub auto_translate_selection: bool,
    pub launch_at_startup: bool,
    pub check_updates_on_startup: bool,
    pub source_lang: String,
    pub target_lang: String,
    pub snip_hotkey: SnipHotkey,
    pub theme: ThemeMode,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            trigger_mode: TriggerMode::Modifier,
            modifier_key: ModifierKey::Alt,
            pause_delay_ms: 450,
            granularity: LookupGranularity::Both,
            capture_scope: CaptureScope::Paragraph,
            auto_dismiss_enabled: true,
            auto_dismiss_ms: 6000,
            show_capture_highlight: true,
            show_touch_bubble: false,
            touch_bubble_size: 52,
            touch_bubble_opacity: 90,
            auto_translate_selection: false,
            launch_at_startup: true,
            check_updates_on_startup: true,
            source_lang: "en".to_string(),
            target_lang: "ar".to_string(),
            snip_hotkey: SnipHotkey::CtrlShiftT,
            theme: ThemeMode::System,
        }
    }
}

impl AppSettings {
    pub fn effective_auto_dismiss_ms(&self) -> u64 {
        if self.auto_dismiss_enabled {
            self.auto_dismiss_ms
        } else {
            0
        }
    }

    pub fn sanitized(mut self) -> Self {
        self.pause_delay_ms = self.pause_delay_ms.clamp(150, 3000);
        self.auto_dismiss_ms = self.auto_dismiss_ms.clamp(1500, 30000);
        self.touch_bubble_size = self.touch_bubble_size.clamp(36, 84);
        self.touch_bubble_opacity = self.touch_bubble_opacity.clamp(25, 100);
        let src = self.source_lang.trim().to_lowercase();
        self.source_lang = if src.is_empty() { "en".to_string() } else { src };
        let dst = self.target_lang.trim().to_lowercase();
        self.target_lang = if dst.is_empty() || dst == "auto" {
            "ar".to_string()
        } else {
            dst
        };
        self
    }

    pub fn load_from(path: &PathBuf) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|raw| serde_json::from_str::<AppSettings>(&raw).ok())
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    pub fn save_to(&self, path: &PathBuf) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Failed to serialize settings: {e}"))?;
        fs::write(path, json).map_err(|e| format!("Failed to write settings: {e}"))
    }
}
