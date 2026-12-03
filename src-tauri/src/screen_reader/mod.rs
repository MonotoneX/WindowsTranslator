use crate::config::{CaptureScope, ModifierKey, SnipHotkey};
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
pub struct ScreenSnapshot {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub bgra: Vec<u8>,
    pub jpeg: Vec<u8>,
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
    /// 3) Fallback to OCR on a crop around the cursor
    fn capture_at(
        &mut self,
        x: i32,
        y: i32,
        source_lang: &str,
        scope: CaptureScope,
    ) -> Option<CaptureResult>;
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

pub fn capture_point_now(
    x: i32,
    y: i32,
    source_lang: &str,
    scope: CaptureScope,
) -> Option<CaptureResult> {
    let mut reader = create_screen_reader();
    reader.capture_at(x, y, source_lang, scope)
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

pub fn capture_virtual_screen_snapshot() -> Option<ScreenSnapshot> {
    #[cfg(target_os = "windows")]
    {
        windows::capture_virtual_screen_snapshot()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

pub fn ocr_from_snapshot_region(
    snapshot: &ScreenSnapshot,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source_lang: &str,
) -> Result<String, String> {
    let (crop_w, crop_h, crop_bgra) = crop_bgra_region(snapshot, x, y, width, height)?;
    #[cfg(target_os = "windows")]
    {
        windows::ocr_from_bgra(&crop_bgra, crop_w, crop_h, source_lang)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (crop_w, crop_h, crop_bgra, source_lang);
        Err("Region OCR runs natively on Windows (use Test Sandbox on Linux)".to_string())
    }
}

pub fn crop_bgra_region(
    snapshot: &ScreenSnapshot,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(i32, i32, Vec<u8>), String> {
    let left = (x - snapshot.x).clamp(0, (snapshot.width - 1).max(0));
    let top = (y - snapshot.y).clamp(0, (snapshot.height - 1).max(0));
    let right = (x + width - snapshot.x).clamp(left, snapshot.width);
    let bottom = (y + height - snapshot.y).clamp(top, snapshot.height);
    let w = right - left;
    let h = bottom - top;

    if w < 10 || h < 10 {
        return Err("Selected region is too small".to_string());
    }

    let stride = (snapshot.width as usize) * 4;
    let row_bytes = (w as usize) * 4;
    let mut out = Vec::with_capacity(row_bytes * (h as usize));
    for row in top..bottom {
        let start = (row as usize) * stride + (left as usize) * 4;
        let end = start + row_bytes;
        if end > snapshot.bgra.len() {
            return Err("Snapshot bounds out of range".to_string());
        }
        out.extend_from_slice(&snapshot.bgra[start..end]);
    }
    Ok((w, h, out))
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn encode_bgra_to_jpeg(bgra: &[u8], width: i32, height: i32) -> Option<Vec<u8>> {
    if width <= 0 || height <= 0 {
        return None;
    }
    let pixel_count = (width as usize).checked_mul(height as usize)?;
    if bgra.len() < pixel_count * 4 {
        return None;
    }
    let mut rgb = Vec::with_capacity(pixel_count * 3);
    for px in bgra[..pixel_count * 4].chunks_exact(4) {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    let mut out = Vec::with_capacity(pixel_count / 8);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
    encoder
        .encode(&rgb, width as u32, height as u32, image::ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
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

#[derive(Debug, Clone)]
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub struct OcrLineBox {
    pub text: String,
    pub bounds: CaptureBounds,
}

/// Groups adjacent OCR lines around `anchor_idx` that belong to the same visual paragraph
/// (checking vertical line spacing, horizontal overlap to avoid merging columns, and similar font height).
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub fn cluster_ocr_paragraph(lines: &[OcrLineBox], anchor_idx: usize) -> (String, CaptureBounds) {
    let anchor = &lines[anchor_idx];
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by_key(|&i| (lines[i].bounds.y, lines[i].bounds.x));

    let pos = order
        .iter()
        .position(|&i| i == anchor_idx)
        .unwrap_or(0);

    let mut chosen = vec![anchor_idx];

    // Expand upward
    let mut ref_bounds = anchor.bounds;
    for &idx in order[..pos].iter().rev() {
        let cand = lines[idx].bounds;
        if lines_belong_to_same_paragraph(cand, ref_bounds) {
            chosen.push(idx);
            ref_bounds = cand;
        } else if ref_bounds.y - (cand.y + cand.height) > ref_bounds.height.max(12) * 2 {
            break;
        }
    }

    // Expand downward
    let mut ref_bounds = anchor.bounds;
    for &idx in &order[pos + 1..] {
        let cand = lines[idx].bounds;
        if lines_belong_to_same_paragraph(ref_bounds, cand) {
            chosen.push(idx);
            ref_bounds = cand;
        } else if cand.y - (ref_bounds.y + ref_bounds.height) > ref_bounds.height.max(12) * 2 {
            break;
        }
    }

    chosen.sort_by_key(|&i| (lines[i].bounds.y, lines[i].bounds.x));

    let mut text_parts = Vec::with_capacity(chosen.len());
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    for idx in chosen {
        let line = &lines[idx];
        let trimmed = line.text.trim();
        if !trimmed.is_empty() {
            text_parts.push(trimmed);
        }
        min_x = min_x.min(line.bounds.x);
        min_y = min_y.min(line.bounds.y);
        max_x = max_x.max(line.bounds.x + line.bounds.width);
        max_y = max_y.max(line.bounds.y + line.bounds.height);
    }

    let union = if min_x < max_x && min_y < max_y {
        CaptureBounds {
            x: min_x,
            y: min_y,
            width: (max_x - min_x).max(1),
            height: (max_y - min_y).max(1),
        }
    } else {
        anchor.bounds
    };

    (text_parts.join(" "), union)
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn lines_belong_to_same_paragraph(upper: CaptureBounds, lower: CaptureBounds) -> bool {
    let h_u = upper.height.max(8) as f32;
    let h_l = lower.height.max(8) as f32;
    let max_h = h_u.max(h_l);
    let min_h = h_u.min(h_l);

    // Font height ratio check (avoid merging headings or footnotes into body text)
    if max_h / min_h > 1.65 {
        return false;
    }

    // Vertical gap check (allow slight overlap or normal line spacing up to ~1.15x line height)
    let gap = (lower.y - (upper.y + upper.height)) as f32;
    if gap < -max_h * 0.5 || gap > max_h * 1.15 {
        return false;
    }

    // Horizontal overlap check (avoid merging side-by-side columns)
    let u_right = upper.x + upper.width;
    let l_right = lower.x + lower.width;
    let indent_slack = (max_h * 2.5) as i32;
    let overlap_left = upper.x.max(lower.x);
    let overlap_right = u_right.min(l_right);
    if overlap_right + indent_slack < overlap_left {
        return false;
    }

    true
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

    #[test]
    fn crops_snapshot_bgra_accurately() {
        let mut bgra = vec![0u8; 40 * 40 * 4];
        // Mark pixel (15, 20) in a 40x40 image starting at (100, 200)
        let idx = (20 * 40 + 15) * 4;
        bgra[idx..idx + 4].copy_from_slice(&[10, 20, 30, 255]);
        let snap = ScreenSnapshot {
            x: 100,
            y: 200,
            width: 40,
            height: 40,
            bgra,
            jpeg: Vec::new(),
        };
        let (w, h, cropped) = crop_bgra_region(&snap, 110, 215, 12, 12).expect("valid crop");
        assert_eq!((w, h), (12, 12));
        // Local pixel (5, 5) in the crop corresponds to (15, 20) in snapshot
        let cidx = (5 * 12 + 5) * 4;
        assert_eq!(&cropped[cidx..cidx + 4], &[10, 20, 30, 255]);
    }

    #[test]
    fn clusters_same_paragraph_lines_and_stops_at_breaks_or_columns() {
        let lines = vec![
            OcrLineBox {
                text: "First line of paragraph.".into(),
                bounds: CaptureBounds { x: 100, y: 100, width: 300, height: 20 },
            },
            OcrLineBox {
                text: "Second line right below.".into(),
                bounds: CaptureBounds { x: 100, y: 126, width: 290, height: 20 },
            },
            OcrLineBox {
                text: "Third line ends it.".into(),
                bounds: CaptureBounds { x: 100, y: 152, width: 210, height: 20 },
            },
            // Large vertical gap -> separate paragraph
            OcrLineBox {
                text: "Next paragraph far below.".into(),
                bounds: CaptureBounds { x: 100, y: 220, width: 280, height: 20 },
            },
            // Separate right-hand column
            OcrLineBox {
                text: "Sidebar text".into(),
                bounds: CaptureBounds { x: 560, y: 126, width: 140, height: 20 },
            },
        ];

        let (para, bounds) = cluster_ocr_paragraph(&lines, 1);
        assert_eq!(
            para,
            "First line of paragraph. Second line right below. Third line ends it."
        );
        assert_eq!(bounds.x, 100);
        assert_eq!(bounds.y, 100);
        assert_eq!(bounds.width, 300);
        assert_eq!(bounds.height, 72);
    }
}
