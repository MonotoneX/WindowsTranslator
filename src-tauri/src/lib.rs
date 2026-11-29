mod config;
mod hover_loop;
mod screen_reader;
mod translator;

use config::AppSettings;
use hover_loop::{select_targets, show_popup_near, spawn_hover_loop, translate_and_emit, LoadingPayload};
use screen_reader::CaptureSource;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use translator::TranslatorService;

struct AppState {
    settings: Arc<RwLock<AppSettings>>,
    translator: Arc<TranslatorService>,
    config_path: PathBuf,
    popup_hovered: Arc<AtomicBool>,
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
    let _ = app.emit("settings-changed", &clean);
    Ok(clean)
}

#[tauri::command]
fn hide_popup(app: AppHandle, state: State<'_, AppState>) {
    state.popup_hovered.store(false, Ordering::Relaxed);
    if let Some(popup) = app.get_webview_window("popup") {
        let _ = popup.hide();
    }
}

#[tauri::command]
fn set_popup_hovered(state: State<'_, AppState>, hovered: bool) {
    state.popup_hovered.store(hovered, Ordering::Relaxed);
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
        return Err("Enter some English text to test".to_string());
    }

    let preview_text = want_word
        .clone()
        .or_else(|| want_sentence.clone())
        .unwrap_or_default();

    // Position near the settings window so the user immediately sees the floating RTL popup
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
        cfg.auto_dismiss_ms,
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
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let open_settings = MenuItem::with_id(app, "open_settings", "Settings...", true, None::<&str>)?;
    let toggle_enabled =
        MenuItem::with_id(app, "toggle_enabled", "Pause / Resume Translation", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit WindowsTranslator", true, None::<&str>)?;

    let menu = Menu::with_items(app, &[&open_settings, &toggle_enabled, &sep, &quit])?;

    let mut builder = TrayIconBuilder::with_id("main-tray")
        .menu(&menu)
        .tooltip("WindowsTranslator (EN → AR)")
        .on_menu_event(|app, event| match event.id().as_ref() {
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

#[cfg(target_os = "windows")]
fn configure_windows_popup_style(app: &AppHandle) {
    if let Some(popup) = app.get_webview_window("popup") {
        if let Ok(hwnd) = popup.hwnd() {
            unsafe {
                use windows::Win32::Foundation::HWND;
                use windows::Win32::UI::WindowsAndMessaging::{
                    GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_NOACTIVATE,
                    WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
                };
                let h = HWND(hwnd.0);
                let ex_style = GetWindowLongPtrW(h, GWL_EXSTYLE);
                let new_style = ex_style
                    | (WS_EX_NOACTIVATE.0 as isize)
                    | (WS_EX_TOOLWINDOW.0 as isize)
                    | (WS_EX_TOPMOST.0 as isize);
                SetWindowLongPtrW(h, GWL_EXSTYLE, new_style);
            }
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let config_path = app
                .path()
                .app_config_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join("settings.json");

            let initial_settings = AppSettings::load_from(&config_path);
            let settings = Arc::new(RwLock::new(initial_settings));
            let translator = Arc::new(TranslatorService::new());
            let popup_hovered = Arc::new(AtomicBool::new(false));

            app.manage(AppState {
                settings: settings.clone(),
                translator: translator.clone(),
                config_path,
                popup_hovered: popup_hovered.clone(),
            });

            #[cfg(target_os = "windows")]
            configure_windows_popup_style(app.handle());

            let _ = setup_tray(app.handle());

            spawn_hover_loop(
                app.handle().clone(),
                settings,
                translator,
                popup_hovered,
            );

            Ok(())
        })
        .on_window_event(|window, event| {
            // Closing the Settings window hides it to the system tray instead of exiting the app
            if window.label() == "settings" {
                if let WindowEvent::CloseRequested { api, .. } = event {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            update_settings,
            hide_popup,
            set_popup_hovered,
            test_translate_popup,
        ])
        .run(tauri::generate_context!())
        .expect("error while running WindowsTranslator");
}
