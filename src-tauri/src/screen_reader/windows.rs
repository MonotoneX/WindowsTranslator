use super::{clean_sentence, clean_word, CaptureResult, CaptureSource, CursorState, ScreenReader};
use crate::config::ModifierKey;
use std::ffi::c_void;
use std::ptr::null_mut;

use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
    ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, SRCCOPY,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationTextPattern, IUIAutomationValuePattern,
    TextUnit_Line, TextUnit_Sentence, TextUnit_Word, UIA_ButtonControlTypeId,
    UIA_DataItemControlTypeId, UIA_DocumentControlTypeId, UIA_EditControlTypeId,
    UIA_HyperlinkControlTypeId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
    UIA_TabItemControlTypeId, UIA_TextControlTypeId, UIA_TextPatternId, UIA_TreeItemControlTypeId,
    UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

const OCR_CAPTURE_WIDTH: i32 = 560;
const OCR_CAPTURE_HEIGHT: i32 = 180;

pub struct WindowsScreenReader {
    uia: Option<IUIAutomation>,
    ocr_engine: Option<OcrEngine>,
    initialized: bool,
}

impl WindowsScreenReader {
    pub fn new() -> Self {
        Self {
            uia: None,
            ocr_engine: None,
            initialized: false,
        }
    }

    /// Lazily initialize COM, UI Automation, and Windows OCR on the worker thread.
    fn ensure_initialized(&mut self) {
        if self.initialized {
            return;
        }
        self.initialized = true;

        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            if let Ok(automation) = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) {
                self.uia = Some(automation);
            }
        }

        self.ocr_engine = create_ocr_engine();
    }

    fn try_ui_automation(&self, x: i32, y: i32) -> Option<(Option<String>, Option<String>)> {
        let uia = self.uia.as_ref()?;
        let pt = POINT { x, y };

        let element = unsafe { uia.ElementFromPoint(pt).ok()? };

        // 1. Best case: TextPattern (browsers, editors, Office, PDFs, Notepad)
        if let Ok(text_pattern) =
            unsafe { element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
        {
            if let Ok(range) = unsafe { text_pattern.RangeFromPoint(pt) } {
                let word = unsafe {
                    range.Clone().ok().and_then(|r| {
                        r.ExpandToEnclosingUnit(TextUnit_Word).ok()?;
                        let bstr = r.GetText(128).ok()?;
                        clean_word(&bstr.to_string())
                    })
                };

                let sentence = unsafe {
                    range
                        .Clone()
                        .ok()
                        .and_then(|r| {
                            r.ExpandToEnclosingUnit(TextUnit_Sentence).ok()?;
                            let bstr = r.GetText(360).ok()?;
                            clean_sentence(&bstr.to_string())
                        })
                        .or_else(|| {
                            range.Clone().ok().and_then(|r| {
                                r.ExpandToEnclosingUnit(TextUnit_Line).ok()?;
                                let bstr = r.GetText(360).ok()?;
                                clean_sentence(&bstr.to_string())
                            })
                        })
                };

                if word.is_some() || sentence.is_some() {
                    return Some((word, sentence));
                }
            }
        }

        // 2. Fallback for native UI labels, buttons, links, inputs (avoid capturing large containers/images/videos)
        let control_type = unsafe { element.CurrentControlType().ok()? };
        let is_text_like = matches!(
            control_type,
            UIA_TextControlTypeId
                | UIA_EditControlTypeId
                | UIA_DocumentControlTypeId
                | UIA_HyperlinkControlTypeId
                | UIA_ButtonControlTypeId
                | UIA_MenuItemControlTypeId
                | UIA_ListItemControlTypeId
                | UIA_TabItemControlTypeId
                | UIA_TreeItemControlTypeId
                | UIA_DataItemControlTypeId
        );

        if !is_text_like {
            return None;
        }

        // Reject huge containers so hovering over an image or video inside a document falls through to OCR
        if let Ok(rect) = unsafe { element.CurrentBoundingRectangle() } {
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width <= 0 || height <= 0 || (width > 1200 && height > 240) {
                return None;
            }
        }

        let raw_text = unsafe {
            element
                .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()
                .and_then(|vp| vp.CurrentValue().ok())
                .map(|b| b.to_string())
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    element
                        .CurrentName()
                        .ok()
                        .map(|b| b.to_string())
                        .filter(|s| !s.trim().is_empty())
                })
        }?;

        let sentence = clean_sentence(&raw_text)?;
        let word = sentence
            .split_whitespace()
            .next()
            .and_then(clean_word);

        Some((word, Some(sentence)))
    }

    fn try_ocr(&self, x: i32, y: i32) -> Option<(Option<String>, Option<String>)> {
        let engine = self.ocr_engine.as_ref()?;

        let (vx, vy, vw, vh) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };

        if vw <= 0 || vh <= 0 {
            return None;
        }

        let left = (x - OCR_CAPTURE_WIDTH / 2).clamp(vx, (vx + vw - 1).max(vx));
        let top = (y - OCR_CAPTURE_HEIGHT / 2).clamp(vy, (vy + vh - 1).max(vy));
        let right = (left + OCR_CAPTURE_WIDTH).min(vx + vw);
        let bottom = (top + OCR_CAPTURE_HEIGHT).min(vy + vh);
        let width = right - left;
        let height = bottom - top;

        if width < 16 || height < 16 {
            return None;
        }

        let pixels = capture_screen_bgra(left, top, width, height)?;
        let bitmap = bgra_to_software_bitmap(&pixels, width, height)?;
        let ocr_result = engine.RecognizeAsync(&bitmap).ok()?.get().ok()?;

        let local_x = (x - left) as f32;
        let local_y = (y - top) as f32;

        let lines = ocr_result.Lines().ok()?;
        let mut best_match: Option<(f32, String, String)> = None;

        for line in lines {
            let line_text = match line.Text() {
                Ok(t) => t.to_string(),
                Err(_) => continue,
            };
            let words = match line.Words() {
                Ok(w) => w,
                Err(_) => continue,
            };

            for word in words {
                let rect = match word.BoundingRect() {
                    Ok(r) => r,
                    Err(_) => continue,
                };
                let word_text = match word.Text() {
                    Ok(t) => t.to_string(),
                    Err(_) => continue,
                };

                // Distance from cursor to the word's bounding rect (0.0 if directly inside)
                let dx = if local_x < rect.X {
                    rect.X - local_x
                } else if local_x > rect.X + rect.Width {
                    local_x - (rect.X + rect.Width)
                } else {
                    0.0
                };
                let dy = if local_y < rect.Y {
                    rect.Y - local_y
                } else if local_y > rect.Y + rect.Height {
                    local_y - (rect.Y + rect.Height)
                } else {
                    0.0
                };

                let dist = (dx * dx + dy * dy).sqrt();
                if dist <= 26.0 {
                    let is_better = match &best_match {
                        None => true,
                        Some((best_dist, _, _)) => dist < *best_dist,
                    };
                    if is_better {
                        best_match = Some((dist, word_text, line_text.clone()));
                    }
                }
            }
        }

        let (_, raw_word, raw_line) = best_match?;
        let word = clean_word(&raw_word);
        let sentence = clean_sentence(&raw_line);
        if word.is_none() && sentence.is_none() {
            return None;
        }
        Some((word, sentence))
    }
}

