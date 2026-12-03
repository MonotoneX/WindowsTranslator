use super::{
    clean_sentence, clean_word, cluster_ocr_paragraph, encode_bgra_to_jpeg, CaptureBounds,
    CaptureResult, CaptureSource, CursorState, OcrLineBox, ScreenReader, ScreenSnapshot,
    VirtualScreen,
};
use crate::config::{CaptureScope, ModifierKey, SnipHotkey};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicIsize, Ordering};

use windows::core::{HSTRING, VARIANT};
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
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTextPattern,
    IUIAutomationTextRange, IUIAutomationValuePattern, TextUnit_Line, TextUnit_Paragraph,
    TextUnit_Word, TreeScope_Subtree, UIA_ButtonControlTypeId, UIA_DataItemControlTypeId,
    UIA_DocumentControlTypeId, UIA_EditControlTypeId, UIA_HyperlinkControlTypeId,
    UIA_IsTextPatternAvailablePropertyId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId,
    UIA_TabItemControlTypeId, UIA_TextControlTypeId, UIA_TextPatternId, UIA_TreeItemControlTypeId,
    UIA_ValuePatternId,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_CONTROL, VK_ESCAPE, VK_LBUTTON, VK_LWIN, VK_MENU, VK_RBUTTON, VK_RWIN,
    VK_S, VK_SHIFT, VK_T, VK_X,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowThreadProcessId,
    SetForegroundWindow, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN,
};

const OCR_LINE_CAPTURE_WIDTH: i32 = 560;
const OCR_LINE_CAPTURE_HEIGHT: i32 = 180;
const OCR_PARAGRAPH_CAPTURE_WIDTH: i32 = 760;
const OCR_PARAGRAPH_CAPTURE_HEIGHT: i32 = 460;

static LAST_EXTERNAL_HWND: AtomicIsize = AtomicIsize::new(0);

fn record_external_foreground() {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid != 0 && pid != std::process::id() {
            LAST_EXTERNAL_HWND.store(fg.0 as isize, Ordering::Relaxed);
        }
    }
}

pub fn restore_external_focus() {
    let raw = LAST_EXTERNAL_HWND.load(Ordering::Relaxed);
    if raw != 0 {
        unsafe {
            let fg = GetForegroundWindow();
            let mut pid: u32 = 0;
            if !fg.0.is_null() {
                GetWindowThreadProcessId(fg, Some(&mut pid));
            }
            // Only restore if our own process accidentally took focus
            if pid == std::process::id() {
                let _ = SetForegroundWindow(HWND(raw as *mut c_void));
            }
        }
    }
}

pub struct WindowsScreenReader {
    uia: Option<IUIAutomation>,
    ocr_engine: Option<OcrEngine>,
    ocr_lang: String,
    initialized: bool,
}

impl WindowsScreenReader {
    pub fn new() -> Self {
        Self {
            uia: None,
            ocr_engine: None,
            ocr_lang: String::new(),
            initialized: false,
        }
    }

    /// Lazily initialize COM, UI Automation, and Windows OCR on the worker thread.
    fn ensure_initialized(&mut self, source_lang: &str) {
        if !self.initialized {
            self.initialized = true;
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                if let Ok(automation) = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
                {
                    self.uia = Some(automation);
                }
            }
        }

