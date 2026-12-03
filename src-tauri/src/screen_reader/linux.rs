use super::{CaptureResult, CursorState, ScreenReader, VirtualScreen};
use crate::config::{CaptureScope, ModifierKey, SnipHotkey};

/// Lightweight Linux development stub.
/// On Linux, UI and translation flows can be tested via the Settings window's Test Sandbox,
/// while full screen capture (Selection + UI Automation + Windows OCR) runs natively on Windows.
pub struct LinuxDevScreenReader;

impl LinuxDevScreenReader {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenReader for LinuxDevScreenReader {
    fn cursor_state(&self, _modifier: ModifierKey, _snip_hotkey: SnipHotkey) -> Option<CursorState> {
        None
    }

    fn capture_selected_text(&mut self) -> Option<CaptureResult> {
        None
    }

    fn capture_at(
        &mut self,
        _x: i32,
        _y: i32,
        _source_lang: &str,
        _scope: CaptureScope,
    ) -> Option<CaptureResult> {
        None
    }
}

pub fn virtual_screen_bounds() -> VirtualScreen {
    VirtualScreen {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
    }
}

pub fn capture_region_ocr(
    _x: i32,
    _y: i32,
    _width: i32,
    _height: i32,
    _source_lang: &str,
) -> Result<String, String> {
    Err("Region OCR runs natively on Windows (use Test Sandbox on Linux)".to_string())
}
