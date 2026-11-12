use crate::ocr::calculate_text_similarity;
use std::collections::VecDeque;

const MIN_FUZZY_CHARS: usize = 10;
const FUZZY_SIMILARITY_THRESHOLD: f32 = 0.86;

struct CacheEntry {
    scope: String,
    norm_key: String,
    translated: String,
}

/// Ceviri isteklerini RAM'de onbellege alarak mukerrer API cagrisi yapilmasini onler.
/// Hem birebir eslesmeyi (noktalama/bosluk/buyuk-kucuk harf duyarsiz) hem de
/// OCR titremelerine karsi guvenli bulanik benzerligi (Fuzzy Similarity >= 0.86) yakalar.
pub struct TranslationCache {
    entries: VecDeque<CacheEntry>,
    max_capacity: usize,
}

impl TranslationCache {
    pub fn new(max_capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(max_capacity),
            max_capacity,
        }
    }

    /// Metni noktalama isaretlerinden ve fazla bosluklardan arindirarak normalize eder.
    /// Unicode harf ve rakamlari (Turkce, Aksanli Latin, CJK, Kiril vb.) korur.
    /// Ornek: "Hello, world!.." -> "hello world"
    pub fn normalize_key(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for c in text.chars() {
            if c.is_alphanumeric() || c.is_whitespace() {
                for lc in c.to_lowercase() {
                    out.push(lc);
                }
            } else {
                out.push(' ');
            }
        }
        out.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Varsayilan (kapsamsiz) onbellek sorgusu.
    #[allow(dead_code)]
    pub fn get(&mut self, text: &str) -> Option<String> {
        self.get_scoped("", text)
    }

    /// Dil cifti ve motor kapsamina gore onbellek sorgular ve eslesen kaydi en yeniye (MRU) tasir.
    ///
    /// 1. Once tam (normalize) eslesmeye bakar.
    /// 2. Bulamazsa ayni kapsamdaki kayitlarla korumali Fuzzy (Levenshtein >= 0.86) karsilastirma yapar.
    ///    Sayi degisimi ("Level 10" vs "Level 20"), tek harf tus/buton farki ("Press X" vs "Press Y")
    ///    ve olumsuzluk belirteci farki ("shouldn't" vs "should") durumlarinda yanlis eslesmeyi engeller.
    pub fn get_scoped(&mut self, scope: &str, text: &str) -> Option<String> {
        let norm = Self::normalize_key(text);
        if norm.is_empty() {
            return None;
        }

        // 1. Tam normalize eslesme (en yeni kayittan basla)
        if let Some(pos) = self
            .entries
            .iter()
            .rposition(|e| e.scope == scope && e.norm_key == norm)
        {
            return self.promote_and_get(pos);
        }

        // 2. Fuzzy (Bulanik) eslesme: Kisa metinleri koru
        let norm_chars = norm.chars().count();
        if norm_chars < MIN_FUZZY_CHARS {
            return None;
        }

        let norm_words: Vec<&str> = norm.split_whitespace().collect();
        let norm_nums = standalone_numeric_tokens(&norm_words);
        let norm_singles = single_alpha_tokens(&norm_words);
        let norm_negs = negation_signature(&norm_words);

        let mut fuzzy_pos: Option<usize> = None;
        for (idx, entry) in self.entries.iter().enumerate().rev() {
            if entry.scope != scope {
                continue;
            }
            let cand_chars = entry.norm_key.chars().count();
            if cand_chars < MIN_FUZZY_CHARS {
                continue;
            }
            let min_len = norm_chars.min(cand_chars);
            let max_len = norm_chars.max(cand_chars);
            if min_len * 100 < max_len * 85 {
                continue;
            }

            let cand_words: Vec<&str> = entry.norm_key.split_whitespace().collect();
            if norm_nums != standalone_numeric_tokens(&cand_words) {
                continue;
            }
            if norm_singles != single_alpha_tokens(&cand_words) {
                continue;
            }
            if norm_negs != negation_signature(&cand_words) {
                continue;
            }

            if calculate_text_similarity(&norm, &entry.norm_key) >= FUZZY_SIMILARITY_THRESHOLD {
                fuzzy_pos = Some(idx);
                break;
            }
        }

        fuzzy_pos.and_then(|pos| self.promote_and_get(pos))
    }

    fn promote_and_get(&mut self, pos: usize) -> Option<String> {
        let entry = self.entries.remove(pos)?;
        let translated = entry.translated.clone();
        self.entries.push_back(entry);
        Some(translated)
    }

    /// Varsayilan (kapsamsiz) onbellek ekleme.
    #[allow(dead_code)]
    pub fn insert(&mut self, source: &str, translated: String) {
        self.insert_scoped("", source, translated);
    }

    pub fn insert_scoped(&mut self, scope: &str, source: &str, translated: String) {
        if self.max_capacity == 0 || translated.trim().is_empty() {
            return;
        }

        let norm = Self::normalize_key(source);
        if norm.is_empty() {
            return;
        }

        // Eger zaten varsa guncelle ve en sona (en yeniye) tasi
        if let Some(pos) = self
            .entries
            .iter()
            .position(|e| e.scope == scope && e.norm_key == norm)
        {
            self.entries.remove(pos);
        } else {
            while self.entries.len() >= self.max_capacity {
                self.entries.pop_front();
            }
        }

        self.entries.push_back(CacheEntry {
            scope: scope.to_string(),
            norm_key: norm,
            translated,
        });
    }

    #[allow(dead_code)]
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }
}

fn standalone_numeric_tokens<'a>(words: &[&'a str]) -> Vec<&'a str> {
    words
        .iter()
        .copied()
        .filter(|w| !w.is_empty() && w.chars().all(|c| c.is_numeric()))
        .collect()
}

