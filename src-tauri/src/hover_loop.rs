use crate::config::{AppSettings, LookupGranularity, TriggerMode};
use crate::screen_reader::{
    capture_virtual_screen_snapshot, create_screen_reader, virtual_screen_bounds, CaptureBounds,
    CaptureSource, ScreenSnapshot,
};
use crate::translator::TranslatorService;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize};

const POLL_INTERVAL_MS: u64 = 40;
const DWELL_RADIUS_PX: i32 = 6;
const RETRIGGER_MOVE_PX: i32 = 14;
const MODIFIER_SETTLE_MS: u64 = 110;
const MIN_TRIGGER_INTERVAL_MS: u64 = 350;
const SELECTION_POLL_INTERVAL_MS: u64 = 200;
const SELECTION_SETTLE_MS: u64 = 260;

static HIGHLIGHT_GEN: AtomicU64 = AtomicU64::new(0);
static SNIP_SNAPSHOT: OnceLock<Mutex<Option<ScreenSnapshot>>> = OnceLock::new();

fn snip_snapshot_lock() -> &'static Mutex<Option<ScreenSnapshot>> {
    SNIP_SNAPSHOT.get_or_init(|| Mutex::new(None))
}

pub fn get_snip_backdrop_jpeg() -> Vec<u8> {
    snip_snapshot_lock()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|s| s.jpeg.clone()))
        .unwrap_or_default()
}

pub fn take_snip_snapshot() -> Option<ScreenSnapshot> {
    snip_snapshot_lock().lock().ok().and_then(|mut g| g.take())
}