        if self.ocr_engine.is_none() || self.ocr_lang != source_lang {
            self.ocr_engine = create_ocr_engine(source_lang);
            self.ocr_lang = source_lang.to_string();
        }
    }

    /// Checks whether the user currently has text selected in the focused element,
    /// the last external foreground window, or the element under the cursor.
    fn try_selected_text(&self, pt: Option<(i32, i32)>) -> Option<(String, Option<CaptureBounds>)> {
        let uia = self.uia.as_ref()?;
        let self_pid = std::process::id() as i32;

        // 1. Currently focused element (skip if it belongs to WindowsTranslator itself)
        if let Ok(focused) = unsafe { uia.GetFocusedElement() } {
            let is_self = unsafe { focused.CurrentProcessId().ok() } == Some(self_pid);
            if !is_self {
                if let Some(found) = extract_selection_from_element(&focused) {
                    return Some(found);
                }
            }
        }

        // 2. Last external foreground window (handles taps on the floating touch button cleanly)
        let last_hwnd = LAST_EXTERNAL_HWND.load(Ordering::Relaxed);
        if last_hwnd != 0 {
            if let Ok(ext_root) = unsafe { uia.ElementFromHandle(HWND(last_hwnd as *mut c_void)) } {
                if let Some(found) = extract_selection_from_element(&ext_root) {
                    return Some(found);
                }
                if let Some(found) = find_selection_in_subtree(uia, &ext_root) {
                    return Some(found);
                }
            }
        }

        // 3. Element under cursor point (if provided)
        if let Some((x, y)) = pt {
            if let Ok(at_pt) = unsafe { uia.ElementFromPoint(POINT { x, y }) } {
                let is_self = unsafe { at_pt.CurrentProcessId().ok() } == Some(self_pid);
                if !is_self {
                    if let Some(found) = extract_selection_from_element(&at_pt) {
                        return Some(found);
                    }
                }
            }
        }

        None
    }

    fn try_ui_automation(
        &self,
        x: i32,
        y: i32,
        scope: CaptureScope,
    ) -> Option<(Option<String>, Option<String>, Option<CaptureBounds>)> {
        let uia = self.uia.as_ref()?;
        let pt = POINT { x, y };

        let element = unsafe { uia.ElementFromPoint(pt).ok()? };

        // 1. Best case: TextPattern (browsers, editors, Office, PDFs, Notepad)
        if let Ok(text_pattern) =
            unsafe { element.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) }
        {
            if let Ok(range) = unsafe { text_pattern.RangeFromPoint(pt) } {
                let mut word_bounds = None;
                let word = unsafe {
                    range.Clone().ok().and_then(|r| {
                        r.ExpandToEnclosingUnit(TextUnit_Word).ok()?;
                        word_bounds = get_range_bounds(&r);
                        let bstr = r.GetText(128).ok()?;
                        clean_word(&bstr.to_string())
                    })
                };

                let mut block_bounds = None;
                let sentence = unsafe {
                    let expanded = if scope == CaptureScope::Paragraph {
                        range.Clone().ok().and_then(|r| {
                            r.ExpandToEnclosingUnit(TextUnit_Paragraph).ok()?;
                            let b = get_range_bounds(&r);
                            let bstr = r.GetText(1500).ok()?;
                            let text = clean_sentence(&bstr.to_string())?;
                            block_bounds = b;
                            Some(text)
                        })
                    } else {
                        None
                    };

                    expanded.or_else(|| {
                        range.Clone().ok().and_then(|r| {
                            r.ExpandToEnclosingUnit(TextUnit_Line).ok()?;
                            block_bounds = get_range_bounds(&r);
                            let bstr = r.GetText(360).ok()?;
                            clean_sentence(&bstr.to_string())
                        })
                    })
                };

                if word.is_some() || sentence.is_some() {
                    let bounds = block_bounds.or(word_bounds);
                    return Some((word, sentence, bounds));
                }
            }
        }

        // 2. Fallback for native UI labels, buttons, links, inputs (avoid capturing large containers/images/videos)
        let control_type = unsafe { element.CurrentControlType().ok()? };
        #[allow(non_upper_case_globals)]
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

        let elem_bounds = unsafe { element.CurrentBoundingRectangle().ok() }.and_then(|rect| {
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            if width <= 0 || height <= 0 {
                None
            } else {
                Some(CaptureBounds {
                    x: rect.left,
                    y: rect.top,
                    width,
                    height,
                })
            }
        });

        // Reject huge containers so hovering over an image or video inside a document falls through to OCR
        if let Some(b) = elem_bounds {
            if b.width > 1200 && b.height > 240 {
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
        let word = sentence.split_whitespace().next().and_then(clean_word);

        Some((word, Some(sentence), elem_bounds))
    }

    fn try_ocr(
        &self,
        x: i32,
        y: i32,
        scope: CaptureScope,
    ) -> Option<(Option<String>, Option<String>, Option<CaptureBounds>)> {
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

        let (cap_w, cap_h) = match scope {
            CaptureScope::Line => (OCR_LINE_CAPTURE_WIDTH, OCR_LINE_CAPTURE_HEIGHT),
            CaptureScope::Paragraph => (OCR_PARAGRAPH_CAPTURE_WIDTH, OCR_PARAGRAPH_CAPTURE_HEIGHT),
        };

        let left = (x - cap_w / 2).clamp(vx, (vx + vw - 1).max(vx));
        let top = (y - cap_h / 2).clamp(vy, (vy + vh - 1).max(vy));
        let right = (left + cap_w).min(vx + vw);
        let bottom = (top + cap_h).min(vy + vh);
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
        let mut all_lines: Vec<OcrLineBox> = Vec::new();
        let mut best_match: Option<(f32, String, usize)> = None;

        for line in lines {
            let line_text = match line.Text() {
                Ok(t) => t.to_string(),
                Err(_) => continue,
            };
            let words = match line.Words() {
                Ok(w) => w,
                Err(_) => continue,
            };

            let mut min_x = f32::MAX;
            let mut min_y = f32::MAX;
            let mut max_x = f32::MIN;
            let mut max_y = f32::MIN;
            let mut word_entries = Vec::new();

            for word in words {
                let rect = match word.BoundingRect() {
                    Ok(r) => r,
                    Err(_) => continue,
                };
                let word_text = match word.Text() {
                    Ok(t) => t.to_string(),
                    Err(_) => continue,
                };
                min_x = min_x.min(rect.X);
                min_y = min_y.min(rect.Y);
                max_x = max_x.max(rect.X + rect.Width);
                max_y = max_y.max(rect.Y + rect.Height);
                word_entries.push((rect, word_text));
            }

            if !(min_x < max_x && min_y < max_y) {
                continue;
            }

            let line_bounds = CaptureBounds {
                x: left + min_x.floor() as i32,
                y: top + min_y.floor() as i32,
                width: (max_x - min_x).ceil().max(1.0) as i32,
                height: (max_y - min_y).ceil().max(1.0) as i32,
            };
            let line_idx = all_lines.len();
            all_lines.push(OcrLineBox {
                text: line_text,
                bounds: line_bounds,
            });

            for (rect, word_text) in word_entries {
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
                        best_match = Some((dist, word_text, line_idx));
                    }
                }
            }
        }

        let (_, raw_word, anchor_idx) = best_match?;
        let word = clean_word(&raw_word);

        let (raw_block, bounds) = match scope {
            CaptureScope::Line => {
                let anchor = &all_lines[anchor_idx];
                (anchor.text.clone(), anchor.bounds)
            }
            CaptureScope::Paragraph => cluster_ocr_paragraph(&all_lines, anchor_idx),
        };

        let sentence = clean_sentence(&raw_block);
        if word.is_none() && sentence.is_none() {
            return None;
        }
        Some((word, sentence, Some(bounds)))
    }
}