fn single_alpha_tokens<'a>(words: &[&'a str]) -> Vec<&'a str> {
    words
        .iter()
        .copied()
        .filter(|w| w.chars().count() == 1 && w.chars().all(|c| c.is_alphabetic()))
        .collect()
}

fn is_negation_word(w: &str) -> bool {
    matches!(
        w,
        "not"
            | "no"
            | "never"
            | "none"
            | "nothing"
            | "neither"
            | "nowhere"
            | "without"
            | "cannot"
            | "cant"
            | "dont"
            | "doesnt"
            | "didnt"
            | "wont"
            | "wouldnt"
            | "couldnt"
            | "shouldnt"
            | "mustnt"
            | "isnt"
            | "arent"
            | "wasnt"
            | "werent"
            | "havent"
            | "hasnt"
            | "hadnt"
            | "aint"
            | "don"
            | "doesn"
            | "didn"
            | "won"
            | "wouldn"
            | "couldn"
            | "shouldn"
            | "mustn"
            | "isn"
            | "aren"
            | "wasn"
            | "weren"
            | "haven"
            | "hasn"
            | "hadn"
            | "ain"
            | "değil"
            | "yok"
            | "asla"
            | "hiç"
    )
}

fn negation_signature(words: &[&str]) -> Vec<String> {
    let mut sig = Vec::new();
    for (i, &w) in words.iter().enumerate() {
        if is_negation_word(w) {
            sig.push(w.to_string());
        } else if w == "can" && words.get(i + 1).copied() == Some("t") {
            sig.push("can_t".to_string());
        }
    }
    sig
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_translation_cache_hit_and_normalization() {
        let mut cache = TranslationCache::new(10);
        cache.insert("Hello World", "Merhaba Dunya".to_string());

        // Harf boyutu, noktalama ve bosluk farki olsa da onbellekten yakalamali
        assert_eq!(cache.get("hello world"), Some("Merhaba Dunya".to_string()));
        assert_eq!(
            cache.get("  Hello, World!  "),
            Some("Merhaba Dunya".to_string())
        );
        // OCR titremesi (1 harf yanlis okuma: "He1lo World") olsa bile Fuzzy Cache yakalamali!
        assert_eq!(
            cache.get("He1lo World!"),
            Some("Merhaba Dunya".to_string())
        );
        assert_eq!(cache.get("Unknown sentence"), None);
    }

    #[test]
    fn test_unicode_normalization_preserves_non_ascii() {
        assert_eq!(
            TranslationCache::normalize_key("Şehirdeki ağaçlar, güzel!"),
            "şehirdeki ağaçlar güzel"
        );
        assert_eq!(TranslationCache::normalize_key("こんにちは！"), "こんにちは");

        let mut cache = TranslationCache::new(5);
        cache.insert("Şehirdeki ağaç", "Tree in the city".to_string());
        assert_eq!(
            cache.get("şehirdeki ağaç"),
            Some("Tree in the city".to_string())
        );
        assert_eq!(cache.get("sehirdeki agac"), None);
    }

    #[test]
    fn test_fuzzy_rejects_numbers_buttons_short_and_negations() {
        let mut cache = TranslationCache::new(20);
        cache.insert("Level 10 completed", "Seviye 10 tamamlandi".to_string());
        cache.insert("Press X to open", "Acmak icin X'e bas".to_string());
        cache.insert("You shouldn't go", "Gitmemelisin".to_string());
        cache.insert("I can't do this", "Bunu yapamam".to_string());
        cache.insert("Press X", "X'e bas".to_string());

        assert_eq!(cache.get("Level 20 completed"), None);
        assert_eq!(cache.get("Press Y to open"), None);
        assert_eq!(cache.get("You should go"), None);
        assert_eq!(cache.get("I can do this"), None);
        assert_eq!(cache.get("Press Y"), None);
    }

    #[test]
    fn test_lru_eviction_and_zero_capacity() {
        let mut zero_cache = TranslationCache::new(0);
        zero_cache.insert("Hello World", "Merhaba".to_string());
        assert_eq!(zero_cache.len(), 0);
        assert_eq!(zero_cache.get("Hello World"), None);

        let mut lru = TranslationCache::new(2);
        lru.insert("First line here", "Birinci".to_string());
        lru.insert("Second line here", "Ikinci".to_string());
        // "First line here" okundugu icin MRU olur, "Second line here" en eski kalir
        assert_eq!(lru.get("First line here"), Some("Birinci".to_string()));
        lru.insert("Third line here", "Ucuncu".to_string());

        assert_eq!(lru.get("First line here"), Some("Birinci".to_string()));
        assert_eq!(lru.get("Second line here"), None);
        assert_eq!(lru.get("Third line here"), Some("Ucuncu".to_string()));
    }

    #[test]
    fn test_scope_isolation_and_empty_translation_ignored() {
        let mut cache = TranslationCache::new(10);
        cache.insert_scoped("en|tr|deepl_first", "Hello World", "Merhaba Dunya".to_string());
        assert_eq!(
            cache.get_scoped("en|tr|deepl_first", "Hello World"),
            Some("Merhaba Dunya".to_string())
        );
        assert_eq!(cache.get_scoped("en|de|deepl_first", "Hello World"), None);
        assert_eq!(cache.get_scoped("en|tr|google_only", "Hello World"), None);

        // Bos ceviri onbellegi zehirlememeli
        cache.insert_scoped("en|tr|deepl_first", "Poison test line", "   ".to_string());
        assert_eq!(
            cache.get_scoped("en|tr|deepl_first", "Poison test line"),
            None
        );

        cache.clear();
        assert_eq!(cache.len(), 0);
    }
}
