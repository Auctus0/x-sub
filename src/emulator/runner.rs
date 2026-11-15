use crate::config::AppConfig;
use crate::emulator::{get_standard_game_scenes, GameScene, GameScreenRenderer};
use crate::ocr::{
    calculate_text_similarity, clean_ocr_text, sanitize_turkish_translation, AntiGarbageFilter,
    WinMediaOcr,
};
use crate::translation::TranslationPool;
use std::time::{Duration, Instant};

fn offline_mock_translate(scene: &GameScene, cleaned_ocr: &str) -> Result<(String, &'static str), String> {
    if cleaned_ocr.trim().is_empty() {
        return Err("Bos OCR metni".to_string());
    }
    let sanitized = sanitize_turkish_translation(scene.expected_turkish);
    Ok((sanitized, "Offline Mock"))
}

fn validate_scene_result(
    scene: &GameScene,
    cleaned_ocr: &str,
    translated: &str,
) -> Vec<String> {
    let similarity = calculate_text_similarity(cleaned_ocr, scene.english_dialog);
    let translated = translated.trim();
    let mut problems: Vec<String> = Vec::new();
    if similarity < 0.90 {
        problems.push(format!("OCR benzerligi dusuk ({:.2} < 0.90)", similarity));
    }
    if translated.is_empty() {
        problems.push("ceviri bos".to_string());
    }
    if translated.contains('\u{FFFD}') {
        problems.push("ceviride bozuk karakter var".to_string());
    }
    if translated.eq_ignore_ascii_case(scene.english_dialog) {
        problems.push("ceviri orijinalle ayni (cevrilmemis)".to_string());
    }
    problems
}

