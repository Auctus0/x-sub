# X-Sub

A real-time screen OCR and click-through subtitle translation overlay for Windows, written in Rust with `egui`.

X-Sub captures English subtitles from the desktop or a selected window (games, PS Remote Play, OBS, media players), reads them using the built-in `Windows.Media.Ocr` engine with zero external OCR dependencies (no Tesseract or Python required), and renders the translated Turkish subtitles as a transparent overlay on top of the screen.

The application UI is in Turkish.

## Features

- **Zero-dependency native OCR**: Uses Windows 10/11 built-in `Windows.Media.Ocr`.
- **Flexible capture sources**: Capture the full screen or target a specific window.
- **Region selection & presets**: Draw a custom subtitle region or pick `1080p` / `1440p` presets.
- **Translation backends**: Free Google Translate support, or DeepL + Google fallback with up to 10 rotating DeepL API keys (automatically switches to the next key or falls back to Google on quota exhaustion).
- **Interactive overlay**: Drag the subtitle overlay anywhere on screen, adjust font size with the mouse wheel, and persist settings to `config.json`.

## Build from Source

Requirements:

- Windows 10 or Windows 11 with the English (`en-US`) OCR language pack installed
- Rust stable toolchain (`rustup`)

```powershell
cargo build --release
.\target\release\x-sub.exe
```

## Usage

1. **Source**: Select a display or target window from the left panel.
2. **Region**: Click `Altyazı Alanı Seç` to draw the subtitle capture area, or choose the `1080p` / `1440p` preset.
3. **Engine**: Choose `Google Translate` for free translation, or `DeepL + Google` if you have API keys. Up to 10 keys can be added under the `DeepL (10)` tab for automatic quota failover.
4. **Start**: Click `Başlat` in the bottom-right corner.

Drag the overlay text to reposition it and scroll the mouse wheel over it to resize the font. Configuration is saved to `config.json` in the working directory.

## CLI Test Flags

```powershell
.\target\release\x-sub.exe --game-window      # Opens a mock game subtitle window
.\target\release\x-sub.exe --live-field-test  # Live window capture test
.\target\release\x-sub.exe --test-emulator    # Automated OCR and translation test
.\target\release\x-sub.exe --benchmark        # Performance benchmark
```

## License

MIT. See [LICENSE](LICENSE).
