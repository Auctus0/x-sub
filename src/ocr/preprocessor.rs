use image::RgbaImage;

/// Iki goruntu arasindaki degisim oranini hesaplar (0.0 - 1.0 arasi).
/// Eger degisim esigin altindaysa gereksiz yere OCR calistirilmaz.
pub fn calculate_image_diff(prev: &RgbaImage, curr: &RgbaImage, threshold: f32) -> (bool, f32) {
    if prev.width() != curr.width() || prev.height() != curr.height() {
        return (true, 1.0);
    }

    let total_pixels = (prev.width() as u64) * (prev.height() as u64);
    if total_pixels == 0 {
        return (false, 0.0);
    }

    let prev_raw = prev.as_raw();
    let curr_raw = curr.as_raw();

    let mut diff_count = 0usize;
    let mut sampled_pixels = 0usize;
    let stride = 4 * 2; // Her 2 pikselde bir ornekleme (performans optimizasyonu)

    for i in (0..prev_raw.len()).step_by(stride) {
        if i + 3 < prev_raw.len() && i + 3 < curr_raw.len() {
            sampled_pixels += 1;
            let dr = (prev_raw[i] as i32 - curr_raw[i] as i32).abs();
            let dg = (prev_raw[i + 1] as i32 - curr_raw[i + 1] as i32).abs();
            let db = (prev_raw[i + 2] as i32 - curr_raw[i + 2] as i32).abs();

            if dr > 30 || dg > 30 || db > 30 {
                diff_count += 1;
            }
        }
    }

    if sampled_pixels == 0 {
        return (false, 0.0);
    }

    let diff_ratio = (diff_count as f32 / sampled_pixels as f32).min(1.0);

    (diff_ratio >= threshold, diff_ratio)
}

/// Windows OCR motorunun oyun arka plani parazitlerinden urettigi Almanca/Fransizca/Ispanyolca
/// aksanli harfleri (ä, ß, é, ñ, vb.) temiz Ingilizce ASCII karsiliklarina donusturur.
pub fn normalize_english_ocr_char(c: char) -> Option<char> {
    match c {
        'a'..='z' | 'A'..='Z' | '0'..='9' => Some(c),
        ' ' | '.' | ',' | '!' | '?' | '\'' | '"' | '-' | ':' | ';' | '(' | ')' | '/' => Some(c),
        '’' | '‘' | '`' | '´' => Some('\''),
        '“' | '”' | '«' | '»' => Some('"'),
        '—' | '–' => Some('-'),
        // Aksanli / umlaut harflerin Ingilizce ASCII karsiliklari (OCR halusinasyonu onleme)
        'ä' | 'á' | 'à' | 'â' | 'ã' | 'å' | 'æ' => Some('a'),
        'Ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Å' | 'Æ' => Some('A'),
        'ë' | 'é' | 'è' | 'ê' => Some('e'),
        'Ë' | 'É' | 'È' | 'Ê' => Some('E'),
        'ï' | 'í' | 'ì' | 'î' => Some('i'),
        'Ï' | 'Í' | 'Ì' | 'Î' => Some('I'),
        'ö' | 'ó' | 'ò' | 'ô' | 'õ' | 'ø' => Some('o'),
        'Ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ø' => Some('O'),
        'ü' | 'ú' | 'ù' | 'û' => Some('u'),
        'Ü' | 'Ú' | 'Ù' | 'Û' => Some('U'),
        'ñ' => Some('n'),
        'Ñ' => Some('N'),
        'ç' => Some('c'),
        'Ç' => Some('C'),
        'ý' | 'ÿ' => Some('y'),
        'Ý' | 'Ÿ' => Some('Y'),
        'ß' => Some('B'), // OCR genelde B harfini ß olarak yanlis okur
        _ => None,
    }
}

fn is_valid_alnum_game_token(core: &str) -> bool {
    let lower = core.to_ascii_lowercase();
    if lower.ends_with("st")
        || lower.ends_with("nd")
        || lower.ends_with("rd")
        || lower.ends_with("th")
        || lower.ends_with("am")
        || lower.ends_with("pm")
        || lower.ends_with('k')
        || lower.ends_with('m')
        || lower.ends_with('s')
        || lower.ends_with('d')
        || lower.ends_with("fps")
        || lower.ends_with("hz")
        || lower.ends_with("gb")
        || lower.ends_with("mb")
        || lower.ends_with("kb")
        || lower.ends_with("px")
    {
        // "1TA5", "a9b" gibi karma parazitleri disla: son eke kadar saf rakam veya harf+rakam olmasin
        let bytes = lower.as_bytes();
        let leading_digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
        if leading_digits > 0 && bytes[leading_digits..].iter().all(|b| b.is_ascii_alphabetic()) {
            return true;
        }
    }

    // Harf(ler) + Rakam(lar) bicimi: "PS5", "AK47", "M16", "C4", "MP4", "CO2", "v2"
    let alpha_prefix = core.bytes().take_while(|b| b.is_ascii_alphabetic()).count();
    if (1..=4).contains(&alpha_prefix)
        && alpha_prefix < core.len()
        && core.as_bytes()[alpha_prefix..]
            .iter()
            .all(|b| b.is_ascii_digit())
    {
        return true;
    }

    false
}

