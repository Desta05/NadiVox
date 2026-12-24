<p align="center">
  <img src="android/app/src/main/res/drawable-xhdpi/tv_banner.png" alt="NadiVox Banner" width="320">
</p>

<h1 align="center">NadiVox</h1>

<p align="center">
  <strong>Free Your Voice</strong> — A lightweight, open-source karaoke player built with <strong>Rust</strong> and native Android WebView, crafted for <strong>Android TV / TV Box</strong> and mobile devices.
</p>

<p align="center">
  <a href="https://github.com/Desta05/NadiVox/releases/latest"><strong>⬇ Download Latest APK (v1.0.0)</strong></a> •
  <a href="#features">Features</a> •
  <a href="#tv-remote-controls">TV Remote Controls</a> •
  <a href="#building-from-source">Build from Source</a> •
  <a href="LICENSE">License (GPL-3.0)</a>
</p>

---

## Download

Grab the signed, ready-to-install Android APK from [**GitHub Releases**](https://github.com/Desta05/NadiVox/releases/latest):

- **`NadiVox-v1.0.0-release.apk`** — Supports `arm64-v8a` and `armeabi-v7a` (Android 7.0+ / API 24+, phones, tablets, Android TV & TV Boxes).
- **`SHA256SUMS.txt`** — Checksum for verifying APK integrity.

> **Sideloading Note:** On Android TV / TV Box, enable *Install unknown apps* for your file manager or downloader before installing the APK.

## Features

- **Built for Android TV & TV Box**
  - Custom 2D **D-pad spatial navigation** intercepted natively in `MainActivity` so focus never gets trapped inside the YouTube iframe.
  - High-contrast **zero-blur focus ring**, smooth auto-scroll, modal focus trapping, and hierarchical `Back` button (dismiss keyboard → exit fullscreen → close modal → Home → top bar → double-back to exit).
  - Includes a Leanback TV banner (`320×180`) and `LEANBACK_LAUNCHER` manifest support.
- **Ultra-Lightweight Flat Dark UI**
  - Zero `backdrop-filter`, blur glows, or heavy animations — runs smoothly at 60 fps even on modest TV Box hardware while keeping a clean warm charcoal & orange theme.
- **YouTube-Style Viral Karaoke Dashboard**
  - Browse 8 curated karaoke categories cached locally for 15 minutes, with inline header search and quick play/queue actions.
- **Hybrid Keyless YouTube Search**
  - Built-in Android search powered by [`TeamNewPipe/NewPipeExtractor`](https://github.com/TeamNewPipe/NewPipeExtractor) (`v0.27.2`) via JNI — **no API key required**.
  - Supports pasting direct YouTube URLs / IDs (`youtu.be`, `watch`, `shorts`, `embed`, `music.youtube.com`, or 11-char IDs) via oEmbed.
  - Optional **YouTube Data API v3** key support in Settings (stored locally in `config.json`, never exposed to LAN remotes).
- **QR Wi-Fi Phone Remote**
  - Pure-Rust SVG QR code generator (`/api/qr.svg`) with a per-session random **4-digit PIN**.
  - Guests on the same Wi-Fi can browse Viral categories, search YouTube (with one-tap clipboard paste), manage the queue, browse the Songbook, seek, adjust volume/tempo, and preview/download recorded songs straight from their phone browser.
- **Dual-Mode HD Voice Recorder with Pure-Rust DSP**
  - Pick a song first before recording — playback starts automatically and recording triggers the moment the song begins playing (`YT.PlayerState.PLAYING`), with optional auto-stop & save when the song ends (`YT.PlayerState.ENDED`).
  - Two capture modes: **Mic / Speaker** (room acoustics, works on all Android devices) and **Headset + Internal Audio** (`AudioPlaybackCapture` / `MediaProjection`, Android 10+).
  - Pure-Rust mastering pipeline (`audio.rs`): DC offset removal, 80 Hz high-pass filter, presence tilt, compressor, presets (**Karaoke Reverb**, **Studio Clean**, **Natural**), and -1 dBFS peak normalization exported to **44.1 kHz 16-bit WAV**.
  - Preview inside the app, save to `Downloads/NadiVox/`, rename/delete, or download over Wi-Fi from the phone remote (supports HTTP byte-range `206` streaming).
- **Local Songbook & Top Played Stats**
  - Ships with 20 seeded karaoke tracks (`songbook.json`) plus local play-count tracking (`stats.json`).
- **Tiny Footprint & Minimal Dependencies**
  - No AndroidX, Compose, Flutter, or OpenSSL. Rust release profile uses `opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, and `strip = true`.
  - Entire HTML/CSS/JS frontend and app icon are embedded into `libkatube_core.so` via `include_str!` / `include_bytes!`.

## TV Remote Controls

| Remote Key | Action |
| :--- | :--- |
| **D-Pad (▲ ▼ ◄ ►)** | Move focus across header, categories, video grid, queue, now-playing bar, and modals |
| **OK / Enter** | Activate focused button/card, or enter text-editing mode on search inputs |
| **◄ / ►** on Seek Bar | Seek backward / forward `±10s` |
| **◄ / ►** on Volume Slider | Adjust volume `±5%` |
| **Back** | Close keyboard → exit Fullscreen → close modal → return to Home → jump to top bar → double-press to exit |
| **Play / Pause** | Toggle playback |
| **Next / Prev** | Skip to next / previous track |
| **Fast Forward / Rewind** | Seek `±10s` |
| **Search** | Open search input in typing mode |
| **Menu** | Toggle Audio & Tempo modal |
| **Fullscreen Mode** | `◄`/`►` seek `±10s` · `▲`/`▼` volume `±5%` · `OK` play/pause · `Back` exit |

## Project Layout

```text
NadiVox/
├── Cargo.toml
├── build-apk.ps1                     # Local Windows APK build script
├── .github/workflows/build-apk.yml   # GitHub Actions CI APK builder
├── crates/
│   ├── katube-core/                  # HTTP server, DSP audio mastering, QR SVG, Songbook, search & embedded UI
│   ├── katube-android/               # JNI bridge compiled to libkatube_core.so
│   └── katube-server/                # Standalone desktop CLI server for quick browser testing
└── android/                          # Minimal Android shell (no AndroidX, WebView + NewPipeExtractor + AudioCapture)
```

## Quick Desktop Test (No Android SDK Needed)

```bash
cargo test -p katube-core
cargo run -p katube-server
```

Open `http://127.0.0.1:8787/` in your browser (Arrow keys, `Enter`, and `Escape` mirror the TV remote navigation).

## Building from Source

### Option A — Local Build (Windows PowerShell)

Prerequisites:
1. [Rust](https://rustup.rs) toolchain
2. Android SDK (Platform 34, Build-Tools 34.0.0) & NDK (`26.3.11579264` recommended)
3. JDK 17 or 21 and Gradle 8.7+

```powershell
.\build-apk.ps1 -Mode debug     # or -Mode release
```

Outputs are written to `android\app\build\outputs\apk\<mode>\`.

### Option B — GitHub Actions

Push to `main` (or trigger **Actions → Build NadiVox APK → Run workflow**) to build both Debug and unsigned Release APKs as workflow artifacts (`nadivox-apks`).

## Optional: YouTube Data API v3 Key

1. Enable **YouTube Data API v3** in Google Cloud Console and create an API key.
2. Open **Settings** inside NadiVox, paste your key, and click **Save Settings**.
3. Without an API key, NadiVox works out of the box using NewPipeExtractor and direct YouTube URL/ID lookup.

## Technical Notes

- YouTube IFrame Player does not support real-time pitch shifting; use the **Nada Cewek** / **Nada Cowok** category filters to find matching vocal ranges.
- The Android package identifier remains `fun.katube.rust` for seamless in-place upgrades from earlier builds.

## Credits

- Keyless YouTube search powered by [`TeamNewPipe/NewPipeExtractor`](https://github.com/TeamNewPipe/NewPipeExtractor).

## License

This project is open-source software licensed under the **GNU General Public License v3.0 (GPL-3.0)** — see the [LICENSE](LICENSE) file for details.
