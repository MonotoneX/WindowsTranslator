use crate::config::{ModifierKey, SnipHotkey};
use serde::{Deserialize, Serialize};

#[cfg(target_os = "windows")]
mod windows;
#[cfg(not(target_os = "windows"))]
mod linux;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureSource {
    Selection,
    UiAutomation,
    Ocr,
    Mock,
}

#[derive(Debug, Clone, Copy)]
pub struct CursorState {
    pub x: i32,
    pub y: i32,
    pub modifier_pressed: bool,
    pub mouse_button_down: bool,
    pub escape_pressed: bool,
    pub snip_hotkey_pressed: bool,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct VirtualScreen {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct CaptureBounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone)]
pub struct CaptureResult {
    pub word: Option<String>,
    pub sentence: Option<String>,
    pub source: CaptureSource,
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub bounds: Option<CaptureBounds>,
}

pub trait ScreenReader {
    /// Returns current cursor coordinates and key/button states.
    fn cursor_state(&self, modifier: ModifierKey, snip_hotkey: SnipHotkey) -> Option<CursorState>;

    /// Reads currently selected text in the focused application (if any).
    fn capture_selected_text(&mut self) -> Option<CaptureResult>;

    /// Reads text for the current trigger:
    /// 1) Currently selected text in the focused app (independent of mouse position)
    /// 2) Direct selectable text under cursor via UI Automation
    /// 3) Fallback to OCR on a small crop around the cursor
    fn capture_at(&mut self, x: i32, y: i32, source_lang: &str) -> Option<CaptureResult>;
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

pub fn capture_selected_text_now() -> Option<CaptureResult> {
    let mut reader = create_screen_reader();
    reader.capture_selected_text()
}

pub fn capture_point_now(x: i32, y: i32, source_lang: &str) -> Option<CaptureResult> {
    let mut reader = create_screen_reader();
    reader.capture_at(x, y, source_lang)
}

pub fn restore_external_focus() {
    #[cfg(target_os = "windows")]
    {
        windows::restore_external_focus();
    }
}

pub fn virtual_screen_bounds() -> VirtualScreen {
    #[cfg(target_os = "windows")]
    {
        windows::virtual_screen_bounds()
    }
    #[cfg(not(target_os = "windows"))]
    {
        linux::virtual_screen_bounds()
    }
}

pub fn capture_region_ocr(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source_lang: &str,
) -> Result<String, String> {
    #[cfg(target_os = "windows")]
    {
        windows::capture_region_ocr(x, y, width, height, source_lang)
    }
    #[cfg(not(target_os = "windows"))]
    {
        linux::capture_region_ocr(x, y, width, height, source_lang)
    }
}

/// Helper to clean a single extracted word (strip leading/trailing punctuation).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn clean_word(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'' && c != '-');
    if trimmed.is_empty() || !trimmed.chars().any(|c| c.is_alphabetic()) {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Helper to clean an extracted line/sentence/selection.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn clean_sentence(raw: &str) -> Option<String> {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim();
    if trimmed.is_empty() || !trimmed.chars().any(|c| c.is_alphabetic()) {
        None
    } else {
        Some(trimmed.chars().take(1500).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_punctuation_around_words() {
        assert_eq!(clean_word("  \"resilient,\" "), Some("resilient".to_string()));
        assert_eq!(clean_word("don't!"), Some("don't".to_string()));
        assert_eq!(clean_word("مرحباً!"), Some("مرحباً".to_string()));
        assert_eq!(clean_word("12345"), None);
    }

    #[test]
    fn cleans_and_collapses_sentences() {
        assert_eq!(
            clean_sentence("  Hello   world!\nHow are you?  "),
            Some("Hello world! How are you?".to_string())
        );
        assert_eq!(clean_sentence("   ...  "), None);
    }
}