fn is_valid_compound_subtoken(part: &str) -> bool {
    if part.is_empty() || !part.chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let has_alpha = part.chars().any(|c| c.is_ascii_alphabetic());
    let has_digit = part.chars().any(|c| c.is_ascii_digit());
    if has_alpha && has_digit {
        is_valid_alnum_game_token(part)
    } else {
        true
    }
}

/// Kaynak dile gore OCR metnini temizler.
pub fn clean_ocr_text_for_lang(raw_text: &str, source_lang: &str) -> String {
    let is_english = source_lang.trim().is_empty()
        || source_lang
            .trim()
            .to_ascii_lowercase()
            .starts_with("en");

    if !is_english {
        return raw_text
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
    }

    clean_ocr_text(raw_text)
}

/// OCR sonrasi elde edilen Ingilizce metni temizler, yabanci/bozuk karakterleri ve
/// kenar parazit kelimelerini ayiklar.
pub fn clean_ocr_text(raw_text: &str) -> String {
    // Eger metinde acikca Turkce'ye ozgu harfler varsa (ı, ş, ğ, İ), AntiGarbageFilter'in
    // bunu yakalayabilmesi icin oldugu gibi birak!
    if raw_text
        .chars()
        .any(|c| matches!(c, 'ı' | 'ş' | 'Ş' | 'ğ' | 'Ğ' | 'İ'))
    {
        return raw_text
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
    }

    let mut cleaned_lines = Vec::new();

    for line in raw_text.lines() {
        // 1. Karakter bazinda Ingilizce ASCII normalizasyonu (Almanca ä, ö, ü, ß vb. temizlenir)
        let mut ascii_line = String::with_capacity(line.len());
        for ch in line.chars() {
            if ch == '…' {
                ascii_line.push_str("...");
            } else if let Some(mapped) = normalize_english_ocr_char(ch) {
                ascii_line.push(mapped);
            } else if ch.is_whitespace() {
                ascii_line.push(' ');
            }
        }

        let trimmed = ascii_line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Cok kisa ve anlamsiz tek/iki karakterli parazit satirlari ele (ornegin '|', '.', '_a')
        // ancak "I?", "A!", "OK", "No" gibi gecerli kisa satirlari koru.
        if trimmed.len() <= 2 && trimmed.starts_with(|c: char| !c.is_ascii_alphanumeric()) {
            continue;
        }

        // 2. Kelime bazinda filtreleme: Oyun arka planindan (doku, agac, tabela, mini-harita)
        // yanlislikla okunan anlamsiz karakter dizilerini ("xqz", "1a#", vb.) ayikla
        let mut valid_words = Vec::new();
        for raw_word in trimmed.split_whitespace() {
            let core = raw_word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
            if core.is_empty() {
                continue;
            }

            // Tek harfli kelimelerde kucuk harf gurultulerini ("x", "y", "z", "q") ele,
            // ancak "I", "a", "A", rakamlar ve tus/derece harflerini ("Press X", "Plan B") koru.
            if core.len() == 1 {
                let ch = core.chars().next().unwrap();
                if !matches!(ch, 'A'..='Z' | 'a' | '0'..='9') {
                    continue;
                }
            }

            // Icinde hic sesli harf olmayan 4+ harfli kucuk/karma sessiz yiginlarini ("strk", "bcdf") at;
            // ancak buyuk harf kisaltmalari ("CTRL", "HDMI", "M.C.P.D.") ve bilinen seslenmeleri ("shhh", "hmmm", "psst") koru.
            let has_vowel = core
                .chars()
                .any(|c| matches!(c.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u' | 'y'));
            let has_digit = core.chars().any(|c| c.is_ascii_digit());
            let all_digits = has_digit
                && core
                    .chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '/' | '-' | '.' | ':' | ','));
            let has_alpha = core.chars().any(|c| c.is_ascii_alphabetic());
            let all_upper = has_alpha
                && core
                    .chars()
                    .filter(|c| c.is_ascii_alphabetic())
                    .all(|c| c.is_ascii_uppercase());
            let lower_core = core.to_ascii_lowercase();
            let is_interjection = matches!(
                lower_core.as_str(),
                "shh" | "shhh" | "shhhh" | "hmm" | "hmmm" | "hmmmm" | "psst" | "brrr" | "grrr"
                    | "zzzz"
            );
            if core.len() >= 4 && !has_vowel && !all_digits && !all_upper && !is_interjection {
                continue;
            }

            // Hem harf hem rakam karisik anlamsiz parazitleri ("1TA5", "a9b") ele,
            // gecerli oyun/zaman terimlerine ("PS5", "PS5/PS4", "24/7", "3D", "90s", "5th", "9am") izin ver.
            let is_compound_valid = (core.contains('/') || core.contains('-'))
                && core.split(['/', '-']).all(is_valid_compound_subtoken);
            if has_alpha
                && has_digit
                && !is_valid_alnum_game_token(core)
                && !is_compound_valid
            {
                continue;
            }

            valid_words.push(raw_word);
        }

        if !valid_words.is_empty() {
            cleaned_lines.push(valid_words.join(" "));
        }
    }

    cleaned_lines.join(" ")
}

