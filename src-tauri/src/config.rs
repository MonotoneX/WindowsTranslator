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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TranslationProvider {
    Free,
    Deepl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnipHotkey {
    CtrlShiftT,
    CtrlShiftX,
    AltShiftT,
    AltS,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub enabled: bool,
    pub trigger_mode: TriggerMode,
    pub modifier_key: ModifierKey,
    pub pause_delay_ms: u64,
    pub granularity: LookupGranularity,
    pub auto_dismiss_ms: u64,
    pub translation_provider: TranslationProvider,
    pub deepl_api_key: String,
    pub snip_hotkey: SnipHotkey,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            trigger_mode: TriggerMode::Modifier,
            modifier_key: ModifierKey::Alt,
            pause_delay_ms: 450,
            granularity: LookupGranularity::Both,
            auto_dismiss_ms: 6000,
            translation_provider: TranslationProvider::Free,
            deepl_api_key: String::new(),
            snip_hotkey: SnipHotkey::CtrlShiftT,
        }
    }
}

impl AppSettings {
    pub fn sanitized(mut self) -> Self {
        self.pause_delay_ms = self.pause_delay_ms.clamp(150, 3000);
        self.auto_dismiss_ms = self.auto_dismiss_ms.clamp(1500, 30000);
        self.deepl_api_key = self.deepl_api_key.trim().to_string();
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
