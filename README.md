# X-Sub

Screen OCR and click-through subtitle translation overlay for Windows, written in Rust with egui.

Captures English subtitles from the screen or a chosen window (games, PS Remote Play, OBS), reads them through the built-in `Windows.Media.Ocr` API (no Tesseract or Python needed), and draws the Turkish translation on top as a transparent overlay.

The interface is in Turkish.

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

MIT