impl ScreenReader for WindowsScreenReader {
    fn cursor_state(&self, modifier: ModifierKey, snip_hotkey: SnipHotkey) -> Option<CursorState> {
        record_external_foreground();
        let mut pt = POINT::default();
        unsafe {
            GetCursorPos(&mut pt).ok()?;
        }
        let modifier_pressed = is_modifier_pressed(modifier);
        let mouse_button_down = unsafe {
            ((GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0)
                || ((GetAsyncKeyState(VK_RBUTTON.0 as i32) as u16 & 0x8000) != 0)
        };
        let escape_pressed =
            unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 };
        let snip_hotkey_pressed = is_snip_hotkey_pressed(snip_hotkey);

        Some(CursorState {
            x: pt.x,
            y: pt.y,
            modifier_pressed,
            mouse_button_down,
            escape_pressed,
            snip_hotkey_pressed,
        })
    }

    fn capture_selected_text(&mut self) -> Option<CaptureResult> {
        self.ensure_initialized("en");
        let (selected, bounds) = self.try_selected_text(None)?;
        let (cx, cy) = bounds
            .map(|b| (b.x + b.width, b.y + b.height))
            .unwrap_or_else(|| {
                let mut pt = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut pt);
                }
                (pt.x, pt.y)
            });

        Some(CaptureResult {
            word: None,
            sentence: Some(selected),
            source: CaptureSource::Selection,
            cursor_x: cx,
            cursor_y: cy,
            bounds,
        })
    }

    fn capture_at(
        &mut self,
        x: i32,
        y: i32,
        source_lang: &str,
        scope: CaptureScope,
    ) -> Option<CaptureResult> {
        self.ensure_initialized(source_lang);

        // 1. Selected text takes priority over cursor position
        if let Some((selected, bounds)) = self.try_selected_text(Some((x, y))) {
            return Some(CaptureResult {
                word: None,
                sentence: Some(selected),
                source: CaptureSource::Selection,
                cursor_x: x,
                cursor_y: y,
                bounds,
            });
        }

        // 2. Direct selectable text under cursor via UI Automation
        if let Some((word, sentence, bounds)) = self.try_ui_automation(x, y, scope) {
            return Some(CaptureResult {
                word,
                sentence,
                source: CaptureSource::UiAutomation,
                cursor_x: x,
                cursor_y: y,
                bounds,
            });
        }

        // 3. Fallback to Windows OCR around cursor
        if let Some((word, sentence, bounds)) = self.try_ocr(x, y, scope) {
            return Some(CaptureResult {
                word,
                sentence,
                source: CaptureSource::Ocr,
                cursor_x: x,
                cursor_y: y,
                bounds,
            });
        }

        None
    }
}