fn decode_numeric_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("&#") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find(';') {
            let code_str = &after[..end];
            let parsed = if let Some(hex) = code_str
                .strip_prefix('x')
                .or_else(|| code_str.strip_prefix('X'))
            {
                u32::from_str_radix(hex, 16).ok()
            } else {
                code_str.parse::<u32>().ok()
            };
            if let Some(ch) = parsed.and_then(char::from_u32) {
                out.push(ch);
                rest = &after[end + 1..];
                continue;
            }
        }
        out.push_str("&#");
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Ceviri motorlarindan (Google / DeepL) donen Turkce metindeki bozuk HTML karakterlerini,
/// sifir genislikli bosluklari (\u{200B}) ve yabanci parazitleri temizler.
pub fn sanitize_turkish_translation(text: &str) -> String {
    let stripped = text
        .replace(['\u{200B}', '\u{200C}', '\u{200D}', '\u{FEFF}'], "")
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&#x27;", "'")
        .replace("&#X27;", "'")
        .replace("&ldquo;", "\"")
        .replace("&rdquo;", "\"")
        .replace("&lsquo;", "'")
        .replace("&rsquo;", "'")
        .replace("&hellip;", "...")
        .replace("&ndash;", "-")
        .replace("&mdash;", "-")
        .replace("&lt;", "<")
        .replace("&gt;", ">");

    // Sayisal varliklari coz ve `&amp;` cozumunu EN SON yap (cift cozulmeyi onler: &amp;lt; -> &lt;)
    let s = decode_numeric_html_entities(&stripped).replace("&amp;", "&");

    // Eger ceviri icinde Almanca/yabanci bozuk harfler kaldiysa Turkce/ASCII karsiligina cevir
    // (Turkce'deki 'â' / 'Â' duzeltme isaretlerini koru!)
    let s: String = s
        .chars()
        .map(|c| match c {
            'ä' | 'á' | 'à' => 'a',
            'Ä' | 'Á' | 'À' => 'A',
            'ë' | 'é' | 'è' => 'e',
            'Ë' | 'É' | 'È' => 'E',
            'ß' => 's',
            _ => c,
        })
        .collect();

    // Satir sonlarini koruyarak her satirdaki fazla yatay bosluklari temizle
    s.lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn test_clean_ocr_text() {
        let raw = "   | \nHello   World!  \n   _   \n  This is   a test. ";
        let cleaned = clean_ocr_text(raw);
        assert_eq!(cleaned, "Hello World! This is a test.");
    }

    #[test]
    fn test_clean_german_and_accented_ocr_glitches() {
        let glitchy = "Wäke üp, Sämurai! ßetween y z";
        let cleaned = clean_ocr_text(glitchy);
        assert_eq!(cleaned, "Wake up, Samurai! Between");
    }

    #[test]
    fn test_sanitize_turkish_translation() {
        let raw_tr = "Üzgün\u{200b} \u{200b}olma. &quot;Daha iyi ol.&quot;";
        let clean_tr = sanitize_turkish_translation(raw_tr);
        assert_eq!(clean_tr, "Üzgün olma. \"Daha iyi ol.\"");
    }

    #[test]
    fn test_calculate_image_diff_identical() {
        let img1 = RgbaImage::from_pixel(100, 50, Rgba([20, 20, 20, 255]));
        let img2 = RgbaImage::from_pixel(100, 50, Rgba([20, 20, 20, 255]));
        let (changed, diff) = calculate_image_diff(&img1, &img2, 0.05);
        assert!(!changed);
        assert_eq!(diff, 0.0);
    }

    #[test]
    fn test_calculate_image_diff_changed() {
        let img1 = RgbaImage::from_pixel(100, 50, Rgba([20, 20, 20, 255]));
        let img2 = RgbaImage::from_pixel(100, 50, Rgba([200, 200, 200, 255]));
        let (changed, diff) = calculate_image_diff(&img1, &img2, 0.05);
        assert!(changed);
        assert!(diff > 0.5);
        assert!(diff <= 1.0);
    }

    #[test]
    fn test_calculate_image_diff_odd_dimensions_clamped_to_one() {
        for (w, h) in [(1, 1), (3, 3)] {
            let img1 = RgbaImage::from_pixel(w, h, Rgba([0, 0, 0, 255]));
            let img2 = RgbaImage::from_pixel(w, h, Rgba([255, 255, 255, 255]));
            let (changed, diff) = calculate_image_diff(&img1, &img2, 0.5);
            assert!(changed);
            assert!((diff - 1.0).abs() < f32::EPSILON, "diff={}", diff);
        }
    }

    #[test]
    fn test_clean_ocr_text_preserves_game_terms_and_buttons() {
        let raw = "Press X to play PS5 in 3D from the 90s.\nshhh! CTRL + Plan B";
        let cleaned = clean_ocr_text(raw);
        assert_eq!(
            cleaned,
            "Press X to play PS5 in 3D from the 90s. shhh! CTRL Plan B"
        );
        // Karma ve 4+ sessiz harfli parazitler hala elenmeli
        assert_eq!(clean_ocr_text("1TA5 a9b strk bcdf"), "");
    }

    #[test]
    fn test_clean_ocr_text_for_non_english_preserves_turkish() {
        let raw = "Merhaba dünya,\nşeker ve ağaç.";
        let cleaned = clean_ocr_text_for_lang(raw, "tr");
        assert_eq!(cleaned, "Merhaba dünya, şeker ve ağaç.");
    }

    #[test]
    fn test_sanitize_turkish_translation_entities_circumflex_and_newlines() {
        let raw = "Hâlâ&nbsp;kâr&hellip; &amp;lt;tag&amp;gt; &#x27;Test&#39;\nİkinci satır.";
        let clean = sanitize_turkish_translation(raw);
        assert_eq!(clean, "Hâlâ kâr... &lt;tag&gt; 'Test'\nİkinci satır.");
    }

    #[test]
    fn test_clean_ocr_text_preserves_gta6_multiline_and_compound_tokens() {
        let gta_raw = concat!(
            "THIS BUILD IS ACTUALLY RECENT AND THE GAME IS NOT READY AT ALL\n",
            "SONY AND ROCKSTAR ARE KILLING YOUR RIGHT TO OWN AND RESELL YOUR GAMES\n",
            "AND ROCKSTAR IS KILLING THEIR OWN EMPLOYEES TOO. THE WORK REQUIRED TO REACH GOLD\n",
            "IS WAY TOO MUCH FOR SO LITTLE TIME LEFT. TRADING VOLUME/PRICE IS HOW CL MEASURES YOUR SUPPORT\n",
            "CL WILL NOT CONTINUE WITHOUT SUPPORT. YOU DECIDE."
        );
        let cleaned = clean_ocr_text(gta_raw);
        assert!(cleaned.contains("VOLUME/PRICE"));
        assert!(cleaned.contains("YOU DECIDE."));
        assert_eq!(
            cleaned,
            "THIS BUILD IS ACTUALLY RECENT AND THE GAME IS NOT READY AT ALL \
             SONY AND ROCKSTAR ARE KILLING YOUR RIGHT TO OWN AND RESELL YOUR GAMES \
             AND ROCKSTAR IS KILLING THEIR OWN EMPLOYEES TOO. THE WORK REQUIRED TO REACH GOLD \
             IS WAY TOO MUCH FOR SO LITTLE TIME LEFT. TRADING VOLUME/PRICE IS HOW CL MEASURES YOUR SUPPORT \
             CL WILL NOT CONTINUE WITHOUT SUPPORT. YOU DECIDE."
        );

        let compounds = clean_ocr_text("PS5/PS4 24/7 M.C.P.D. F-16 AK-47 1TA5-x");
        assert_eq!(compounds, "PS5/PS4 24/7 M.C.P.D. F-16 AK-47");
    }
}
