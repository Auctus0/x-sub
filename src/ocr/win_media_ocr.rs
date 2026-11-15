use windows::core::HSTRING;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;

#[derive(Debug, Clone)]
pub struct OcrWordBox {
    pub text: String,
    pub x: f32,
    pub y: f32,
    #[allow(dead_code)]
    pub width: f32,
    pub height: f32,
}

/// Parcali/sutunlara bolunmus Windows OCR kelime kutularini dikey Y bandina gore
/// gercek okuma sirasinda (yukaridan asagiya, her satirda soldan saga) yeniden kurar.
pub fn reconstruct_lines_from_words(words: &[OcrWordBox]) -> String {
    let mut items: Vec<&OcrWordBox> = words.iter().filter(|w| !w.text.trim().is_empty()).collect();
    if items.is_empty() {
        return String::new();
    }

    items.sort_by(|a, b| {
        let cy_a = a.y + a.height.max(1.0) * 0.5;
        let cy_b = b.y + b.height.max(1.0) * 0.5;
        cy_a.total_cmp(&cy_b).then_with(|| a.x.total_cmp(&b.x))
    });

    struct RowGroup<'a> {
        center_y: f32,
        avg_h: f32,
        words: Vec<&'a OcrWordBox>,
    }

    let mut rows: Vec<RowGroup<'_>> = Vec::new();
    for w in items {
        let h = w.height.max(1.0);
        let cy = w.y + h * 0.5;

        let mut best_idx: Option<usize> = None;
        let mut best_dist = f32::MAX;
        for (idx, row) in rows.iter().enumerate() {
            let tol = row.avg_h.max(h).max(8.0) * 0.65;
            let dist = (cy - row.center_y).abs();
            if dist <= tol && dist < best_dist {
                best_dist = dist;
                best_idx = Some(idx);
            }
        }

        if let Some(idx) = best_idx {
            let row = &mut rows[idx];
            let n = row.words.len() as f32;
            row.center_y = (row.center_y * n + cy) / (n + 1.0);
            row.avg_h = (row.avg_h * n + h) / (n + 1.0);
            row.words.push(w);
        } else {
            rows.push(RowGroup {
                center_y: cy,
                avg_h: h,
                words: vec![w],
            });
        }
    }

    rows.sort_by(|a, b| a.center_y.total_cmp(&b.center_y));

    let mut reconstructed = Vec::with_capacity(rows.len());
    for mut row in rows {
        row.words.sort_by(|a, b| a.x.total_cmp(&b.x));
        let line_text = row
            .words
            .into_iter()
            .map(|w| w.text.trim())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !line_text.is_empty() {
            reconstructed.push(line_text);
        }
    }

    reconstructed.join("\n")
}

pub struct WinMediaOcr {
    engine: OcrEngine,
    #[allow(dead_code)]
    current_lang: String,
}