fn find_selection_in_subtree(
    uia: &IUIAutomation,
    root: &IUIAutomationElement,
) -> Option<(String, Option<CaptureBounds>)> {
    let cond = unsafe {
        uia.CreatePropertyCondition(UIA_IsTextPatternAvailablePropertyId, &VARIANT::from(true))
            .ok()?
    };
    let elements = unsafe { root.FindAll(TreeScope_Subtree, &cond).ok()? };
    let count = unsafe { elements.Length().ok()? }.min(24);
    for i in 0..count {
        if let Ok(elem) = unsafe { elements.GetElement(i) } {
            if let Some(found) = extract_selection_from_element(&elem) {
                return Some(found);
            }
        }
    }
    None
}

fn extract_selection_from_element(
    element: &IUIAutomationElement,
) -> Option<(String, Option<CaptureBounds>)> {
    let text_pattern = unsafe {
        element
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .ok()?
    };
    let ranges = unsafe { text_pattern.GetSelection().ok()? };
    let count = unsafe { ranges.Length().ok()? };
    if count <= 0 {
        return None;
    }

    let mut parts = Vec::new();
    let mut union_bounds: Option<CaptureBounds> = None;

    for i in 0..count {
        let Ok(range) = (unsafe { ranges.GetElement(i) }) else {
            continue;
        };
        let Ok(bstr) = (unsafe { range.GetText(1500) }) else {
            continue;
        };
        let text = bstr.to_string();
        if !text.trim().is_empty() {
            parts.push(text);
            if let Some(b) = unsafe { get_range_bounds(&range) } {
                union_bounds = Some(match union_bounds {
                    None => b,
                    Some(prev) => merge_bounds(prev, b),
                });
            }
        }
    }

    if parts.is_empty() {
        return None;
    }
    let cleaned = clean_sentence(&parts.join(" "))?;
    Some((cleaned, union_bounds))
}

unsafe fn get_range_bounds(range: &IUIAutomationTextRange) -> Option<CaptureBounds> {
    let psa = range.GetBoundingRectangles().ok()?;
    if psa.is_null() {
        return None;
    }

    let mut result = None;
    if let (Ok(lbound), Ok(ubound)) = (SafeArrayGetLBound(psa, 1), SafeArrayGetUBound(psa, 1)) {
        let count = (ubound - lbound + 1) as usize;
        if count >= 4 && count % 4 == 0 {
            let mut data_ptr: *mut c_void = null_mut();
            if SafeArrayAccessData(psa, &mut data_ptr).is_ok() && !data_ptr.is_null() {
                let slice = std::slice::from_raw_parts(data_ptr as *const f64, count);
                let mut min_x = f64::MAX;
                let mut min_y = f64::MAX;
                let mut max_x = f64::MIN;
                let mut max_y = f64::MIN;

                for chunk in slice.chunks_exact(4) {
                    let (left, top, width, height) = (chunk[0], chunk[1], chunk[2], chunk[3]);
                    if width > 0.0 && height > 0.0 {
                        min_x = min_x.min(left);
                        min_y = min_y.min(top);
                        max_x = max_x.max(left + width);
                        max_y = max_y.max(top + height);
                    }
                }

                let _ = SafeArrayUnaccessData(psa);

                if min_x < max_x && min_y < max_y {
                    result = Some(CaptureBounds {
                        x: min_x.floor() as i32,
                        y: min_y.floor() as i32,
                        width: (max_x - min_x).ceil().max(1.0) as i32,
                        height: (max_y - min_y).ceil().max(1.0) as i32,
                    });
                }
            }
        }
    }

    let _ = SafeArrayDestroy(psa);
    result
}

fn merge_bounds(a: CaptureBounds, b: CaptureBounds) -> CaptureBounds {
    let min_x = a.x.min(b.x);
    let min_y = a.y.min(b.y);
    let max_x = (a.x + a.width).max(b.x + b.width);
    let max_y = (a.y + a.height).max(b.y + b.height);
    CaptureBounds {
        x: min_x,
        y: min_y,
        width: (max_x - min_x).max(1),
        height: (max_y - min_y).max(1),
    }
}

fn is_key_down(vk: i32) -> bool {
    unsafe { (GetAsyncKeyState(vk) as u16 & 0x8000) != 0 }
}

