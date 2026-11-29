# AGENTS.md — WindowsTranslator

## Overview
WindowsTranslator is a Tauri v2 desktop application (Rust backend + TypeScript/Vite frontend) built for **Windows** (developed and cross-compiled from **Linux**) that translates English text anywhere on screen into Arabic.

## Architecture
- **Frontend (`src/`, `popup.html`, `settings.html`, `snip.html`)**:
  - `popup.html` / `src/popup.ts`: Borderless, transparent, always-on-top, focus-free RTL Arabic translation popup positioned near the cursor.
  - `settings.html` / `src/settings.ts`: Settings window (accessible from the system tray) to configure trigger mode, modifier key, pause delay, region snip hotkey, translation provider (Free auto-fallback or DeepL API), lookup granularity (`word`, `sentence`, `both`), auto-dismiss delay, and test translations.
  - `snip.html` / `src/snip.ts`: Full-virtual-screen transparent rectangle selection overlay for region OCR.
- **Rust Backend (`src-tauri/src/`)**:
  - `config.rs`: Persistent JSON settings (`TriggerMode`, `ModifierKey`, `LookupGranularity`, `TranslationProvider`, `SnipHotkey`, `deepl_api_key`, `pause_delay_ms`, `auto_dismiss_ms`, `enabled`).
  - `translator.rs`: English → Arabic translation service with an in-memory LRU cache (`TranslatorService`). Supports a 3-provider free fallback (`translate.googleapis.com` → `clients5.google.com` → MyMemory) with 429 cooldowns, plus **DeepL API** (auto-detecting Free `:fx` vs Pro endpoints).
  - `screen_reader/`:
    - `mod.rs`: `ScreenReader` trait, `CaptureResult`, `CaptureSource`, `CursorState`, `VirtualScreen`, region OCR helpers, and text cleanup helpers.
    - `windows.rs` (`#[cfg(target_os = "windows")]`): Native Windows implementation. Reads selectable text first via Windows UI Automation (`IUIAutomation::ElementFromPoint` + `TextPattern` / `ValuePattern` / `Name`), falls back to built-in Windows OCR (`Windows.Media.Ocr`) on a DPI-aware GDI screen capture around the cursor, and supports full-rectangle region OCR (`capture_region_ocr`).
    - `linux.rs` (`#[cfg(not(target_os = "windows"))]`) : Lightweight Linux dev stub so `cargo test`, `cargo check`, and `npm run tauri:dev` work smoothly on Linux.
  - `hover_loop.rs`: Background polling loop implementing **hold-modifier** (default), **auto-hover pause**, global **region snip hotkey**, outside-click / `Esc` popup dismissal, debouncing, popup positioning, and event emission.
  - `lib.rs` / `main.rs`: Tauri v2 setup, system tray menu (including `Snip Region...`), non-focus-stealing popup handling, and IPC commands.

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
- Ensure the `popup` window never steals focus on Windows (`WS_EX_NOACTIVATE` + `SWP_NOACTIVATE`).
- Arabic output must always render with `dir="rtl"` and clean Arabic-capable fonts.
