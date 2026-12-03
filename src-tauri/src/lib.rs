mod autostart;
mod config;
mod hover_loop;
mod screen_reader;
mod translator;

use config::{AppSettings, LookupGranularity};
use hover_loop::{
    clear_snip_snapshot, flash_capture_highlight, get_snip_backdrop_jpeg, hide_snip_overlay,
    open_snip_overlay, select_targets, show_popup_near, spawn_hover_loop, take_snip_snapshot,
    translate_and_emit, ErrorPayload, LoadingPayload,
};
use screen_reader::{
    capture_point_now, capture_region_ocr, capture_selected_text_now, ocr_from_snapshot_region,
    restore_external_focus, virtual_screen_bounds, CaptureBounds, CaptureSource,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, State, WindowEvent};
use tauri_plugin_updater::UpdaterExt;
use translator::TranslatorService;

#[derive(Debug, Clone, serde::Serialize)]
struct UpdateInfo {
    available: bool,
    current_version: String,
    version: Option<String>,
    body: Option<String>,
}

struct AppState {
    settings: Arc<RwLock<AppSettings>>,
    translator: Arc<TranslatorService>,
    config_path: PathBuf,
    popup_hovered: Arc<AtomicBool>,
}

#[tauri::command]
fn get_app_version(app: AppHandle) -> String {
    app.package_info().version.to_string()
}

#[tauri::command]
async fn check_for_updates(app: AppHandle) -> Result<UpdateInfo, String> {
    let current_version = app.package_info().version.to_string();
    let updater = app
        .updater()
        .map_err(|e| format!("Updater unavailable: {e}"))?;

    match updater.check().await {
        Ok(Some(update)) => Ok(UpdateInfo {
            available: true,
            current_version,
            version: Some(update.version.clone()),
            body: update.body.clone(),
        }),
        Ok(None) => Ok(UpdateInfo {
            available: false,
            current_version,
            version: None,
            body: None,
        }),
        Err(e) => Err(format!("Update check failed: {e}")),
    }
}

#[tauri::command]
async fn install_update(app: AppHandle) -> Result<(), String> {
    let updater = app
        .updater()
        .map_err(|e| format!("Updater unavailable: {e}"))?;

    let Some(update) = updater
        .check()
        .await
        .map_err(|e| format!("Update check failed: {e}"))?
    else {
        return Err("Already up to date".to_string());
    };

    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(|e| format!("Failed to install update: {e}"))?;

    app.restart();
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    state
        .settings
        .read()
        .map(|s| s.clone())
        .map_err(|_| "Failed to read settings".to_string())
}

#[tauri::command]
fn update_settings(
    app: AppHandle,
    state: State<'_, AppState>,
    new_settings: AppSettings,
) -> Result<AppSettings, String> {
    let clean = new_settings.sanitized();
    {
        let mut guard = state
            .settings
            .write()
            .map_err(|_| "Failed to lock settings".to_string())?;
        *guard = clean.clone();
    }
    clean.save_to(&state.config_path)?;
    let _ = autostart::sync_autostart(clean.launch_at_startup);
    sync_touch_bubble(&app, clean.show_touch_bubble, clean.touch_bubble_size);
    let _ = app.emit("settings-changed", &clean);
    Ok(clean)
}

#[tauri::command]
fn hide_popup(app: AppHandle, state: State<'_, AppState>) {
    hover_loop::hide_popup_window(&app, &state.popup_hovered);
}

#[tauri::command]
fn set_popup_hovered(state: State<'_, AppState>, hovered: bool) {
    state.popup_hovered.store(hovered, Ordering::Relaxed);
}

#[tauri::command]
fn start_region_snip(app: AppHandle, state: State<'_, AppState>) {
    open_snip_overlay(&app, &state.popup_hovered);
}

#[tauri::command]
fn get_snip_backdrop() -> tauri::ipc::Response {
    tauri::ipc::Response::new(get_snip_backdrop_jpeg())
}

#[tauri::command]
fn cancel_region_snip(app: AppHandle) {
    clear_snip_snapshot();
    hide_snip_overlay(&app);
}

