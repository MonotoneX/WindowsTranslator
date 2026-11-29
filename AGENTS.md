# AGENTS.md - WindowsTranslator

## Overview
WindowsTranslator is a Tauri v2 desktop application (Rust backend + TypeScript/Vite frontend) built for **Windows** (developed and cross-compiled from **Linux**) that translates text anywhere on screen (defaulting to English → Arabic, with configurable source and destination languages).

## Architecture
- **Frontend (`src/`, `popup.html`, `settings.html`, `snip.html`, `highlight.html`, `touch.html`)**:
  - `popup.html` / `src/popup.ts`: Borderless, transparent, always-on-top, focus-free translation popup with dynamic RTL/LTR direction, Light/Dark/System themes, Copy button, and a quick **Snip** button if auto-discovery missed the intended text.
  - `settings.html` / `src/settings.ts`: Settings window (accessible from the system tray) to configure source/destination languages, trigger mode, modifier key, pause delay, region snip hotkey, Touch & Tablet options (Floating Touch Button, Auto-Translate on Text Selection), Start on System Startup, theme (`system` default, `light`, `dark`), lookup granularity (`word`, `sentence`, `both`), capture highlight toggle, popup timeout toggle/delay, and test translations.
  - `snip.html` / `src/snip.ts`: Full-virtual-screen transparent selection overlay using Pointer Events (mouse, touch, and stylus) supporting both tap-to-auto-detect and drag-to-snip with an on-screen Cancel button.
  - `highlight.html` / `src/highlight.ts`: Subtle, click-through (`WS_EX_TRANSPARENT` + `WS_EX_NOACTIVATE`) fading border that briefly shows which part of the screen was captured.
  - `touch.html` / `src/touch.ts`: Draggable, focus-free floating quick-action bubble for touchscreen devices (tap to translate selected text or launch snip overlay; drag to reposition).
- **Rust Backend (`src-tauri/src/`)**:
  - `config.rs`: Persistent JSON settings (`TriggerMode`, `ModifierKey`, `LookupGranularity`, `SnipHotkey`, `ThemeMode`, `source_lang`, `target_lang`, `pause_delay_ms`, `auto_dismiss_enabled`, `auto_dismiss_ms`, `show_capture_highlight`, `show_touch_bubble`, `auto_translate_selection`, `launch_at_startup`, `enabled`).
  - `autostart.rs`: Manages Windows per-user login startup via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` (`--minimized` so startup launches silently in the system tray).
  - `translator.rs`: Translation service (`TranslatorService`) with a 512-entry LRU cache using the `github.com/iamtraction/google-translate` Google Translate protocol (`translate.google.com/translate_a/single` with automatic GET/POST switching), plus 429 cooldown fallbacks (`clients5.google.com` → MyMemory).
  - `screen_reader/`:
    - `mod.rs`: `ScreenReader` trait, `CaptureResult`, `CaptureSource` (`Selection`, `UiAutomation`, `Ocr`, `Mock`), `CaptureBounds`, `CursorState`, `VirtualScreen`, region OCR helpers, and language-agnostic text cleanup helpers.
    - `windows.rs` (`#[cfg(target_os = "windows")]`): Native Windows implementation. Prioritizes currently **selected text** (`TextPattern::GetSelection`), then selectable text under the cursor via Windows UI Automation (`IUIAutomation::ElementFromPoint` + `TextPattern` / `ValuePattern` / `Name`), then built-in Windows OCR (`Windows.Media.Ocr`) on a DPI-aware GDI screen capture, and supports full-rectangle region OCR (`capture_region_ocr`). Returns `CaptureBounds` for subtle capture highlighting.
    - `linux.rs` (`#[cfg(not(target_os = "windows"))]`) : Lightweight Linux dev stub so `cargo test`, `cargo check`, and `npm run tauri:dev` work smoothly on Linux.
  - `hover_loop.rs`: Background polling loop implementing **hold-modifier** (default), **auto-hover pause**, global **region snip hotkey**, outside-click / `Esc` popup dismissal, capture highlight flashing, debouncing, popup positioning, and event emission.
  - `lib.rs` / `main.rs`: Tauri v2 setup, system tray menu (including `Snip Region to Translate...`), non-focus-stealing overlay window configuration, and IPC commands.

## Common Commands
- Install JS deps: `npm install`
- Run frontend typecheck & build: `npm run build`
- Run Rust unit tests (Linux): `cargo test --manifest-path src-tauri/Cargo.toml`
- Check Windows compilation from Linux: `cargo xwin check --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-msvc`
- Build Windows NSIS installer from Linux: `npm run tauri:build:win`
- Run Linux dev mode (for UI & translation testing): `npm run tauri:dev`

## Conventions & Guidelines
- Keep commits small, focused, and atomic.
- Never require `sudo` inside scripts; document any optional OS dependencies for the user to install.
- Keep all Windows-specific Win32/WinRT code gated behind `#[cfg(target_os = "windows")]` so both `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc` stay green.
- Ensure the `popup` window never steals focus (`WS_EX_NOACTIVATE` + `SWP_NOACTIVATE`) and `highlight` is click-through (`WS_EX_TRANSPARENT`).
- Set `dir="rtl"` dynamically for RTL languages (such as Arabic) and `dir="ltr"` for LTR languages.
