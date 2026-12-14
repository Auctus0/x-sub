<h1 align="center">X-Sub</h1>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-stable-dea584?style=flat-square&logo=rust&logoColor=white" alt="Rust">
  <img src="https://img.shields.io/badge/OCR-Windows.Media.Ocr-0078d4?style=flat-square" alt="Windows.Media.Ocr">
  <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11-0078d4?style=flat-square" alt="Windows">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-green?style=flat-square" alt="MIT License"></a>
</p>

<p align="center">
  Real-time screen OCR and click-through subtitle translation overlay for Windows, written in Rust with egui.<br/>
  Zero external OCR dependencies — uses the built-in <code>Windows.Media.Ocr</code> engine.
</p>

Captures English subtitles from the screen or a chosen window (games, PS Remote Play, OBS), reads them natively with Windows OCR, and draws the Turkish translation on top as a transparent click-through overlay.

The interface is in Turkish.

## Pipeline

```mermaid
flowchart LR
    Cap["Screen / Window Capture<br/>capture/screen.rs"]
    Prep["ROI Crop & Preprocess<br/>ocr/preprocessor.rs"]
    OCR["Windows.Media.Ocr<br/>ocr/win_media_ocr.rs"]
    Filter["Anti-Garbage Filter<br/>ocr/anti_garbage.rs"]
    Cache["Translation Cache<br/>translation/cache.rs"]
    Pool["Translator Pool<br/>translation/pool.rs"]
    DeepL["DeepL API<br/>up to 10 rotating keys"]
    Google["Google Translate<br/>free / fallback"]
    Overlay["Click-Through Overlay<br/>ui/subtitle_overlay.rs"]

    Cap --> Prep --> OCR --> Filter --> Cache
    Cache -- "Hit" --> Overlay
    Cache -- "Miss" --> Pool
    Pool --> DeepL
    DeepL -- "Quota limit" --> Google
    Pool --> Google
    DeepL --> Overlay
    Google --> Overlay
```

## Module Overview

| Module | Responsibility |
| --- | --- |
| `src/capture/` | Display and target window capture via `xcap` |
| `src/ocr/` | Image preprocessing, `Windows.Media.Ocr` WinRT integration, and noise/garbage filtering |
| `src/translation/` | In-memory translation cache, Google Translate client, and 10-key rotating DeepL pool with automatic fallback |
| `src/ui/` | Control panel, ROI region selector (`1080p` / `1440p` presets), DeepL key manager, and transparent click-through overlay |
| `src/emulator/` | Built-in test harness for mock game subtitles, live field tests, and OCR/translation benchmarking |

## Build

Requires Windows 10/11 with the `en-US` OCR language pack installed and a Rust toolchain.

```powershell
cargo build --release
.\target\release\x-sub.exe
```

## Usage

1. Pick a display or target window in the left panel.
2. Draw the subtitle region with `Altyazı Alanı Seç` (or use the `1080p` / `1440p` presets).
3. Select `Google Translate` for free usage, or `DeepL + Google` if you have API keys. Up to 10 keys can be added in the `DeepL (10)` tab; when a key hits its quota, it moves to the next key or falls back to Google.
4. Click `Başlat`.

Drag the overlay text to move it, and use the mouse wheel over it to resize the font. Settings are saved to `config.json` in the working directory.

## Test flags

```powershell
.\target\release\x-sub.exe --game-window      # Opens a mock game subtitle window
.\target\release\x-sub.exe --live-field-test  # Live window capture test
.\target\release\x-sub.exe --test-emulator    # Automated OCR and translation test
.\target\release\x-sub.exe --benchmark        # Speed benchmark
```

## License

MIT. See [LICENSE](LICENSE).