#[tauri::command]
fn move_touch_bubble(app: AppHandle, dx: i32, dy: i32) {
    let Some(win) = app.get_webview_window("touch") else {
        return;
    };
    let Ok(pos) = win.outer_position() else {
        return;
    };
    let size = win
        .outer_size()
        .unwrap_or(tauri::PhysicalSize::new(66, 66));
    let bounds = virtual_screen_bounds();

    let next_x = (pos.x + dx).clamp(bounds.x, (bounds.x + bounds.width - size.width as i32).max(bounds.x));
    let next_y = (pos.y + dy).clamp(bounds.y, (bounds.y + bounds.height - size.height as i32).max(bounds.y));
    let _ = win.set_position(PhysicalPosition::new(next_x, next_y));
}

#[tauri::command]
async fn trigger_touch_action(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    // Keep the user's previous window focused if WebView2 transiently activated on tap
    restore_external_focus();

    let cfg = state
        .settings
        .read()
        .map(|s| s.clone())
        .map_err(|_| "Failed to read settings".to_string())?;

    // If text is currently selected in any app, translate it immediately; otherwise launch snip/tap overlay
    let selected = tokio::task::spawn_blocking(capture_selected_text_now)
        .await
        .ok()
        .flatten();

    if let Some(capture) = selected {
        if let Some(sel_text) = capture.sentence {
            if cfg.show_capture_highlight {
                if let Some(bounds) = capture.bounds {
                    flash_capture_highlight(&app, bounds, CaptureSource::Selection);
                }
            }

            let (popup_x, popup_y) = capture
                .bounds
                .map(|b| (b.x + b.width, b.y + b.height))
                .unwrap_or((capture.cursor_x, capture.cursor_y));

            show_popup_near(&app, popup_x, popup_y);
            let _ = app.emit(
                "translation-loading",
                LoadingPayload {
                    source: CaptureSource::Selection,
                    source_lang: cfg.source_lang.clone(),
                    target_lang: cfg.target_lang.clone(),
                    preview_text: sel_text.clone(),
                },
            );

            translate_and_emit(
                &app,
                &state.translator,
                None,
                Some(sel_text),
                CaptureSource::Selection,
                LookupGranularity::Sentence,
                &cfg.source_lang,
                &cfg.target_lang,
                cfg.effective_auto_dismiss_ms(),
            )
            .await;
            return Ok(());
        }
    }

    open_snip_overlay(&app, &state.popup_hovered);
    Ok(())
}

