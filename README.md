<div align="center">

<img src="docs/assets/icon.png" alt="WindowsTranslator Icon" width="128" height="128" />

# WindowsTranslator

**Instant, focus-free screen translation anywhere on Windows — selectable text, images, videos, PDFs, and games.**

[![Platform](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011-1ac2ee?style=for-the-badge&logo=windows)](https://github.com/OWNER/WindowsTranslator/releases)
[![Built With](https://img.shields.io/badge/Built%20With-Tauri%20v2%20%2B%20Rust-1ef0cf?style=for-the-badge&logo=tauri)](https://tauri.app)
[![Touch Ready](https://img.shields.io/badge/Surface%20Pro-Touch%20%26%20Pen%20Ready-f4438a?style=for-the-badge)](#touch--tablet-mode-surface-pro)

</div>

---

## Visual Preview

<p align="center">
  <img src="docs/assets/preview-popup.svg" alt="WindowsTranslator Floating Popup Dark and Light Themes" width="100%" />
</p>

<p align="center">
  <img src="docs/assets/preview-settings.svg" alt="WindowsTranslator Settings Window" width="100%" />
</p>

---

## How It Works

<p align="center">
  <img src="docs/assets/architecture.svg" alt="Capture and Translation Pipeline" width="100%" />
</p>

1. **Selected Text First:** If you have text highlighted in any app, triggering WindowsTranslator translates the **entire selection** regardless of mouse position.
2. **Direct UI Automation:** Otherwise, it reads selectable text directly under the cursor via Windows UI Automation (`IUIAutomation`) — zero OCR latency and never touches your clipboard.
3. **Built-in Windows OCR Fallback:** Hovering over images, videos, canvas elements, or games automatically falls back to offline `Windows.Media.Ocr` around the cursor.
4. **Rectangle Region Snip:** Press **`Ctrl+Shift+T`** (configurable) or click **`Snip`** directly inside the popup to drag a rectangle over any region on screen and OCR + translate it all at once.

---

## Key Features

| Feature | Details |
| --- | --- |
| **Smart Capture** | Selected text → Windows UI Automation → Built-in offline Windows OCR |
| **Multi-Language** | Defaults to **English → Arabic**, with 18+ source/destination languages + Auto-detect & dynamic **RTL/LTR** layout |
| **Flexible Triggers** | **Hold Modifier** (`Alt` default, customizable to `Ctrl` / `Shift` / `Win`), **Auto-Hover Pause**, or **Both** |
| **Word & Sentence Modes** | Translate just the hovered word, the full line/sentence, or **Both** simultaneously |
| **Capture Highlight Overlay** | Subtle, click-through fading border briefly shows what was captured (toggleable in Settings) |
| **Focus-Free Floating Popup** | Never steals focus (`WS_EX_NOACTIVATE`), supports **System / Light / Dark** themes, optional timeout disable, Copy & quick **Snip** buttons |
| **Touch & Surface Pro Mode** | Draggable floating touch button, auto-translate on text selection, and Pointer-Event snipping for Finger & Surface Pen |
| **System Startup & Auto-Updates** | Starts silently in the tray on Windows login (toggleable) and uses the official **Tauri v2 Updater** |

---

## Touch & Tablet Mode (Surface Pro)

Enable either or both options under **Settings → Touch & Tablet Mode**:
- **Floating Touch Button:** Docks a draggable, focus-free circular button on screen. **Tap** to translate highlighted text (or launch the snip overlay if nothing is selected); **drag** to move it anywhere.
- **Auto-Translate on Text Selection:** Automatically pops up the translation after you highlight text with Windows' touch selection handles — no keyboard or hotkey required.
- **Finger & Surface Pen Snipping:** The rectangle snip overlay uses Pointer Events with an on-screen **Cancel** button.

---

## Installation

1. Download the latest **`WindowsTranslator_*_x64-setup.exe`** installer (or standalone `windows-translator.exe`) from [**Releases**](../../releases).
2. Run the installer. WindowsTranslator runs in the system tray and starts automatically with Windows (you can disable startup anytime in Settings).
3. Hover over any text and hold **`Alt`** (or press **`Ctrl+Shift+T`** to snip a rectangle).

---

## Releases & Official Tauri Auto-Updater Setup

This repository includes [`.github/workflows/release.yml`](.github/workflows/release.yml) to automatically build Windows binaries, sign updater artifacts, and publish `latest.json` on every `v*` tag or GitHub Release.

To enable signed auto-updates for your fork/repository:

1. **Generate a Tauri signing keypair** (keep the private key secret — never commit it):
   ```bash
   npx tauri signer generate -w ~/.tauri/windowstranslator.key
   ```
2. **Update [`src-tauri/tauri.conf.json`](src-tauri/tauri.conf.json):**
   - Replace `plugins.updater.pubkey` with the contents of `~/.tauri/windowstranslator.key.pub`.
   - Replace `OWNER` in `plugins.updater.endpoints` with your GitHub username/organization.
3. **Add GitHub Repository Secrets** (*Settings → Secrets and variables → Actions*):
   - `TAURI_SIGNING_PRIVATE_KEY`: Contents of `~/.tauri/windowstranslator.key`
   - `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`: Your key password (or leave blank if none)
4. **Publish a release:**
   ```bash
   git tag v0.1.0
   git push origin v0.1.0
   ```

---

## Development (Linux → Windows Cross-Compilation)

```bash
# Install frontend dependencies
npm install

# Run frontend typecheck & production build
npm run build

# Run Rust unit tests on Linux
cargo test --manifest-path src-tauri/Cargo.toml

# Check Windows compilation from Linux
cargo xwin check --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-msvc

# Build Windows NSIS installer + standalone .exe from Linux
npm run tauri:build:win
```