impl ScreenReader for WindowsScreenReader {
    fn cursor_state(&self, modifier: ModifierKey) -> Option<CursorState> {
        let mut pt = POINT::default();
        unsafe {
            GetCursorPos(&mut pt).ok()?;
        }
        let modifier_pressed = is_modifier_pressed(modifier);
        Some(CursorState {
            x: pt.x,
            y: pt.y,
            modifier_pressed,
        })
    }

    fn capture_at(&mut self, x: i32, y: i32) -> Option<CaptureResult> {
        self.ensure_initialized();

        if let Some((word, sentence)) = self.try_ui_automation(x, y) {
            return Some(CaptureResult {
                word,
                sentence,
                source: CaptureSource::UiAutomation,
                cursor_x: x,
                cursor_y: y,
            });
        }

        if let Some((word, sentence)) = self.try_ocr(x, y) {
            return Some(CaptureResult {
                word,
                sentence,
                source: CaptureSource::Ocr,
                cursor_x: x,
                cursor_y: y,
            });
        }

        None
    }
}

fn is_modifier_pressed(modifier: ModifierKey) -> bool {
    unsafe {
        match modifier {
            ModifierKey::Alt => (GetAsyncKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0,
            ModifierKey::Ctrl => (GetAsyncKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0,
            ModifierKey::Shift => (GetAsyncKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0,
            ModifierKey::Win => {
                ((GetAsyncKeyState(VK_LWIN.0 as i32) as u16 & 0x8000) != 0)
                    || ((GetAsyncKeyState(VK_RWIN.0 as i32) as u16 & 0x8000) != 0)
            }
        }
    }
}

fn create_ocr_engine() -> Option<OcrEngine> {
    if let Ok(lang) = Language::CreateLanguage(&HSTRING::from("en-US")) {
        if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
            return Some(engine);
        }
    }
    OcrEngine::TryCreateFromUserProfileLanguages().ok()
}

fn capture_screen_bgra(x: i32, y: i32, width: i32, height: i32) -> Option<Vec<u8>> {
    unsafe {
        let screen_dc = GetDC(HWND(null_mut()));
        if screen_dc.is_invalid() {
            return None;
        }
        let mem_dc = CreateCompatibleDC(screen_dc);
        if mem_dc.is_invalid() {
            ReleaseDC(HWND(null_mut()), screen_dc);
            return None;
        }
        let bitmap = CreateCompatibleBitmap(screen_dc, width, height);
        if bitmap.is_invalid() {
            let _ = DeleteDC(mem_dc);
            ReleaseDC(HWND(null_mut()), screen_dc);
            return None;
        }

        let old_obj = SelectObject(mem_dc, bitmap);
        let blt_ok = BitBlt(mem_dc, 0, 0, width, height, screen_dc, x, y, SRCCOPY).is_ok();

        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let dib_ok = if blt_ok {
            GetDIBits(
                mem_dc,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            ) != 0
        } else {
            false
        };

        SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(bitmap);
        let _ = DeleteDC(mem_dc);
        ReleaseDC(HWND(null_mut()), screen_dc);

        if dib_ok {
            Some(pixels)
        } else {
            None
        }
    }
}

fn bgra_to_software_bitmap(pixels: &[u8], width: i32, height: i32) -> Option<SoftwareBitmap> {
    let writer = DataWriter::new().ok()?;
    writer.WriteBytes(pixels).ok()?;
    let buffer = writer.DetachBuffer().ok()?;
    SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, width, height).ok()
}
