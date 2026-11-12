# X-Sub

Ekrandaki veya seçili bir penceredeki (PS Remote Play, OBS, oyunlar) İngilizce altyazıları yakalayıp Windows OCR ile okuyan ve Türkçesini ekran üzerine şeffaf katman olarak yazan masaüstü aracı.

Harici bir OCR kurulumuna (Tesseract, Python vb.) gerek duymaz; Windows 10/11 içindeki yerleşik `Windows.Media.Ocr` motorunu kullanır.

## Derleme ve Çalıştırma

Gereksinimler: Windows 10/11 (İngilizce `en-US` OCR dil paketi yüklü olmalı) ve Rust.

```powershell
cargo build --release
.\target\release\x-sub.exe
```

## Kullanım

1. **Kaynak:** Sol panelden ekranı veya yakalanacak pencereyi seçin.
2. **Bölge:** `Altyazı Alanı Seç` ile altyazının çıktığı alanı çizin (veya `1080p` / `1440p` hazır şablonlarını kullanın).
3. **Motor:** Ücretsiz kullanım için `Google Translate`, API anahtarınız varsa `DeepL + Google` seçin. `DeepL (10)` sekmesinden 10 adede kadar anahtar eklenebilir; kota dolduğunda sıradaki anahtara veya Google'a otomatik geçer.
4. **Başlat:** Sağ alttaki `Başlat` butonuna basın.

Ekranda beliren çeviri metnini fareyle tutup istediğiniz yere sürükleyebilir, üzerinde fare tekerleğini çevirerek yazı boyutunu değiştirebilirsiniz. Ayarlar çalışma dizinindeki `config.json` dosyasına kaydedilir.

## Test Parametreleri

```powershell
.\target\release\x-sub.exe --game-window      # Örnek oyun altyazı penceresi açar
.\target\release\x-sub.exe --live-field-test  # Canlı pencere yakalama testi
.\target\release\x-sub.exe --test-emulator    # Otomatik OCR ve çeviri testi
.\target\release\x-sub.exe --benchmark        # Hız testi
```

## Lisans

MIT
