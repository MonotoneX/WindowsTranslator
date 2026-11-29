use crate::config::ModifierKey;
use serde::{Deserialize, Serialize};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(not(target_os = "windows"))]
mod linux;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureSource {
    UiAutomation,
    Ocr,
    Mock,
}

#[derive(Debug, Clone, Copy)]
pub struct CursorState {
    pub x: i32,
    pub y: i32,
    pub modifier_pressed: bool,
}

#[derive(Debug, Clone)]
pub struct CaptureResult {
    pub word: Option<String>,
    pub sentence: Option<String>,
    pub source: CaptureSource,
    pub cursor_x: i32,
    pub cursor_y: i32,
}

pub trait ScreenReader: Send {
    /// Returns current cursor coordinates and whether the requested modifier key is held.
    fn cursor_state(&self, modifier: ModifierKey) -> Option<CursorState>;

    /// Reads text at the given screen coordinates:
    /// 1) Direct selectable text via UI Automation (fast, exact)
    /// 2) Fallback to OCR on a small crop around the cursor (images, videos, games)
    fn capture_at(&mut self, x: i32, y: i32) -> Option<CaptureResult>;
}

pub fn create_screen_reader() -> Box<dyn ScreenReader> {
    #[cfg(target_os = "windows")]
    {
        Box::new(windows::WindowsScreenReader::new())
    }
    #[cfg(not(target_os = "windows"))]
    {
        Box::new(linux::LinuxDevScreenReader::new())
    }
}

/// Helper to clean a single extracted word (strip leading/trailing punctuation).
pub fn clean_word(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-');
    if trimmed.is_empty() || !trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Helper to clean an extracted line/sentence.
pub fn clean_sentence(raw: &str) -> Option<String> {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() || !trimmed.chars().any(|c| c.is_ascii_alphabetic()) {
        None
    } else {
        Some(trimmed.chars().take(360).collect())
    }
}
