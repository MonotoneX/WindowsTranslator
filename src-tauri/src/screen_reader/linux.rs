use super::{CaptureResult, CursorState, ScreenReader};
use crate::config::ModifierKey;

/// Lightweight Linux development stub.
/// On Linux, UI and translation flows can be tested via the Settings window's Test Sandbox,
/// while full screen capture (UI Automation + Windows OCR) runs natively on Windows.
pub struct LinuxDevScreenReader;

impl LinuxDevScreenReader {
    pub fn new() -> Self {
        Self
    }
}

impl ScreenReader for LinuxDevScreenReader {
    fn cursor_state(&self, _modifier: ModifierKey) -> Option<CursorState> {
        None
    }

    fn capture_at(&mut self, _x: i32, _y: i32) -> Option<CaptureResult> {
        None
    }
}