#[tauri::command]
async fn complete_point_capture(
    app: AppHandle,
    state: State<'_, AppState>,
    x: i32,
    y: i32,
) -> Result<(), String> {
    clear_snip_snapshot();
    hide_snip_overlay(&app);
    restore_external_focus();
    tokio::time::sleep(Duration::from_millis(80)).await;

    let cfg = state
        .settings
        .read()
        .map(|s| s.clone())
        .map_err(|_| "Failed to read settings".to_string())?;

    let source_lang = cfg.source_lang.clone();
    let scope = cfg.capture_scope;
    let capture =
        tokio::task::spawn_blocking(move || capture_point_now(x, y, &source_lang, scope))
            .await
            .ok()
            .flatten();

    let Some(capture) = capture else {
        show_popup_near(&app, x, y);
        let _ = app.emit(
            "translation-error",
            ErrorPayload {
                message: "No readable text found at tapped spot".to_string(),
                auto_dismiss_ms: cfg.effective_auto_dismiss_ms(),
            },
        );
        return Ok(());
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
        return Ok(());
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

    show_popup_near(&app, x, y);
    let _ = app.emit(
        "translation-loading",
        LoadingPayload {
            source: capture.source,
            source_lang: cfg.source_lang.clone(),
            target_lang: cfg.target_lang.clone(),
            preview_text,
        },
    );

    translate_and_emit(
        &app,
        &state.translator,
        want_word,
        want_sentence,
        capture.source,
        effective_granularity,
        &cfg.source_lang,
        &cfg.target_lang,
        cfg.effective_auto_dismiss_ms(),
    )
    .await;

    Ok(())
}

#[tauri::command]
async fn complete_region_snip(
    app: AppHandle,
    state: State<'_, AppState>,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
) -> Result<(), String> {
    let snapshot = take_snip_snapshot();
    hide_snip_overlay(&app);

    let cfg = state
        .settings
        .read()
        .map(|s| s.clone())
        .map_err(|_| "Failed to read settings".to_string())?;

    let popup_x = x + width;
    let popup_y = y + height;
    let source_lang_for_ocr = cfg.source_lang.clone();

    let ocr_res = if let Some(snap) = snapshot {
        tokio::task::spawn_blocking(move || {
            ocr_from_snapshot_region(&snap, x, y, width, height, &source_lang_for_ocr)
        })
        .await
        .map_err(|e| format!("Region OCR task failed: {e}"))?
    } else {
        tokio::time::sleep(Duration::from_millis(80)).await;
        tokio::task::spawn_blocking(move || {
            capture_region_ocr(x, y, width, height, &source_lang_for_ocr)
        })
        .await
        .map_err(|e| format!("Region OCR task failed: {e}"))?
    };

    if cfg.show_capture_highlight {
        flash_capture_highlight(
            &app,
            CaptureBounds {
                x,
                y,
                width,
                height,
            },
            CaptureSource::Ocr,
        );
    }

    let auto_dismiss_ms = cfg.effective_auto_dismiss_ms();

    match ocr_res {
        Ok(text) => {
            show_popup_near(&app, popup_x, popup_y);
            let _ = app.emit(
                "translation-loading",
                LoadingPayload {
                    source: CaptureSource::Ocr,
                    source_lang: cfg.source_lang.clone(),
                    target_lang: cfg.target_lang.clone(),
                    preview_text: text.clone(),
                },
            );

            translate_and_emit(
                &app,
                &state.translator,
                None,
                Some(text),
                CaptureSource::Ocr,
                LookupGranularity::Sentence,
                &cfg.source_lang,
                &cfg.target_lang,
                auto_dismiss_ms,
            )
            .await;
            Ok(())
        }
        Err(err) => {
            show_popup_near(&app, popup_x, popup_y);
            let _ = app.emit(
                "translation-error",
                ErrorPayload {
                    message: err,
                    auto_dismiss_ms,
                },
            );
            Ok(())
        }
    }
}

#[tauri::command]
async fn test_translate_popup(
    app: AppHandle,
    state: State<'_, AppState>,
    word: Option<String>,
    sentence: Option<String>,
) -> Result<(), String> {
    let cfg = state
        .settings
        .read()
        .map(|s| s.clone())
        .map_err(|_| "Failed to read settings".to_string())?;

    let (want_word, want_sentence) = select_targets(word, sentence, cfg.granularity);
    if want_word.is_none() && want_sentence.is_none() {
        return Err("Enter some text to test".to_string());
    }

    let preview_text = want_word
        .clone()
        .or_else(|| want_sentence.clone())
        .unwrap_or_default();

    let (px, py) = app
        .get_webview_window("settings")
        .and_then(|w| w.outer_position().ok())
        .map(|p| (p.x + 80, p.y + 120))
        .unwrap_or((300, 220));

    show_popup_near(&app, px, py);
    let _ = app.emit(
        "translation-loading",
        LoadingPayload {
            source: CaptureSource::Mock,
            source_lang: cfg.source_lang.clone(),
            target_lang: cfg.target_lang.clone(),
            preview_text,
        },
    );

    translate_and_emit(
        &app,
        &state.translator,
        want_word,
        want_sentence,
        CaptureSource::Mock,
        cfg.granularity,
        &cfg.source_lang,
        &cfg.target_lang,
        cfg.effective_auto_dismiss_ms(),
    )
    .await;

    Ok(())
}

fn show_settings_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.show();
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(cfg) = state.settings.read() {
            let _ = app.emit("settings-changed", &*cfg);
        }
    }
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let snip_region = MenuItem::with_id(
        app,
        "snip_region",
        "Snip Region to Translate...",
        true,
        None::<&str>,
    )?;
    let open_settings = MenuItem::with_id(app, "open_settings", "Settings...", true, None::<&str>)?;
    let toggle_enabled = MenuItem::with_id(
        app,
        "toggle_enabled",
        "Pause / Resume Translation",
        true,
        None::<&str>,
    )?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit WindowsTranslator", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[&snip_region, &open_settings, &toggle_enabled, &sep, &quit],
    )?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("WindowsTranslator")
        .on_menu_event(|app, event| match event.id().as_ref() {
            "snip_region" => {
                let state = app.state::<AppState>();
                open_snip_overlay(app, &state.popup_hovered);
            }
            "open_settings" => show_settings_window(app),
            "toggle_enabled" => {
                let state = app.state::<AppState>();
                let updated = {
                    if let Ok(mut guard) = state.settings.write() {
                        guard.enabled = !guard.enabled;
                        let copy = guard.clone();
                        let _ = copy.save_to(&state.config_path);
                        Some(copy)
                    } else {
                        None
                    }
                };
                if let Some(cfg) = updated {
                    let _ = app.emit("settings-changed", &cfg);
                }
            }
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_settings_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}

fn sync_touch_bubble(app: &AppHandle, visible: bool, bubble_size: u32) {
    let Some(win) = app.get_webview_window("touch") else {
        return;
    };

    let win_dim = (bubble_size.clamp(36, 84) + 16) as f64;
    let _ = win.set_size(LogicalSize::new(win_dim, win_dim));

    if visible {
        // Position docked near the right-middle edge if not already visible
        if !win.is_visible().unwrap_or(false) {
            if let Ok(Some(monitor)) = win.current_monitor() {
                let pos = monitor.position();
                let size = monitor.size();
                let win_size = win
                    .outer_size()
                    .unwrap_or(tauri::PhysicalSize::new(66, 66));
                let x = pos.x + size.width as i32 - win_size.width as i32 - 20;
                let y = pos.y + (size.height as i32 / 2) - (win_size.height as i32 / 2);
                let _ = win.set_position(PhysicalPosition::new(x, y));
            }
        }

        #[cfg(target_os = "windows")]
        {
            if let Ok(hwnd) = win.hwnd() {
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::UI::WindowsAndMessaging::{
                        SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
                        SWP_SHOWWINDOW,
                    };
                    let _ = SetWindowPos(
                        HWND(hwnd.0),
                        HWND_TOPMOST,
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                }
                return;
            }
        }
        let _ = win.show();
    } else {
        #[cfg(target_os = "windows")]
        {
            if let Ok(hwnd) = win.hwnd() {
                unsafe {
                    use windows::Win32::Foundation::HWND;
                    use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                    let _ = ShowWindow(HWND(hwnd.0), SW_HIDE);
                }
            }
        }
        let _ = win.hide();
    }
}

#[cfg(target_os = "windows")]
mod win_no_activate {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        CallWindowProcW, DefWindowProcW, SetWindowLongPtrW, GWLP_WNDPROC, MA_NOACTIVATE,
        WM_MOUSEACTIVATE, WNDPROC,
    };

    static ORIG_PROCS: OnceLock<Mutex<HashMap<isize, isize>>> = OnceLock::new();

    unsafe extern "system" fn no_activate_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_MOUSEACTIVATE {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        let orig = ORIG_PROCS
            .get()
            .and_then(|m| m.lock().ok())
            .and_then(|map| map.get(&(hwnd.0 as isize)).copied());
        if let Some(proc_ptr) = orig {
            let func: WNDPROC = std::mem::transmute(proc_ptr);
            CallWindowProcW(func, hwnd, msg, wparam, lparam)
        } else {
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }

    pub unsafe fn install(hwnd: HWND) {
        let key = hwnd.0 as isize;
        let map = ORIG_PROCS.get_or_init(|| Mutex::new(HashMap::new()));
        if let Ok(mut guard) = map.lock() {
            if guard.contains_key(&key) {
                return;
            }
            let prev = SetWindowLongPtrW(
                hwnd,
                GWLP_WNDPROC,
                no_activate_wndproc as *const () as isize,
            );
            if prev != 0 {
                guard.insert(key, prev);
            }
        }
    }
}

fn configure_overlay_windows(app: &AppHandle) {
    if let Some(highlight) = app.get_webview_window("highlight") {
        let _ = highlight.set_ignore_cursor_events(true);
    }

    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
            WS_EX_TOPMOST, WS_EX_TRANSPARENT,
        };

        for label in ["popup", "touch"] {
            if let Some(win) = app.get_webview_window(label) {
                if let Ok(hwnd) = win.hwnd() {
                    unsafe {
                        let h = HWND(hwnd.0);
                        let ex_style = GetWindowLongPtrW(h, GWL_EXSTYLE);
                        let new_style = ex_style
                            | (WS_EX_NOACTIVATE.0 as isize)
                            | (WS_EX_TOOLWINDOW.0 as isize)
                            | (WS_EX_TOPMOST.0 as isize);
                        SetWindowLongPtrW(h, GWL_EXSTYLE, new_style);
                        win_no_activate::install(h);
                    }
                }
            }
        }

        if let Some(highlight) = app.get_webview_window("highlight") {
            if let Ok(hwnd) = highlight.hwnd() {
                unsafe {
                    let h = HWND(hwnd.0);
                    let ex_style = GetWindowLongPtrW(h, GWL_EXSTYLE);
                    let new_style = ex_style
                        | (WS_EX_NOACTIVATE.0 as isize)
                        | (WS_EX_TRANSPARENT.0 as isize)
                        | (WS_EX_TOOLWINDOW.0 as isize)
                        | (WS_EX_TOPMOST.0 as isize);
                    SetWindowLongPtrW(h, GWL_EXSTYLE, new_style);
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn configure_webview2_overlay_flags() {
    // Prevent Chromium/WebView2 from suspending or throttling unfocused WS_EX_NOACTIVATE
    // overlay windows (which otherwise causes the popup to stay stuck on "Translating..."
    // until focused). Must be set before Tauri initializes WebView2.
    const FLAGS: &str = "--disable-features=CalculateNativeWinOcclusion --disable-backgrounding-occluded-windows --disable-renderer-backgrounding";
    let merged = match std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS") {
        Ok(existing) if !existing.trim().is_empty() => format!("{existing} {FLAGS}"),
        _ => FLAGS.to_string(),
    };
    std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", merged);
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(target_os = "windows")]
    configure_webview2_overlay_flags();

    tauri::Builder::default()
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let config_path = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("settings.json");

            let initial_settings = AppSettings::load_from(&config_path);
            let show_touch = initial_settings.show_touch_bubble;
            let touch_size = initial_settings.touch_bubble_size;
            let check_updates = initial_settings.check_updates_on_startup;
            let _ = autostart::sync_autostart(initial_settings.launch_at_startup);

            let settings = Arc::new(RwLock::new(initial_settings));
            let translator = Arc::new(TranslatorService::new());
            let popup_hovered = Arc::new(AtomicBool::new(false));

            app.manage(AppState {
                settings: settings.clone(),
                translator: translator.clone(),
                config_path,
                popup_hovered: popup_hovered.clone(),
            });

            configure_overlay_windows(app.handle());
            #[cfg(target_os = "windows")]
            {
                // Prime WebView2 controller visibility once while off-screen, then hide via Win32
                // SW_HIDE so unfocused overlay windows always paint immediately without waiting for focus.
                for label in ["popup", "highlight"] {
                    if let Some(win) = app.get_webview_window(label) {
                        let _ = win.set_position(PhysicalPosition::new(-10000, -10000));
                        let _ = win.show();
                        if let Ok(hwnd) = win.hwnd() {
                            unsafe {
                                use windows::Win32::Foundation::HWND;
                                use windows::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                                let _ = ShowWindow(HWND(hwnd.0), SW_HIDE);
                            }
                        }
                    }
                }
            }
            sync_touch_bubble(app.handle(), show_touch, touch_size);

            // Start minimized in the tray when launched automatically at Windows login
            if std::env::args().any(|arg| arg == "--minimized") {
                if let Some(settings_win) = app.get_webview_window("settings") {
                    let _ = settings_win.hide();
                }
            }

            let _ = setup_tray(app.handle());

            spawn_hover_loop(app.handle().clone(), settings, translator, popup_hovered);

            if check_updates {
                let app_handle = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(4)).await;
                    if let Ok(updater) = app_handle.updater() {
                        if let Ok(Some(update)) = updater.check().await {
                            let info = UpdateInfo {
                                available: true,
                                current_version: app_handle.package_info().version.to_string(),
                                version: Some(update.version.clone()),
                                body: update.body.clone(),
                            };
                            let _ = app_handle.emit("update-available", info);
                        }
                    }
                });
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() == "settings" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            } else if window.label() == "touch" {
                if let WindowEvent::Focused(true) = event {
                    restore_external_focus();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_app_version,
            check_for_updates,
            install_update,
            get_settings,
            update_settings,
            hide_popup,
            set_popup_hovered,
            start_region_snip,
            get_snip_backdrop,
            cancel_region_snip,
            complete_region_snip,
            complete_point_capture,
            move_touch_bubble,
            trigger_touch_action,
            test_translate_popup,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WindowsTranslator");
}