pub fn clear_snip_snapshot() {
    if let Ok(mut g) = snip_snapshot_lock().lock() {
        *g = None;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TranslationPayload {
    pub word_en: Option<String>,
    pub word_ar: Option<String>,
    pub sentence_en: Option<String>,
    pub sentence_ar: Option<String>,
    pub source: CaptureSource,
    pub granularity: LookupGranularity,
    pub source_lang: String,
    pub target_lang: String,
    pub auto_dismiss_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoadingPayload {
    pub source: CaptureSource,
    pub source_lang: String,
    pub target_lang: String,
    pub preview_text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorPayload {
    pub message: String,
    pub auto_dismiss_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct SnipStartPayload {
    pub origin_x: i32,
    pub origin_y: i32,
    pub has_snapshot: bool,
}

#[derive(Debug, Clone, Serialize)]
struct HighlightFlashPayload {
    source: CaptureSource,
}

pub fn open_snip_overlay(app: &AppHandle, popup_hovered: &AtomicBool) {
    hide_popup_window(app, popup_hovered);
    let Some(snip) = app.get_webview_window("snip") else {
        return;
    };

    // Freeze-frame capture the desktop BEFORE showing the fullscreen snip window so hardware
    // video overlays (e.g. YouTube in Chrome/Edge) stay visible and never blank out from DWM occlusion.
    let snapshot = capture_virtual_screen_snapshot();
    let has_snapshot = snapshot.is_some();
    let bounds = snapshot
        .as_ref()
        .map(|s| crate::screen_reader::VirtualScreen {
            x: s.x,
            y: s.y,
            width: s.width,
            height: s.height,
        })
        .unwrap_or_else(virtual_screen_bounds);

    if let Ok(mut g) = snip_snapshot_lock().lock() {
        *g = snapshot;
    }

    let _ = snip.set_position(PhysicalPosition::new(bounds.x, bounds.y));
    let _ = snip.set_size(PhysicalSize::new(bounds.width as u32, bounds.height as u32));
    let _ = snip.show();
    let _ = snip.set_focus();
    let _ = app.emit(
        "snip-start",
        SnipStartPayload {
            origin_x: bounds.x,
            origin_y: bounds.y,
            has_snapshot,
        },
    );
}

pub fn hide_snip_overlay(app: &AppHandle) {
    if let Some(snip) = app.get_webview_window("snip") {
        let _ = snip.hide();
    }
}

fn is_snip_visible(app: &AppHandle) -> bool {
    app.get_webview_window("snip")
        .and_then(|w| w.is_visible().ok())
        .unwrap_or(false)
}

pub fn flash_capture_highlight(app: &AppHandle, bounds: CaptureBounds, source: CaptureSource) {
    let Some(win) = app.get_webview_window("highlight") else {
        return;
    };

    let pad = 4;
    let x = bounds.x - pad;
    let y = bounds.y - pad;
    let w = (bounds.width + pad * 2).max(16);
    let h = (bounds.height + pad * 2).max(16);

    let _ = win.set_position(PhysicalPosition::new(x, y));
    let _ = win.set_size(PhysicalSize::new(w as u32, h as u32));

    #[cfg(target_os = "windows")]
    {
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                use windows::Win32::Foundation::HWND;
                use windows::Win32::UI::WindowsAndMessaging::{
                    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_SHOWWINDOW,
                };
                let _ = SetWindowPos(
                    HWND(hwnd.0),
                    HWND_TOPMOST,
                    x,
                    y,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = win.show();
    }

    let _ = app.emit("highlight-flash", HighlightFlashPayload { source });

    let gen = HIGHLIGHT_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        if HIGHLIGHT_GEN.load(Ordering::Relaxed) == gen {
            hide_highlight_window(&app_clone);
        }
    });
}

pub fn hide_highlight_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("highlight") {
        #[cfg(target_os = "windows")]
        {
            if let Ok(hwnd) = win.hwnd() {
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                    let _ = ShowWindow(HWND(hwnd.0), SW_HIDE);
                }
                return;
            }
        }
        let _ = win.hide();
    }
}

pub fn spawn_hover_loop(
    app: AppHandle,
    settings: Arc<RwLock<AppSettings>>,
    translator: Arc<TranslatorService>,
    popup_hovered: Arc<AtomicBool>,
) {
    thread::spawn(move || {
        let mut reader = create_screen_reader();

        let mut anchor: Option<(i32, i32)> = None;
        let mut dwell_since = Instant::now();
        let mut last_triggered_pos: Option<(i32, i32)> = None;
        let mut last_triggered_at = Instant::now() - Duration::from_secs(10);
        let mut prev_modifier_pressed = false;
        let mut prev_mouse_down = false;
        let mut prev_escape_down = false;
        let mut prev_snip_hotkey = false;
        let mut modifier_triggered_this_press = false;

        let mut last_selection_poll = Instant::now();
        let mut pending_selection: Option<(String, Instant)> = None;
        let mut last_auto_selection: Option<String> = None;

        loop {
            thread::sleep(Duration::from_millis(POLL_INTERVAL_MS));

            let cfg = match settings.read() {
                Ok(guard) => guard.clone(),
                Err(_) => continue,
            };

            let Some(cursor) = reader.cursor_state(cfg.modifier_key, cfg.snip_hotkey) else {
                // On Linux dev stub, cursor_state returns None; sleep longer to stay completely idle.
                thread::sleep(Duration::from_millis(250));
                continue;
            };

            let mouse_just_pressed = cursor.mouse_button_down && !prev_mouse_down;
            prev_mouse_down = cursor.mouse_button_down;

            let escape_just_pressed = cursor.escape_pressed && !prev_escape_down;
            prev_escape_down = cursor.escape_pressed;

            let snip_just_pressed = cursor.snip_hotkey_pressed && !prev_snip_hotkey;
            prev_snip_hotkey = cursor.snip_hotkey_pressed;

            if is_snip_visible(&app) {
                if escape_just_pressed {
                    clear_snip_snapshot();
                    hide_snip_overlay(&app);
                }
                anchor = None;
                prev_modifier_pressed = cursor.modifier_pressed;
                continue;
            }

            if snip_just_pressed {
                open_snip_overlay(&app, &popup_hovered);
                anchor = None;
                prev_modifier_pressed = cursor.modifier_pressed;
                continue;
            }

            let popup_visible = is_popup_visible(&app);
            let inside_popup = popup_visible && is_point_inside_window(&app, "popup", cursor.x, cursor.y);
            let inside_touch = is_point_inside_window(&app, "touch", cursor.x, cursor.y);

            // Always allow dismissing a visible popup via Escape or clicking/tapping outside it
            if popup_visible
                && (escape_just_pressed || (mouse_just_pressed && !inside_popup && !inside_touch))
            {
                hide_popup_window(&app, &popup_hovered);
                anchor = None;
                continue;
            }

            if !cfg.enabled || popup_hovered.load(Ordering::Relaxed) || inside_popup || inside_touch {
                anchor = None;
                prev_modifier_pressed = cursor.modifier_pressed;
                continue;
            }

            // Touch-friendly Auto-Translate on Text Selection (fires once finger/mouse lifts and selection settles)
            if cfg.auto_translate_selection
                && !cursor.mouse_button_down
                && last_selection_poll.elapsed().as_millis() >= SELECTION_POLL_INTERVAL_MS as u128
            {
                last_selection_poll = Instant::now();
                if let Some(sel_capture) = reader.capture_selected_text() {
                    if let Some(sel_text) = sel_capture.sentence.clone() {
                        if last_auto_selection.as_deref() != Some(sel_text.as_str()) {
                            let ready = match &pending_selection {
                                Some((prev, since)) if prev == &sel_text => {
                                    since.elapsed().as_millis() >= SELECTION_SETTLE_MS as u128
                                }
                                _ => {
                                    pending_selection = Some((sel_text.clone(), Instant::now()));
                                    false
                                }
                            };
                            if ready {
                                last_auto_selection = Some(sel_text.clone());
                                pending_selection = None;
                                last_triggered_at = Instant::now();

                                if cfg.show_capture_highlight {
                                    if let Some(bounds) = sel_capture.bounds {
                                        flash_capture_highlight(&app, bounds, CaptureSource::Selection);
                                    }
                                }

                                let (popup_x, popup_y) = sel_capture
                                    .bounds
                                    .map(|b| (b.x + b.width, b.y + b.height))
                                    .unwrap_or((sel_capture.cursor_x, sel_capture.cursor_y));

                                let app_clone = app.clone();
                                let translator_clone = translator.clone();
                                let source_lang = cfg.source_lang.clone();
                                let target_lang = cfg.target_lang.clone();
                                let auto_dismiss_ms = cfg.effective_auto_dismiss_ms();

                                show_popup_near(&app_clone, popup_x, popup_y);
                                let _ = app_clone.emit(
                                    "translation-loading",
                                    LoadingPayload {
                                        source: CaptureSource::Selection,
                                        source_lang: source_lang.clone(),
                                        target_lang: target_lang.clone(),
                                        preview_text: sel_text.clone(),
                                    },
                                );

                                tauri::async_runtime::spawn(async move {
                                    translate_and_emit(
                                        &app_clone,
                                        &translator_clone,
                                        None,
                                        Some(sel_text),
                                        CaptureSource::Selection,
                                        LookupGranularity::Sentence,
                                        &source_lang,
                                        &target_lang,
                                        auto_dismiss_ms,
                                    )
                                    .await;
                                });
                                continue;
                            }
                        }
                    }
                } else {
                    pending_selection = None;
                    last_auto_selection = None;
                }
            }

            if !cursor.modifier_pressed {
                modifier_triggered_this_press = false;
            }

            // Track cursor stability (dwell)
            let moved_from_anchor = match anchor {
                Some((ax, ay)) => distance_px(ax, ay, cursor.x, cursor.y) > DWELL_RADIUS_PX,
                None => true,
            };

            if moved_from_anchor {
                anchor = Some((cursor.x, cursor.y));
                dwell_since = Instant::now();
            }

            let moved_from_last_trigger = match last_triggered_pos {
                Some((tx, ty)) => distance_px(tx, ty, cursor.x, cursor.y) > RETRIGGER_MOVE_PX,
                None => true,
            };

            let dwell_ms = dwell_since.elapsed().as_millis() as u64;

            let modifier_just_pressed = cursor.modifier_pressed && !prev_modifier_pressed;
            prev_modifier_pressed = cursor.modifier_pressed;

            let modifier_trigger = matches!(cfg.trigger_mode, TriggerMode::Modifier | TriggerMode::Both)
                && cursor.modifier_pressed
                && (modifier_just_pressed
                    || (dwell_ms >= MODIFIER_SETTLE_MS
                        && (moved_from_last_trigger || !modifier_triggered_this_press)));

            let auto_trigger = matches!(cfg.trigger_mode, TriggerMode::Auto | TriggerMode::Both)
                && dwell_ms >= cfg.pause_delay_ms
                && moved_from_last_trigger;

            if !(modifier_trigger || auto_trigger) {
                continue;
            }

            if last_triggered_at.elapsed().as_millis() < MIN_TRIGGER_INTERVAL_MS as u128 {
                continue;
            }

            last_triggered_pos = Some((cursor.x, cursor.y));
            last_triggered_at = Instant::now();
            if modifier_trigger {
                modifier_triggered_this_press = true;
            }

            // Capture text: 1) Selected text, 2) UI Automation under cursor, 3) Windows OCR fallback
            let Some(capture) =
                reader.capture_at(cursor.x, cursor.y, &cfg.source_lang, cfg.capture_scope)
            else {
                continue;
            };

            let effective_granularity = if capture.source == CaptureSource::Selection {
                LookupGranularity::Sentence
            } else {
                cfg.granularity
            };

            let (want_word, want_sentence) = select_targets(
                capture.word.clone(),
                capture.sentence.clone(),
                effective_granularity,
            );

            if want_word.is_none() && want_sentence.is_none() {
                continue;
            }

            if cfg.show_capture_highlight {
                if let Some(bounds) = capture.bounds {
                    flash_capture_highlight(&app, bounds, capture.source);
                }
            }

            let preview_text = want_word
                .clone()
                .or_else(|| want_sentence.clone())
                .unwrap_or_default();

            let app_clone = app.clone();
            let translator_clone = translator.clone();
            let auto_dismiss_ms = cfg.effective_auto_dismiss_ms();
            let source_lang = cfg.source_lang.clone();
            let target_lang = cfg.target_lang.clone();
            let source = capture.source;

            // For selected text, anchor near the selection's bottom-right if available
            let (popup_x, popup_y) = if source == CaptureSource::Selection {
                capture
                    .bounds
                    .map(|b| (b.x + b.width, b.y + b.height))
                    .unwrap_or((capture.cursor_x, capture.cursor_y))
            } else {
                (capture.cursor_x, capture.cursor_y)
            };

            show_popup_near(&app_clone, popup_x, popup_y);
            let _ = app_clone.emit(
                "translation-loading",
                LoadingPayload {
                    source,
                    source_lang: source_lang.clone(),
                    target_lang: target_lang.clone(),
                    preview_text,
                },
            );

            tauri::async_runtime::spawn(async move {
                translate_and_emit(
                    &app_clone,
                    &translator_clone,
                    want_word,
                    want_sentence,
                    source,
                    effective_granularity,
                    &source_lang,
                    &target_lang,
                    auto_dismiss_ms,
                )
                .await;
            });
        }
    });
}

pub fn select_targets(
    word: Option<String>,
    sentence: Option<String>,
    granularity: LookupGranularity,
) -> (Option<String>, Option<String>) {
    match granularity {
        LookupGranularity::Word => {
            if word.is_some() {
                (word, None)
            } else {
                (None, sentence)
            }
        }
        LookupGranularity::Sentence => {
            if sentence.is_some() {
                (None, sentence)
            } else {
                (word, None)
            }
        }
        LookupGranularity::Both => {
            let same = match (&word, &sentence) {
                (Some(w), Some(s)) => w.eq_ignore_ascii_case(s),
                _ => false,
            };
            if same {
                (word, None)
            } else {
                (word, sentence)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn translate_and_emit(
    app: &AppHandle,
    translator: &TranslatorService,
    word_en: Option<String>,
    sentence_en: Option<String>,
    source: CaptureSource,
    granularity: LookupGranularity,
    source_lang: &str,
    target_lang: &str,
    auto_dismiss_ms: u64,
) {
    let word_fut = async {
        match &word_en {
            Some(w) => Some(translator.translate(w, source_lang, target_lang).await),
            None => None,
        }
    };
    let sentence_fut = async {
        match &sentence_en {
            Some(s) => Some(translator.translate(s, source_lang, target_lang).await),
            None => None,
        }
    };

    let (word_res, sentence_res) = tokio::join!(word_fut, sentence_fut);

    let mut word_ar = None;
    let mut sentence_ar = None;
    let mut first_error = None;

    if let Some(res) = word_res {
        match res {
            Ok(out) => word_ar = Some(out),
            Err(e) => first_error = Some(e),
        }
    }
    if let Some(res) = sentence_res {
        match res {
            Ok(out) => sentence_ar = Some(out),
            Err(e) => {
                if first_error.is_none() {
                    first_error = Some(e);
                }
            }
        }
    }

    if word_ar.is_none() && sentence_ar.is_none() {
        let _ = app.emit(
            "translation-error",
            ErrorPayload {
                message: first_error.unwrap_or_else(|| "Translation failed".to_string()),
                auto_dismiss_ms,
            },
        );
        nudge_popup_repaint(app);
        return;
    }

    let _ = app.emit(
        "translation-result",
        TranslationPayload {
            word_en,
            word_ar,
            sentence_en,
            sentence_ar,
            source,
            granularity,
            source_lang: source_lang.to_string(),
            target_lang: target_lang.to_string(),
            auto_dismiss_ms,
        },
    );
    nudge_popup_repaint(app);
}

fn nudge_popup_repaint(app: &AppHandle) {
    #[cfg(target_os = "windows")]
    {
        if let Some(popup) = app.get_webview_window("popup") {
            if let Ok(hwnd) = popup.hwnd() {
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
                    let h = HWND(hwnd.0);
                    let _ = InvalidateRect(h, None, false);
                    let _ = UpdateWindow(h);
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = app;
    }
}

pub fn show_popup_near(app: &AppHandle, cursor_x: i32, cursor_y: i32) {
    let Some(popup) = app.get_webview_window("popup") else {
        return;
    };

    let mut target_x = cursor_x + 18;
    let mut target_y = cursor_y + 22;

    if let Ok(Some(monitor)) = popup.current_monitor() {
        let mon_pos = monitor.position();
        let mon_size = monitor.size();
        let pop_size = popup
            .outer_size()
            .unwrap_or(tauri::PhysicalSize::new(380, 180));

        let max_x = mon_pos.x + mon_size.width as i32 - pop_size.width as i32 - 12;
        let max_y = mon_pos.y + mon_size.height as i32 - pop_size.height as i32 - 12;

        if target_x > max_x {
            target_x = (cursor_x - pop_size.width as i32 - 14).max(mon_pos.x + 8);
        }
        if target_y > max_y {
            target_y = (cursor_y - pop_size.height as i32 - 14).max(mon_pos.y + 8);
        }
    }

    let _ = popup.set_position(PhysicalPosition::new(target_x, target_y));

    #[cfg(target_os = "windows")]
    {
        if let Ok(hwnd) = popup.hwnd() {
            unsafe {
                use windows::Win32::Foundation::HWND;
                use windows::Win32::UI::WindowsAndMessaging::{
                    SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW,
                };
                let _ = SetWindowPos(
                    HWND(hwnd.0),
                    HWND_TOPMOST,
                    target_x,
                    target_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            nudge_popup_repaint(app);
            return;
        }
    }

    let _ = popup.show();
}

pub fn hide_popup_window(app: &AppHandle, popup_hovered: &AtomicBool) {
    popup_hovered.store(false, Ordering::Relaxed);
    hide_highlight_window(app);
    if let Some(popup) = app.get_webview_window("popup") {
        #[cfg(target_os = "windows")]
        {
            // Hide at the Win32 HWND level without calling `popup.hide()`, so WebView2 keeps
            // `ICoreWebView2Controller::IsVisible = true` and never throttles/freezes JS & rendering
            // when the popup is later shown via `SWP_NOACTIVATE | SWP_SHOWWINDOW`.
            if let Ok(hwnd) = popup.hwnd() {
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                    let _ = ShowWindow(HWND(hwnd.0), SW_HIDE);
                }
                let _ = app.emit("translation-hidden", ());
                return;
            }
        }
        let _ = popup.hide();
    }
    let _ = app.emit("translation-hidden", ());
}

fn is_popup_visible(app: &AppHandle) -> bool {
    app.get_webview_window("popup")
        .and_then(|p| p.is_visible().ok())
        .unwrap_or(false)
}

fn is_point_inside_window(app: &AppHandle, label: &str, x: i32, y: i32) -> bool {
    let Some(win) = app.get_webview_window(label) else {
        return false;
    };
    if !win.is_visible().unwrap_or(false) {
        return false;
    }
    let (Ok(pos), Ok(size)) = (win.outer_position(), win.outer_size()) else {
        return false;
    };
    x >= pos.x
        && x <= pos.x + size.width as i32
        && y >= pos.y
        && y <= pos.y + size.height as i32
}

fn distance_px(x1: i32, y1: i32, x2: i32, y2: i32) -> i32 {
    let dx = (x2 - x1) as f64;
    let dy = (y2 - y1) as f64;
    (dx * dx + dy * dy).sqrt().round() as i32
}