impl WinMediaOcr {
    /// Sistemde mevcut OCR dillerini listeler (orn: ["en-US", "tr"])
    pub fn get_available_languages() -> Vec<String> {
        let mut list = Vec::new();
        if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
            if let Ok(size) = langs.Size() {
                for i in 0..size {
                    if let Ok(lang) = langs.GetAt(i) {
                        if let Ok(tag) = lang.LanguageTag() {
                            list.push(tag.to_string());
                        }
                    }
                }
            }
        }
        list
    }

    fn select_language_tag(available: &[String], preferred_lang: &str) -> Option<String> {
        let pref = preferred_lang.trim().to_lowercase();
        if !pref.is_empty() {
            // 1. Tam eslesme (orn: "en-GB", "tr-TR", "ja")
            if let Some(exact) = available.iter().find(|tag| tag.to_lowercase() == pref) {
                return Some(exact.clone());
            }
            // 2. "en" istendiyse varsa "en-US", yoksa diger "en-*" lehcelerini sec
            if pref == "en" {
                if let Some(en_us) = available.iter().find(|tag| tag.to_lowercase() == "en-us") {
                    return Some(en_us.clone());
                }
            }
            // 3. Onek eslesmesi (orn: "tr" -> "tr-TR", "fr" -> "fr-FR")
            if let Some(prefix) = available
                .iter()
                .find(|tag| tag.to_lowercase().starts_with(&pref))
            {
                return Some(prefix.clone());
            }
        }
        // 4. Yedek olarak en-US
        available
            .iter()
            .find(|tag| tag.to_lowercase() == "en-us")
            .cloned()
    }

    /// Belirtilen dil kodu icin (orn: "en" veya "en-US") OCR motorunu baslatir.
    /// Eger bulunamazsa sistem profil diline veya mevcut ilk dile duser.
    pub fn new(preferred_lang: &str) -> Result<Self, String> {
        let available = Self::get_available_languages();
        if available.is_empty() {
            return Err("Sistemde yuklu hicbir Windows OCR dil paketi bulunamadi.".to_string());
        }

        let matched_tag = Self::select_language_tag(&available, preferred_lang);

        let engine = if let Some(tag) = &matched_tag {
            let hstring = HSTRING::from(tag.as_str());
            let lang = Language::CreateLanguage(&hstring)
                .map_err(|e| format!("Dil olusturulamadi ({}): {:?}", tag, e))?;
            OcrEngine::TryCreateFromLanguage(&lang)
                .map_err(|e| format!("OCR motoru olusturulamadi ({}): {:?}", tag, e))?
        } else {
            // Sistemde Ingilizce OCR yoksa profil dilinden degil, direkt en-US olusturmayi dene
            let en_str = HSTRING::from("en-US");
            if let Ok(en_lang) = Language::CreateLanguage(&en_str) {
                if let Ok(eng) = OcrEngine::TryCreateFromLanguage(&en_lang) {
                    eng
                } else {
                    OcrEngine::TryCreateFromUserProfileLanguages()
                        .map_err(|e| format!("Profil diliyle OCR olusturulamadi: {:?}", e))?
                }
            } else {
                OcrEngine::TryCreateFromUserProfileLanguages()
                    .map_err(|e| format!("Profil diliyle OCR olusturulamadi: {:?}", e))?
            }
        };

        let current_lang = matched_tag.unwrap_or_else(|| {
            if let Ok(lang) = engine.RecognizerLanguage() {
                lang.LanguageTag()
                    .map(|t| t.to_string())
                    .unwrap_or_else(|_| "Bilinmeyen".to_string())
            } else {
                "Bilinmeyen".to_string()
            }
        });

        Ok(Self {
            engine,
            current_lang,
        })
    }

    pub fn current_language(&self) -> &str {
        &self.current_lang
    }

    /// RGBA formatindaki ham piksel tamponunu okuyup metin dondurur.
    pub fn recognize_rgba(
        &self,
        rgba_pixels: &[u8],
        width: u32,
        height: u32,
    ) -> Result<String, String> {
        if width == 0 || height == 0 || rgba_pixels.is_empty() {
            return Ok(String::new());
        }

        let expected_len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "Goruntu piksel tampon boyutu tasti".to_string())?;
        if rgba_pixels.len() != expected_len {
            return Err(format!(
                "RGBA tampon boyutu uyusmuyor: beklenen {} bayt, gelen {} bayt ({}x{})",
                expected_len,
                rgba_pixels.len(),
                width,
                height
            ));
        }

        let w_i32 =
            i32::try_from(width).map_err(|_| "Goruntu genisligi i32 sinirini asiyor".to_string())?;
        let h_i32 = i32::try_from(height)
            .map_err(|_| "Goruntu yuksekligi i32 sinirini asiyor".to_string())?;

        if let Ok(max_dim) = OcrEngine::MaxImageDimension() {
            if width > max_dim || height > max_dim {
                return Err(format!(
                    "Goruntu boyutu Windows OCR sinirini ({}px) asiyor: {}x{}",
                    max_dim, width, height
                ));
            }
        }

        // RGBA -> BGRA donusumu (Windows SoftwareBitmap Bgra8 formatini tercih eder)
        let mut bgra_pixels = Vec::with_capacity(rgba_pixels.len());
        #[allow(clippy::chunks_exact_to_as_chunks)]
        for chunk in rgba_pixels.chunks_exact(4) {
            bgra_pixels.push(chunk[2]); // B
            bgra_pixels.push(chunk[1]); // G
            bgra_pixels.push(chunk[0]); // R
            bgra_pixels.push(chunk[3]); // A
        }

        let writer = DataWriter::new().map_err(|e| format!("DataWriter hatasi: {:?}", e))?;
        writer
            .WriteBytes(&bgra_pixels)
            .map_err(|e| format!("Byte yazma hatasi: {:?}", e))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| format!("Buffer detach hatasi: {:?}", e))?;

        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Bgra8,
            w_i32,
            h_i32,
        )
        .map_err(|e| format!("SoftwareBitmap olusturulamadi: {:?}", e))?;

        let async_op = self
            .engine
            .RecognizeAsync(&bitmap)
            .map_err(|e| format!("RecognizeAsync cagirisi basarisiz: {:?}", e))?;

        // Senkron bloklayarak sonucu al (Arka plan is parcaciginda calisir)
        let ocr_result = async_op
            .get()
            .map_err(|e| format!("OCR sonucu alinamadi: {:?}", e))?;

        let mut words = Vec::new();
        if let Ok(lines) = ocr_result.Lines() {
            let line_count = lines.Size().unwrap_or(0);
            for li in 0..line_count {
                if let Ok(line) = lines.GetAt(li) {
                    if let Ok(line_words) = line.Words() {
                        let word_count = line_words.Size().unwrap_or(0);
                        for wi in 0..word_count {
                            if let Ok(word) = line_words.GetAt(wi) {
                                if let (Ok(w_text), Ok(rect)) = (word.Text(), word.BoundingRect())
                                {
                                    words.push(OcrWordBox {
                                        text: w_text.to_string(),
                                        x: rect.X,
                                        y: rect.Y,
                                        width: rect.Width,
                                        height: rect.Height,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        if !words.is_empty() {
            let reconstructed = reconstruct_lines_from_words(&words);
            if !reconstructed.is_empty() {
                return Ok(reconstructed);
            }
        }

        let text = ocr_result
            .Text()
            .map_err(|e| format!("OCR metin okuma hatasi: {:?}", e))?;

        Ok(text.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_select_language_tag_prefers_requested_language() {
        let available = vec![
            "en-US".to_string(),
            "en-GB".to_string(),
            "tr-TR".to_string(),
            "ja-JP".to_string(),
        ];

        assert_eq!(
            WinMediaOcr::select_language_tag(&available, "tr").as_deref(),
            Some("tr-TR")
        );
        assert_eq!(
            WinMediaOcr::select_language_tag(&available, "en-GB").as_deref(),
            Some("en-GB")
        );
        assert_eq!(
            WinMediaOcr::select_language_tag(&available, "en").as_deref(),
            Some("en-US")
        );
        assert_eq!(
            WinMediaOcr::select_language_tag(&available, "de").as_deref(),
            Some("en-US")
        );
    }

    #[test]
    fn test_reconstruct_lines_from_words_fixes_column_split_multiline() {
        // Simulates Windows OCR returning left column lines first (y=60, y=97, y=137)
        // followed by right column lines (y=22, y=60, y=97, y=137, y=176).
        let words = vec![
            OcrWordBox {
                text: "SONY".to_string(),
                x: 166.0,
                y: 60.0,
                width: 40.0,
                height: 12.0,
            },
            OcrWordBox {
                text: "AND".to_string(),
                x: 114.0,
                y: 97.0,
                width: 35.0,
                height: 13.0,
            },
            OcrWordBox {
                text: "IS".to_string(),
                x: 59.0,
                y: 137.0,
                width: 18.0,
                height: 13.0,
            },
            OcrWordBox {
                text: "TOO".to_string(),
                x: 122.0,
                y: 137.0,
                width: 34.0,
                height: 13.0,
            },
            OcrWordBox {
                text: "WAY".to_string(),
                x: 81.0,
                y: 138.0,
                width: 35.0,
                height: 12.0,
            },
            // Right column arrived afterwards in OcrResult::Lines()
            OcrWordBox {
                text: "READY".to_string(),
                x: 700.0,
                y: 22.0,
                width: 50.0,
                height: 12.0,
            },
            OcrWordBox {
                text: "ALL".to_string(),
                x: 786.0,
                y: 22.0,
                width: 30.0,
                height: 13.0,
            },
            OcrWordBox {
                text: "AT".to_string(),
                x: 760.0,
                y: 22.0,
                width: 20.0,
                height: 12.0,
            },
            OcrWordBox {
                text: "GAMES".to_string(),
                x: 811.0,
                y: 60.0,
                width: 55.0,
                height: 12.0,
            },
            OcrWordBox {
                text: "YOUR".to_string(),
                x: 759.0,
                y: 59.0,
                width: 45.0,
                height: 13.0,
            },
            OcrWordBox {
                text: "GOLD".to_string(),
                x: 876.0,
                y: 97.0,
                width: 44.0,
                height: 13.0,
            },
            OcrWordBox {
                text: "SUPPORT".to_string(),
                x: 901.0,
                y: 137.0,
                width: 65.0,
                height: 13.0,
            },
            OcrWordBox {
                text: "YOU".to_string(),
                x: 653.0,
                y: 176.0,
                width: 34.0,
                height: 12.0,
            },
            OcrWordBox {
                text: "DECIDE.".to_string(),
                x: 695.0,
                y: 176.0,
                width: 60.0,
                height: 13.0,
            },
        ];

        let out = reconstruct_lines_from_words(&words);
        assert_eq!(
            out,
            "READY AT ALL\nSONY YOUR GAMES\nAND GOLD\nIS WAY TOO SUPPORT\nYOU DECIDE."
        );
    }
}