fn is_modifier_pressed(modifier: ModifierKey) -> bool {
    match modifier {
        ModifierKey::Alt => is_key_down(VK_MENU.0 as i32),
        ModifierKey::Ctrl => is_key_down(VK_CONTROL.0 as i32),
        ModifierKey::Shift => is_key_down(VK_SHIFT.0 as i32),
        ModifierKey::Win => is_key_down(VK_LWIN.0 as i32) || is_key_down(VK_RWIN.0 as i32),
    }
}

fn is_snip_hotkey_pressed(hotkey: SnipHotkey) -> bool {
    match hotkey {
        SnipHotkey::CtrlShiftT => {
            is_key_down(VK_CONTROL.0 as i32)
                && is_key_down(VK_SHIFT.0 as i32)
                && is_key_down(VK_T.0 as i32)
        }
        SnipHotkey::CtrlShiftX => {
            is_key_down(VK_CONTROL.0 as i32)
                && is_key_down(VK_SHIFT.0 as i32)
                && is_key_down(VK_X.0 as i32)
        }
        SnipHotkey::AltShiftT => {
            is_key_down(VK_MENU.0 as i32)
                && is_key_down(VK_SHIFT.0 as i32)
                && is_key_down(VK_T.0 as i32)
        }
        SnipHotkey::AltS => is_key_down(VK_MENU.0 as i32) && is_key_down(VK_S.0 as i32),
    }
}

pub fn virtual_screen_bounds() -> VirtualScreen {
    unsafe {
        VirtualScreen {
            x: GetSystemMetrics(SM_XVIRTUALSCREEN),
            y: GetSystemMetrics(SM_YVIRTUALSCREEN),
            width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
            height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
        }
    }
}

pub fn capture_virtual_screen_snapshot() -> Option<ScreenSnapshot> {
    let bounds = virtual_screen_bounds();
    if bounds.width < 16 || bounds.height < 16 {
        return None;
    }
    let bgra = capture_screen_bgra(bounds.x, bounds.y, bounds.width, bounds.height)?;
    let jpeg = encode_bgra_to_jpeg(&bgra, bounds.width, bounds.height)?;
    Some(ScreenSnapshot {
        x: bounds.x,
        y: bounds.y,
        width: bounds.width,
        height: bounds.height,
        bgra,
        jpeg,
    })
}

pub fn ocr_from_bgra(
    pixels: &[u8],
    width: i32,
    height: i32,
    source_lang: &str,
) -> Result<String, String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    if width < 10 || height < 10 {
        return Err("Selected region is too small".to_string());
    }

    let engine = create_ocr_engine(source_lang)
        .ok_or_else(|| "Windows OCR engine unavailable (install OCR language pack)".to_string())?;
    let bitmap = bgra_to_software_bitmap(pixels, width, height)
        .ok_or_else(|| "Failed to prepare image for Windows OCR".to_string())?;

    let result = engine
        .RecognizeAsync(&bitmap)
        .map_err(|e| format!("Windows OCR failed to start: {e}"))?
        .get()
        .map_err(|e| format!("Windows OCR failed: {e}"))?;

    let lines = result
        .Lines()
        .map_err(|e| format!("Failed to read OCR lines: {e}"))?;

    let mut collected = Vec::new();
    for line in lines {
        if let Ok(t) = line.Text() {
            let trimmed = t.to_string().trim().to_string();
            if !trimmed.is_empty() {
                collected.push(trimmed);
            }
        }
    }

    let joined = collected.join(" ");
    let cleaned = joined.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() || !cleaned.chars().any(|c| c.is_alphabetic()) {
        return Err("No readable text found in selected region".to_string());
    }

    Ok(cleaned.chars().take(1500).collect())
}

pub fn capture_region_ocr(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source_lang: &str,
) -> Result<String, String> {
    let bounds = virtual_screen_bounds();
    let left = x.clamp(bounds.x, bounds.x + bounds.width - 1);
    let top = y.clamp(bounds.y, bounds.y + bounds.height - 1);
    let right = (x + width).clamp(left + 1, bounds.x + bounds.width);
    let bottom = (y + height).clamp(top + 1, bounds.y + bounds.height);
    let w = right - left;
    let h = bottom - top;

    if w < 10 || h < 10 {
        return Err("Selected region is too small".to_string());
    }

    let pixels = capture_screen_bgra(left, top, w, h)
        .ok_or_else(|| "Failed to capture selected screen region".to_string())?;
    ocr_from_bgra(&pixels, w, h, source_lang)
}

fn create_ocr_engine(source_lang: &str) -> Option<OcrEngine> {
    if !source_lang.is_empty() && source_lang != "auto" {
        if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(source_lang)) {
            if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                return Some(engine);
            }
        }
    }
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