/// Tum sahneler gercekten dogrulanirsa `true` doner (OCR benzerligi + ceviri sagligi).
/// `live_translate == false` iken canli aga bagimli olmayan offline/mock ceviri kullanir.
pub async fn run_automated_emulator_test(live_translate: bool) -> bool {
    println!("================================================================================");
    println!("          x-sub - OYUN EMULATORU VE GERCEK ZAMANLI DOGRULAMA TESTI              ");
    println!("================================================================================");
    println!(
        "Mod: {} | Populer oyunlardan alinan farkli sahneler uzerinde uctan uca test yapiliyor:\n",
        if live_translate {
            "CANLI CEVIRI (--live)"
        } else {
            "OFFLINE / MOCK CEVIRI (varsayilan)"
        }
    );

    let renderer = GameScreenRenderer::new();
    if !renderer.has_font() {
        println!("[HATA] Sistem fontu bulunamadigi icin emulator testi baslatilamadi.");
        return false;
    }

    let scenes = get_standard_game_scenes();
    let mut config = AppConfig::load();
    config.fallback_to_google = true;

    let pool = TranslationPool::new();

    // OCR motorunu baslat
    let ocr = match WinMediaOcr::new("en") {
        Ok(engine) => engine,
        Err(err) => {
            println!("[HATA] Windows OCR motoru baslatilamadi: {}", err);
            return false;
        }
    };
    println!("Windows OCR Motoru Hazir: {}\n", ocr.current_language());

    let mut passed_count = 0;
    let total_scenes = scenes.len();

    for (index, scene) in scenes.iter().enumerate() {
        println!(
            "--------------------------------------------------------------------------------"
        );
        println!(
            "[SAHNE {}/{}] Oyun: {} | Karakter: {}",
            index + 1,
            total_scenes,
            scene.game_name,
            scene.character
        );
        println!("   [Orijinal Metin]     : \"{}\"", scene.english_dialog);

        // 1. Kareyi Emulasyonda Uret
        let frame = match renderer.try_render_scene(scene) {
            Ok(img) => img,
            Err(err) => {
                println!("   [RENDER HATASI]      : {}", err);
                println!("   [DURUM]              : BASARISIZ [FAIL]");
                continue;
            }
        };

        // 2. OCR ile Oku
        let t_ocr = Instant::now();
        let raw_ocr = match ocr.recognize_rgba(frame.as_raw(), frame.width(), frame.height()) {
            Ok(txt) => txt,
            Err(err) => {
                println!("   [OCR HATASI]         : {}", err);
                println!("   [DURUM]              : BASARISIZ [FAIL]");
                continue;
            }
        };
        let ocr_ms = t_ocr.elapsed().as_millis();
        let cleaned_ocr = clean_ocr_text(&raw_ocr);

        println!(
            "   [OCR Algilanan]      : \"{}\" (Sure: {}ms)",
            cleaned_ocr, ocr_ms
        );

        // 3. Cop ve Halusinasyon Filtresi Kontrolu
        let (is_valid, reason) = AntiGarbageFilter::is_valid_subtitle(&cleaned_ocr);
        if !is_valid {
            println!(
                "   [FILTRE REDDETTI]    : Guvensiz/Cop metin tespit edildi: {}",
                reason
            );
            println!("   [DURUM]              : BASARISIZ [FAIL] (gecerli altyazi reddedildi)");
            continue;
        }

        // 4. Turkceye Cevir (Offline Mock veya Canli)
        let t_trans = Instant::now();
        let trans_outcome: Result<(String, String), String> = if live_translate {
            if index > 0 {
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            pool.translate(&cleaned_ocr, &mut config)
                .await
                .map(|r| (r.translated_text, r.used_engine))
        } else {
            offline_mock_translate(scene, &cleaned_ocr)
                .map(|(txt, eng)| (txt, eng.to_string()))
        };

        match trans_outcome {
            Ok((translated_text, used_engine)) => {
                let trans_ms = t_trans.elapsed().as_millis();
                println!("   [Turkce Ceviri]      : \"{}\"", translated_text);
                println!(
                    "   [Ceviri Motoru]      : {} (Sure: {}ms)",
                    used_engine, trans_ms
                );
                println!("   [Beklenen Turkce Anlam]: \"{}\"", scene.expected_turkish);

                let similarity = calculate_text_similarity(&cleaned_ocr, scene.english_dialog);
                let problems = validate_scene_result(scene, &cleaned_ocr, &translated_text);
                println!("   [OCR Benzerlik]      : {:.2}", similarity);
                if problems.is_empty() {
                    println!("   [DURUM]              : BASARILI [OK]");
                    passed_count += 1;
                } else {
                    println!(
                        "   [DURUM]              : BASARISIZ [FAIL] ({})",
                        problems.join("; ")
                    );
                }
            }
            Err(err) => {
                println!("   [CEVIRI HATASI]      : {}", err);
                println!("   [DURUM]              : BASARISIZ [FAIL]");
            }
        }
    }

    // Ek negatif dogrulama: Bos metin / cop filtre reddi
    let (empty_valid, _) = AntiGarbageFilter::is_valid_subtitle("");
    if empty_valid {
        println!("[HATA] Bos altyazi cop filtresinden gecti!");
        return false;
    }

    println!("================================================================================");
    println!("                             TEST RAPORU SONUCU                                 ");
    println!("================================================================================");
    println!("Toplam Test Edilen Sahne: {}", total_scenes);
    println!(
        "Basarili Sahne Sayisi   : {} / {}",
        passed_count, total_scenes
    );
    if passed_count == total_scenes {
        println!("SONUC: TUM SAHNELER DOGRULANDI [OK]");
    } else {
        println!("SONUC: BAZI SAHNELER DOGRULANAMADI [FAIL]");
    }
    println!("================================================================================\n");
    passed_count == total_scenes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_offline_mock_translate_all_scenes_valid() {
        let scenes = get_standard_game_scenes();
        for scene in &scenes {
            let (translated, engine) =
                offline_mock_translate(scene, scene.english_dialog).expect("mock ceviri basarili olmali");
            assert_eq!(engine, "Offline Mock");
            let problems = validate_scene_result(scene, scene.english_dialog, &translated);
            assert!(
                problems.is_empty(),
                "Sahne dogrulama hatasi ({}): {:?}",
                scene.game_name,
                problems
            );
        }
    }

    #[test]
    fn test_validate_scene_result_detects_failures() {
        let scenes = get_standard_game_scenes();
        let scene = &scenes[0];

        assert!(!validate_scene_result(scene, "wrong text", "Turkce").is_empty());
        assert!(!validate_scene_result(scene, scene.english_dialog, "").is_empty());
        assert!(!validate_scene_result(scene, scene.english_dialog, "abc\u{FFFD}").is_empty());
        assert!(!validate_scene_result(scene, scene.english_dialog, scene.english_dialog).is_empty());
    }
}
