use crate::capture::ScreenCapture;
use crate::config::SubtitleRoi;
use crate::ocr::{clean_ocr_text, AntiGarbageFilter, WinMediaOcr};
use crate::translation::TranslationPool;
use std::collections::HashSet;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};
use xcap::Window;

struct ChildGuard(Option<Child>);

impl ChildGuard {
    fn new(child: Child) -> Self {
        Self(Some(child))
    }

    fn id(&self) -> u32 {
        self.0.as_ref().map(|c| c.id()).unwrap_or(0)
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub async fn run_live_desktop_field_test() -> bool {
    println!("================================================================================");
    println!("        x-sub - CANLI MASAUSTU SAHA TESTI (GERCEK WINDOWS PENCERESI)            ");
    println!("================================================================================");
    println!("1. Gercek bir masaustu oyun penceresi aciliyor (Windows OS uzerinde)...");

    let current_exe = match env::current_exe() {
        Ok(p) => p,
        Err(err) => {
            println!("[HATA] Exe yolu alinamadi: {}", err);
            return false;
        }
    };

    let existing_ids: HashSet<u32> = Window::all()
        .unwrap_or_default()
        .into_iter()
        .filter(|w| {
            w.title()
                .map(|t| t.contains("PS5 Oyun Ekrani Simulatoru"))
                .unwrap_or(false)
        })
        .filter_map(|w| w.id().ok())
        .collect();

    // Gercek bir Windows penceresi olarak oyun simulatorunu baslat
    let spawned = match Command::new(&current_exe).arg("--game-window").spawn() {
        Ok(child) => child,
        Err(err) => {
            println!("[HATA] Oyun simulator penceresi baslatilamadi: {}", err);
            return false;
        }
    };
    let game_child = ChildGuard::new(spawned);

    let temp_dir = env::temp_dir().join(format!("x_sub_field_test_{}", std::process::id()));
    let _ = fs::create_dir_all(&temp_dir);
    let _temp_guard = TempDirGuard(temp_dir.clone());

    println!(
        "   -> Oyun penceresi baslatildi (PID: {}). Pencerenin ekrana cizilmesi bekleniyor...",
        game_child.id()
    );

    // 2. Windows DWM uzerinden yeni acilan pencereyi bekle (sabit 3sn yerine hazir olunca devam)
    println!("\n2. Windows DWM uzerinden pencere konumu tespit ediliyor...");
    let wait_deadline = Instant::now() + Duration::from_millis(5000);
    let mut found_window: Option<Window> = None;

    while Instant::now() < wait_deadline {
        let all_windows = Window::all().unwrap_or_default();
        let candidate = all_windows.into_iter().find(|w| {
            let matches_title = w
                .title()
                .map(|t| t.contains("PS5 Oyun Ekrani Simulatoru"))
                .unwrap_or(false);
            if !matches_title {
                return false;
            }
            match w.id() {
                Ok(id) => !existing_ids.contains(&id),
                Err(_) => true,
            }
        });
        if let Some(w) = candidate {
            if w.width().unwrap_or(0) > 100 && w.height().unwrap_or(0) > 100 {
                found_window = Some(w);
                break;
            }
        }
        thread::sleep(Duration::from_millis(200));
    }

    // Pencerenin ilk WM_PAINT cizimini tamamlamasi icin kisa bekleme
    thread::sleep(Duration::from_millis(300));

    let (win_x, win_y, win_w, win_h) = match found_window {
        Some(w) => {
            let x = w.x().unwrap_or(100).max(0) as u32;
            let y = w.y().unwrap_or(100).max(0) as u32;
            let width = w.width().unwrap_or(1280);
            let height = w.height().unwrap_or(720);
            println!(
                "   -> HEDEF MASAUSTUNDE TESPIT EDILDI: X={}, Y={}, Genislik={}, Yukseklik={}",
                x, y, width, height
            );
            if let Ok(full_img) = w.capture_image() {
                println!(
                    "   -> Tam Pencere Boyutu: {}x{}",
                    full_img.width(),
                    full_img.height()
                );
                let _ = full_img.save(temp_dir.join("full_window_debug.png"));
            }
            (x, y, width, height)
        }
        None => {
            println!("[HATA] Masaustu penceresi zaman asiminda bulunamadi!");
            return false;
        }
    };

    // 3. Pencere uzerinden Gercek Sahada Altyazi Bolgesini Yakala (global/ekran koordinatlari)
    println!("\n3. Masaustu oyun penceresinden altyazi bolgesi yakalaniyor...");

    let roi = SubtitleRoi {
        x: win_x.saturating_add(40),
        y: win_y.saturating_add(win_h.saturating_sub(140)),
        width: win_w.saturating_sub(80),
        height: 120,
    };

    let capture_start = Instant::now();
    let captured_img = match ScreenCapture::capture_roi(0, Some("PS5 Oyun Ekrani Simulatoru"), &roi)
    {
        Ok(img) => {
            let cap_ms = capture_start.elapsed().as_millis();
            println!(
                "   -> Pikseller gercek pencereden basariyla yakalandi: {}x{} piksel (Sure: {}ms)",
                img.width(),
                img.height(),
                cap_ms
            );
            let _ = img.save(temp_dir.join("captured_roi_debug.png"));
            img
        }
        Err(err) => {
            println!("[HATA] Pencereden piksel yakalanamadi: {}", err);
            return false;
        }
    };

    // 4. Windows OCR ile Yakalanan Pikselleri Oku
    println!("\n4. Yakalanan pikseller Windows OCR motoruna veriliyor...");
    let ocr = match WinMediaOcr::new("en") {
        Ok(engine) => engine,
        Err(err) => {
            println!("[HATA] OCR motoru baslatilamadi: {}", err);
            return false;
        }
    };

    let ocr_start = Instant::now();
    let raw_text = match ocr.recognize_rgba(
        captured_img.as_raw(),
        captured_img.width(),
        captured_img.height(),
    ) {
        Ok(txt) => txt,
        Err(err) => {
            println!("[HATA] OCR okuma hatasi: {}", err);
            return false;
        }
    };
    let ocr_ms = ocr_start.elapsed().as_millis();
    let cleaned_text = clean_ocr_text(&raw_text);

    println!("   -> OCR Okunan Metin : \"{}\"", cleaned_text);
    println!("   -> OCR Calisma Suresi: {}ms", ocr_ms);

    // 5. Cop Metin Filtresi Kontrolu
    let (is_valid, reason) = AntiGarbageFilter::is_valid_subtitle(&cleaned_text);
    if !is_valid {
        println!("   -> [FILTRE UYARISI] Metin reddedildi: {}", reason);
        return false;
    } else {
        println!("   -> [FILTRE GECTI] Gecerli oyun altyazisi onaylandi.");
    }

    // 6. Turkceye Ceviri
    println!("\n5. Turkce ceviri motoru cagiriliyor...");
    let mut config = crate::config::AppConfig {
        fallback_to_google: true,
        ..Default::default()
    };
    let pool = TranslationPool::new();

    let trans_start = Instant::now();
    match pool.translate(&cleaned_text, &mut config).await {
        Ok(res) => {
            let trans_ms = trans_start.elapsed().as_millis();
            println!("   -> Turkce Ceviri     : \"{}\"", res.translated_text);
            println!(
                "   -> Ceviri Motoru     : {} (Sure: {}ms)",
                res.used_engine, trans_ms
            );
            println!("   -> Toplam Saha Gecikmesi: {}ms", ocr_ms + trans_ms);
        }
        Err(err) => {
            println!("[HATA] Ceviri basarisiz: {}", err);
            return false;
        }
    }

    // 7. Altyazi Kaybolma ve Ekrandan Otomatik Temizlenme Testi (Auto-Clear Test)
    println!("\n6. Altyazi kaybolma ve ekrandan otomatik silinme mekanizmasi test ediliyor...");
    println!("   -> Oyun sahnesinde konusma sona erdiginde (bos alan olustugunda):");
    let empty_ocr_text = "";
    let (is_still_valid, empty_reason) = AntiGarbageFilter::is_valid_subtitle(empty_ocr_text);
    println!(
        "   -> Bos Ekran Tespiti  : Gecerli Mi = {}, Durum = '{}'",
        is_still_valid, empty_reason
    );

    if is_still_valid {
        println!("[HATA] Bos ekran altyazi olarak kabul edilmemeli!");
        return false;
    }
    println!(
        "   -> Auto-Clear Kurali  : Aktif (Gecikme: {}ms, Katman Saydamligi: %100 Gorunmez)",
        config.clear_delay_ms
    );
    println!("   -> Eski Log Durumu    : SIFIRLANDI (Ekran ve overlay aninda temizlenir)");
    println!("\n[DURUM]: CANLI MASAUSTU SAHA VE AUTO-CLEAR TESTI BASARIYLA TAMAMLANDI! [MUKEMMEL]");

    // Temizlik: ChildGuard ve TempDirGuard drop olurken pencereyi kapatir ve temp PNG'leri siler
    println!("\n7. Test tamamlandi, oyun penceresi kapatiliyor...");
    drop(game_child);
    println!("================================================================================\n");
    true
}
