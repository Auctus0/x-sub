use crate::config::{AppConfig, KeyStatus, PreferredEngine};
use crate::ocr::sanitize_turkish_translation;
use crate::translation::cache::TranslationCache;
use crate::translation::deepl::{DeepLClient, DeepLError};
use crate::translation::google::GoogleTranslateClient;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Kota dolan anahtar bu sure sonra tekrar denenir (DeepL kotasi aylik sifirlanir)
const QUOTA_COOLDOWN: Duration = Duration::from_secs(30 * 60);
/// Yetkisiz anahtar bu sure sonra (veya anahtar metni degisince hemen) tekrar denenir
const AUTH_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(5);
const OTHER_ERROR_COOLDOWN: Duration = Duration::from_secs(30);
const NETWORK_COOLDOWN: Duration = Duration::from_secs(10);

const GOOGLE_BASE_COOLDOWN: Duration = Duration::from_secs(15);
const GOOGLE_MAX_COOLDOWN: Duration = Duration::from_secs(120);

struct GoogleCooldown {
    until: Option<Instant>,
    streak: u32,
}

pub struct TranslationPool {
    deepl: DeepLClient,
    google: GoogleTranslateClient,
    cache: Arc<Mutex<TranslationCache>>,
    /// API anahtar metni -> bekleme bitis zamani. Ayni anahtar birden fazla slotta olsa bile
    /// blok suresini atlayamaz; anahtar metni degistiginde yeni anahtar hemen denenir.
    blocked: Mutex<HashMap<String, Instant>>,
    google_cooldown: Mutex<GoogleCooldown>,
}

#[derive(Debug, Clone)]
pub struct TranslationResult {
    pub translated_text: String,
    pub used_engine: String, // Ornek: "DeepL [Slot 1]", "Google Translate"
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepLKeyTestReport {
    pub message: String,
    pub characters_used: usize,
    pub character_limit: usize,
}

impl Default for TranslationPool {
    fn default() -> Self {
        Self::new()
    }
}

impl TranslationPool {
    pub fn new() -> Self {
        Self::with_clients(DeepLClient::new(), GoogleTranslateClient::new())
    }

    #[cfg(test)]
    fn with_deepl(deepl: DeepLClient) -> Self {
        Self::with_clients(deepl, GoogleTranslateClient::new())
    }

    fn with_clients(deepl: DeepLClient, google: GoogleTranslateClient) -> Self {
        Self {
            deepl,
            google,
            cache: Arc::new(Mutex::new(TranslationCache::new(500))),
            blocked: Mutex::new(HashMap::new()),
            google_cooldown: Mutex::new(GoogleCooldown {
                until: None,
                streak: 0,
            }),
        }
    }

    fn cache_scope(config: &AppConfig) -> String {
        let engine = match config.preferred_engine {
            PreferredEngine::DeepLFirst => "deepl_first",
            PreferredEngine::GoogleOnly => "google_only",
            PreferredEngine::DeepLOnly => "deepl_only",
        };
        format!(
            "{}|{}|{}",
            config.source_lang.trim().to_ascii_lowercase(),
            config.target_lang.trim().to_ascii_lowercase(),
            engine
        )
    }

    /// Anahtar hala bekleme suresindeyse true doner.
    fn is_blocked(&self, key: &str) -> bool {
        let trimmed = key.trim();
        let mut map = self.blocked.lock().unwrap_or_else(|e| e.into_inner());
        match map.get(trimmed) {
            Some(until) if Instant::now() < *until => true,
            Some(_) => {
                map.remove(trimmed);
                false
            }
            None => false,
        }
    }

    fn block(&self, key: &str, dur: Duration) {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut map = self.blocked.lock().unwrap_or_else(|e| e.into_inner());
        map.insert(trimmed.to_string(), Instant::now() + dur);
    }

    fn unblock(&self, key: &str) {
        let trimmed = key.trim();
        if trimmed.is_empty() {
            return;
        }
        let mut map = self.blocked.lock().unwrap_or_else(|e| e.into_inner());
        map.remove(trimmed);
    }

    fn google_cooldown_remaining(&self) -> Option<Duration> {
        let mut state = self
            .google_cooldown
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(until) = state.until {
            let now = Instant::now();
            if now < until {
                return Some(until.duration_since(now));
            }
            state.until = None;
        }
        None
    }

    fn record_google_rate_limit(&self) {
        let mut state = self
            .google_cooldown
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.streak = state.streak.saturating_add(1);
        let shift = state.streak.saturating_sub(1).min(3);
        let dur = (GOOGLE_BASE_COOLDOWN * (1u32 << shift)).min(GOOGLE_MAX_COOLDOWN);
        state.until = Some(Instant::now() + dur);
    }

    fn reset_google_cooldown(&self) {
        let mut state = self
            .google_cooldown
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        state.until = None;
        state.streak = 0;
    }

    async fn try_google_translate(
        &self,
        scope: &str,
        trimmed: &str,
        config: &AppConfig,
        engine_label: &str,
    ) -> Result<TranslationResult, String> {
        if let Some(rem) = self.google_cooldown_remaining() {
            return Err(format!(
                "Google Translate hiz siniri bekleme suresinde ({} sn)",
                rem.as_secs().max(1)
            ));
        }

        match self
            .google
            .translate(trimmed, &config.source_lang, &config.target_lang)
            .await
        {
            Ok(raw_translated) => {
                self.reset_google_cooldown();
                let translated = sanitize_turkish_translation(&raw_translated);
                if translated.is_empty() {
                    return Err("Google Translate bos ceviri dondurdu".to_string());
                }
                {
                    let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                    cache.insert_scoped(scope, trimmed, translated.clone());
                }
                Ok(TranslationResult {
                    translated_text: translated,
                    used_engine: engine_label.to_string(),
                })
            }
            Err(err) => {
                if err.contains("429") || err.contains("Too Many Requests") {
                    self.record_google_rate_limit();
                }
                Err(err)
            }
        }
    }

    /// Tekil bir anahtari ayrintili olarak test eder (Test Et butonu icin)
    pub async fn test_key_detailed(&self, key: &str) -> Result<DeepLKeyTestReport, String> {
        match self.deepl.check_usage(key).await {
            Ok(usage) => {
                if usage.character_limit > 0 && usage.character_count >= usage.character_limit {
                    self.block(key, QUOTA_COOLDOWN);
                    return Err(format!(
                        "Kota Doldu: {} / {} karakter",
                        usage.character_count, usage.character_limit
                    ));
                }
                self.unblock(key);
                Ok(DeepLKeyTestReport {
                    message: format!(
                        "Basarili. Kullanim: {} / {} karakter",
                        usage.character_count, usage.character_limit
                    ),
                    characters_used: usage.character_count,
                    character_limit: usage.character_limit,
                })
            }
            Err(DeepLError::QuotaExceeded(msg)) => {
                self.block(key, QUOTA_COOLDOWN);
                Err(format!("Kota Doldu: {}", msg))
            }
            Err(DeepLError::InvalidAuth(msg)) => {
                self.block(key, AUTH_COOLDOWN);
                Err(format!("Gecersiz Anahtar: {}", msg))
            }
            Err(DeepLError::RateLimited(msg)) => {
                self.block(key, RATE_LIMIT_COOLDOWN);
                Err(format!("Hiz Siniri: {}", msg))
            }
            Err(DeepLError::Network(msg)) => Err(format!("Ag Hatasi: {}", msg)),
            Err(DeepLError::Other(code, msg)) => Err(format!("HTTP {}: {}", code, msg)),
        }
    }

    /// Altyaziyi cevirir. Havuzdaki anahtarlari sirayla dener, hata alanlari gecici bekleme suresine alir.
    pub async fn translate(
        &self,
        text: &str,
        config: &mut AppConfig,
    ) -> Result<TranslationResult, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(TranslationResult {
                translated_text: String::new(),
                used_engine: "Bos Metin".to_string(),
            });
        }

        let scope = Self::cache_scope(config);

        // 1. Onbellek kontrolu (0 ms)
        {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = cache.get_scoped(&scope, trimmed) {
                return Ok(TranslationResult {
                    translated_text: cached,
                    used_engine: "Onbellek".to_string(),
                });
            }
        }

        // Eger kullanici dogrudan "Sadece Google Translate" sectiyse DeepL havuzunu hic deneme
        if config.preferred_engine == PreferredEngine::GoogleOnly {
            return self
                .try_google_translate(&scope, trimmed, config, "Google Translate")
                .await
                .map_err(|err| format!("Google Translate hatasi: {}", err));
        }

        let mut errors_log = Vec::new();
        let total_keys = config.deepl_keys.len();
        let mut configured_keys = 0usize;
        let mut blocked_keys = 0usize;

        // 2. DeepL Havuzunda don
        // Aktif anahtardan baslayarak sirayla kayitli anahtarlari tara
        let start_idx = if total_keys == 0 {
            0
        } else {
            config.active_key_index % total_keys
        };
        for attempt in 0..total_keys {
            let idx = (start_idx + attempt) % total_keys;
            let key_entry = &config.deepl_keys[idx];

            let key_str = key_entry.key.trim().to_string();
            if key_str.is_empty() {
                continue;
            }
            configured_keys += 1;

            // Bekleme suresindeki (kota/yetki/hiz hatasi almis) anahtari pas gec.
            // Sure dolunca veya anahtar metni degisince tekrar denenir.
            if self.is_blocked(&key_str) {
                blocked_keys += 1;
                continue;
            }

            let label = if key_entry.label.is_empty() {
                format!("Slot {}", idx + 1)
            } else {
                key_entry.label.clone()
            };

            match self
                .deepl
                .translate(&key_str, trimmed, &config.source_lang, &config.target_lang)
                .await
            {
                Ok(raw_translated) => {
                    let translated = sanitize_turkish_translation(&raw_translated);
                    if translated.is_empty() {
                        errors_log.push(format!("{}: Bos ceviri yaniti alindi", label));
                        continue;
                    }

                    // Basarili: Anahtari guncelle
                    config.active_key_index = idx;
                    config.deepl_keys[idx].status = KeyStatus::Active;
                    config.deepl_keys[idx].characters_used += trimmed.chars().count();

                    // Diger hazir anahtarlari 'Ready' durumunda tut
                    for (i, k) in config.deepl_keys.iter_mut().enumerate() {
                        if i != idx && k.status == KeyStatus::Active {
                            k.status = KeyStatus::Ready;
                        }
                    }

                    // Onbellege yaz
                    {
                        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                        cache.insert_scoped(&scope, trimmed, translated.clone());
                    }

                    return Ok(TranslationResult {
                        translated_text: translated,
                        used_engine: format!("DeepL [{}]", label),
                    });
                }
                Err(DeepLError::QuotaExceeded(msg)) => {
                    errors_log.push(format!("{}: Kota Doldu ({})", label, msg));
                    config.deepl_keys[idx].status = KeyStatus::QuotaExceeded;
                    self.block(&key_str, QUOTA_COOLDOWN);
                }
                Err(DeepLError::InvalidAuth(msg)) => {
                    errors_log.push(format!("{}: Gecersiz Anahtar ({})", label, msg));
                    config.deepl_keys[idx].status = KeyStatus::InvalidAuth;
                    self.block(&key_str, AUTH_COOLDOWN);
                }
                Err(DeepLError::RateLimited(msg)) => {
                    errors_log.push(format!("{}: Hiz Limiti ({})", label, msg));
                    if config.deepl_keys[idx].status == KeyStatus::Active {
                        config.deepl_keys[idx].status = KeyStatus::Ready;
                    }
                    self.block(&key_str, RATE_LIMIT_COOLDOWN);
                }
                Err(DeepLError::Network(msg)) => {
                    errors_log.push(format!("{}: Ag Hatasi ({})", label, msg));
                    config.deepl_keys[idx].status = KeyStatus::NetworkError;
                    self.block(&key_str, NETWORK_COOLDOWN);
                    // Ag yoksa diger anahtarlari denemek sadece gecikme yaratir
                    break;
                }
                Err(DeepLError::Other(code, msg)) => {
                    errors_log.push(format!("{}: HTTP {} ({})", label, code, msg));
                    // 4xx istek kaynakli hatalarda (400/413/414) veya bos 200 yanitinda
                    // diger anahtarlari bosuna deneyip bloklama; 5xx sunucu hatalarinda kisa sure blokla.
                    if (400..500).contains(&code) || code == 200 {
                        break;
                    }
                    if config.deepl_keys[idx].status == KeyStatus::Active {
                        config.deepl_keys[idx].status = KeyStatus::Ready;
                    }
                    self.block(&key_str, OTHER_ERROR_COOLDOWN);
                }
            }
        }

        // 3. Eger tum DeepL anahtarlari basarisiz olduysa ve Google Translate yedegi aktifse
        let allow_google_fallback =
            config.preferred_engine == PreferredEngine::DeepLFirst && config.fallback_to_google;
        if allow_google_fallback {
            match self
                .try_google_translate(&scope, trimmed, config, "Google Translate (Yedek)")
                .await
            {
                Ok(result) => return Ok(result),
                Err(err) => {
                    errors_log.push(format!("Google Translate de basarisiz: {}", err));
                }
            }
        }

        if errors_log.is_empty() {
            if configured_keys == 0 {
                Err("Ceviri basarisiz: Kayitli DeepL API anahtari yok".to_string())
            } else if blocked_keys > 0 {
                Err(
                    "Ceviri basarisiz: Tum DeepL API anahtarlari gecici bekleme suresinde"
                        .to_string(),
                )
            } else {
                Err("Ceviri basarisiz: Uygun ceviri motoru bulunamadi".to_string())
            }
        } else {
            Err(format!("Ceviri basarisiz: {}", errors_log.join(" | ")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Sahte DeepL sunucusu: anahtar adina veya istek icerigine gore yanit doner.
    fn spawn_mock_deepl() -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits2 = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(s) => s,
                    Err(_) => break,
                };
                let hits3 = hits2.clone();
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 2048];
                    loop {
                        let n = stream.read(&mut tmp).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        let text = String::from_utf8_lossy(&buf).to_string();
                        if let Some(pos) = text.find("\r\n\r\n") {
                            let cl = text
                                .lines()
                                .find_map(|l| {
                                    l.to_lowercase()
                                        .strip_prefix("content-length:")
                                        .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                                })
                                .unwrap_or(0);
                            if buf.len() >= pos + 4 + cl {
                                break;
                            }
                        }
                    }
                    hits3.fetch_add(1, Ordering::SeqCst);
                    let req = String::from_utf8_lossy(&buf).to_string();
                    let (status, body) = if req.contains("quota-key") {
                        ("456 Quota Exceeded", String::new())
                    } else if req.contains("bad-key") {
                        ("403 Forbidden", String::new())
                    } else if req.contains("rate-key") {
                        ("429 Too Many Requests", String::new())
                    } else if req.contains("srv-key") {
                        ("503 Service Unavailable", "overloaded".to_string())
                    } else if req.contains("trigger-400") {
                        ("400 Bad Request", "Invalid source_lang".to_string())
                    } else if req.contains("empty-translations") {
                        ("200 OK", r#"{"translations":[]}"#.to_string())
                    } else {
                        (
                            "200 OK",
                            r#"{"translations":[{"text":"Merhaba dunya"}]}"#.to_string(),
                        )
                    };
                    let resp = format!(
                        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        status,
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                });
            }
        });
        (format!("http://{}", addr), hits)
    }

    fn spawn_mock_google_server<F>(handler: F) -> (String, Arc<AtomicUsize>)
    where
        F: Fn(&str) -> (&'static str, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits2 = hits.clone();
        let handler = Arc::new(handler);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(s) => s,
                    Err(_) => break,
                };
                let hits3 = hits2.clone();
                let handler = handler.clone();
                std::thread::spawn(move || {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 2048];
                    loop {
                        let n = stream.read(&mut tmp).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }
                    hits3.fetch_add(1, Ordering::SeqCst);
                    let req = String::from_utf8_lossy(&buf).to_string();
                    let (status, body) = handler(&req);
                    let resp = format!(
                        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        status,
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(resp.as_bytes());
                });
            }
        });
        (format!("http://{}", addr), hits)
    }

    fn cfg_with_keys(keys: &[&str]) -> AppConfig {
        let mut cfg = AppConfig {
            fallback_to_google: false,
            ..AppConfig::default()
        };
        for (i, k) in keys.iter().enumerate() {
            cfg.deepl_keys[i].key = k.to_string();
        }
        cfg
    }

    #[tokio::test]
    async fn test_pool_empty_text_returns_immediately() {
        let pool = TranslationPool::new();
        let mut cfg = AppConfig::default();
        let res = pool.translate("   ", &mut cfg).await.unwrap();
        assert_eq!(res.translated_text, "");
        assert_eq!(res.used_engine, "Bos Metin");
    }

    #[tokio::test]
    async fn test_pool_fallback_to_google_when_no_deepl_keys() {
        let (g_url, g_hits) = spawn_mock_google_server(|_| {
            ("200 OK", r#"[[["Merhaba", "Hello", null, null, 1]]]"#.to_string())
        });
        let pool = TranslationPool::with_clients(
            DeepLClient::new(),
            GoogleTranslateClient::with_base_url(&g_url),
        );
        let mut cfg = AppConfig {
            fallback_to_google: true,
            ..Default::default()
        };
        for k in &mut cfg.deepl_keys {
            k.key.clear();
        }

        let res = pool.translate("Hello", &mut cfg).await.unwrap();
        assert_eq!(res.translated_text, "Merhaba");
        assert_eq!(res.used_engine, "Google Translate (Yedek)");
        assert_eq!(g_hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn test_failover_quota_then_invalid_then_success() {
        let (url, hits) = spawn_mock_deepl();
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&url));
        let mut cfg = cfg_with_keys(&["quota-key", "bad-key", "good-key"]);

        let res = pool.translate("Hello world", &mut cfg).await.unwrap();
        assert_eq!(res.translated_text, "Merhaba dunya");
        assert_eq!(res.used_engine, "DeepL [Slot 3]");
        assert_eq!(cfg.active_key_index, 2);
        assert_eq!(cfg.deepl_keys[0].status, KeyStatus::QuotaExceeded);
        assert_eq!(cfg.deepl_keys[1].status, KeyStatus::InvalidAuth);
        assert_eq!(cfg.deepl_keys[2].status, KeyStatus::Active);
        assert_eq!(
            cfg.deepl_keys[2].characters_used,
            "Hello world".chars().count()
        );
        assert_eq!(hits.load(Ordering::SeqCst), 3);

        // Ikinci (farkli) metinde bloklu anahtarlar tekrar denenmez
        let res2 = pool.translate("Another line", &mut cfg).await.unwrap();
        assert_eq!(res2.used_engine, "DeepL [Slot 3]");
        assert_eq!(hits.load(Ordering::SeqCst), 4);

        // Ayni metin onbellekten gelir, sunucuya istek gitmez
        let res3 = pool.translate("Another line", &mut cfg).await.unwrap();
        assert_eq!(res3.used_engine, "Onbellek");
        assert_eq!(hits.load(Ordering::SeqCst), 4);
    }

    #[tokio::test]
    async fn test_all_keys_fail_without_fallback_returns_error() {
        let (url, _hits) = spawn_mock_deepl();
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&url));
        let mut cfg = cfg_with_keys(&["quota-key", "bad-key", "rate-key"]);
        let err = pool.translate("Hello", &mut cfg).await.unwrap_err();
        assert!(
            err.contains("Kota Doldu")
                && err.contains("Gecersiz Anahtar")
                && err.contains("Hiz Limiti")
        );
    }

    #[tokio::test]
    async fn test_blocked_key_is_retried_after_key_changes() {
        let (url, _hits) = spawn_mock_deepl();
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&url));
        let mut cfg = cfg_with_keys(&["bad-key"]);
        assert!(pool.translate("Hello", &mut cfg).await.is_err());
        assert!(pool.is_blocked("bad-key"));

        // Kullanici anahtari duzeltince bekleme beklenmeden tekrar denenir
        cfg.deepl_keys[0].key = "good-key".to_string();
        let res = pool.translate("Hello", &mut cfg).await.unwrap();
        assert_eq!(res.used_engine, "DeepL [Slot 1]");
    }

    #[tokio::test]
    async fn test_fuzzy_cache_prevents_repeated_api_calls_on_ocr_jitter() {
        let (url, hits) = spawn_mock_deepl();
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&url));
        let mut cfg = cfg_with_keys(&["good-key"]);

        let r1 = pool
            .translate("We need to get out of here right now!", &mut cfg)
            .await
            .unwrap();
        assert_eq!(r1.used_engine, "DeepL [Slot 1]");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        let r2 = pool
            .translate("we need to get out of here right now...", &mut cfg)
            .await
            .unwrap();
        assert_eq!(r2.used_engine, "Onbellek");
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        let r3 = pool
            .translate("We need t0 get out of here right n0w!", &mut cfg)
            .await
            .unwrap();
        assert_eq!(r3.used_engine, "Onbellek");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn test_block_expires_and_persisted_status_does_not_block() {
        let pool = TranslationPool::new();
        pool.block("k", Duration::from_millis(1));
        std::thread::sleep(Duration::from_millis(5));
        assert!(!pool.is_blocked("k"));
        assert!(!pool.is_blocked("other-k"));
    }

    #[tokio::test]
    async fn test_zero_keys_and_all_blocked_return_descriptive_errors() {
        let (url, _) = spawn_mock_deepl();
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&url));

        let mut no_keys_cfg = cfg_with_keys(&[]);
        let err_no_keys = pool.translate("Hello", &mut no_keys_cfg).await.unwrap_err();
        assert!(err_no_keys.contains("Kayitli DeepL API anahtari yok"));

        let mut blocked_cfg = cfg_with_keys(&["quota-key"]);
        let _ = pool.translate("First", &mut blocked_cfg).await.unwrap_err();
        let err_blocked = pool.translate("Second", &mut blocked_cfg).await.unwrap_err();
        assert!(err_blocked.contains("gecici bekleme suresinde"));
    }

    #[tokio::test]
    async fn test_duplicate_key_across_slots_respects_cooldown() {
        let (url, hits) = spawn_mock_deepl();
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&url));
        let mut cfg = cfg_with_keys(&["quota-key", "quota-key", "good-key"]);

        let res = pool.translate("Hello", &mut cfg).await.unwrap();
        assert_eq!(res.used_engine, "DeepL [Slot 3]");
        // Slot 2 ayni anahtari tasidigi icin tekrar ag istegi atmadan atlanmali (2 istek: Slot 1 + Slot 3)
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn test_request_level_400_does_not_block_other_keys() {
        let (url, hits) = spawn_mock_deepl();
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&url));
        let mut cfg = cfg_with_keys(&["good-key-1", "good-key-2"]);

        let err = pool.translate("trigger-400", &mut cfg).await.unwrap_err();
        assert!(err.contains("HTTP 400"));
        // Sadece 1 kez istek gitmeli ve hicbir anahtar bloklanmamali
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(!pool.is_blocked("good-key-1"));
        assert!(!pool.is_blocked("good-key-2"));

        // Sonraki gecerli metinde Slot 1 hala kullanilabilir olmali
        let ok = pool.translate("Valid text", &mut cfg).await.unwrap();
        assert_eq!(ok.used_engine, "DeepL [Slot 1]");
    }

    #[tokio::test]
    async fn test_deepl_only_ignores_google_fallback_and_demotes_active_key() {
        let (d_url, _) = spawn_mock_deepl();
        let (g_url, g_hits) = spawn_mock_google_server(|_| {
            ("200 OK", r#"[[["Merhaba", "Hello", null, null, 1]]]"#.to_string())
        });
        let pool = TranslationPool::with_clients(
            DeepLClient::with_base_url(&d_url),
            GoogleTranslateClient::with_base_url(&g_url),
        );

        let mut cfg = cfg_with_keys(&["rate-key", "good-key"]);
        cfg.preferred_engine = PreferredEngine::DeepLOnly;
        cfg.fallback_to_google = true;
        cfg.deepl_keys[0].status = KeyStatus::Active;

        let res = pool.translate("Hello", &mut cfg).await.unwrap();
        assert_eq!(res.used_engine, "DeepL [Slot 2]");
        assert_eq!(cfg.deepl_keys[0].status, KeyStatus::Ready);
        assert_eq!(cfg.deepl_keys[1].status, KeyStatus::Active);

        // Tum anahtarlar bloklu olsa bile DeepLOnly Google'a dusmemeli
        let mut only_bad = cfg_with_keys(&["bad-key"]);
        only_bad.preferred_engine = PreferredEngine::DeepLOnly;
        only_bad.fallback_to_google = true;
        assert!(pool.translate("Hello 2", &mut only_bad).await.is_err());
        assert_eq!(g_hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn test_google_only_skips_deepl_and_applies_429_cooldown() {
        let (d_url, d_hits) = spawn_mock_deepl();
        let (g_url, g_hits) = spawn_mock_google_server(|req| {
            if req.contains("q=rate") {
                ("429 Too Many Requests", String::new())
            } else {
                ("200 OK", r#"[[["Merhaba", "Hello", null, null, 1]]]"#.to_string())
            }
        });
        let pool = TranslationPool::with_clients(
            DeepLClient::with_base_url(&d_url),
            GoogleTranslateClient::with_base_url(&g_url),
        );

        let mut cfg = cfg_with_keys(&["good-key"]);
        cfg.preferred_engine = PreferredEngine::GoogleOnly;

        let err1 = pool.translate("rate", &mut cfg).await.unwrap_err();
        assert!(err1.contains("429"));
        assert_eq!(g_hits.load(Ordering::SeqCst), 1);

        // Ikinci istek Google cooldown suresinde oldugu icin ag cagrisi yapmamali
        let err2 = pool.translate("Hello", &mut cfg).await.unwrap_err();
        assert!(err2.contains("bekleme suresinde"));
        assert_eq!(g_hits.load(Ordering::SeqCst), 1);
        assert_eq!(d_hits.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn test_cache_isolated_by_language_and_engine_and_empty_not_cached() {
        let (d_url, d_hits) = spawn_mock_deepl();
        let (g_url, g_hits) = spawn_mock_google_server(|_| {
            (
                "200 OK",
                r#"[[["Google Merhaba", "Hello", null, null, 1]]]"#.to_string(),
            )
        });
        let pool = TranslationPool::with_clients(
            DeepLClient::with_base_url(&d_url),
            GoogleTranslateClient::with_base_url(&g_url),
        );

        let mut cfg = cfg_with_keys(&["good-key"]);
        // Bos translations dizisi donen yanit hata vermeli ve onbellege yazilmamali
        assert!(pool.translate("empty-translations", &mut cfg).await.is_err());

        // DeepLFirst -> en->tr
        let r1 = pool.translate("Hello", &mut cfg).await.unwrap();
        assert_eq!(r1.used_engine, "DeepL [Slot 1]");
        assert_eq!(d_hits.load(Ordering::SeqCst), 2);

        // Farkli hedef dil -> onbellekten gelmemeli
        cfg.target_lang = "de".to_string();
        let r2 = pool.translate("Hello", &mut cfg).await.unwrap();
        assert_eq!(r2.used_engine, "DeepL [Slot 1]");
        assert_eq!(d_hits.load(Ordering::SeqCst), 3);

        // GoogleOnly -> DeepL onbellegini kullanmamali
        cfg.target_lang = "tr".to_string();
        cfg.preferred_engine = PreferredEngine::GoogleOnly;
        let r3 = pool.translate("Hello", &mut cfg).await.unwrap();
        assert_eq!(r3.used_engine, "Google Translate");
        assert_eq!(g_hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn test_test_key_and_server_503_handling() {
        let (d_url, _) = spawn_mock_deepl();
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&d_url));

        let err_quota = pool.test_key_detailed("quota-key").await.unwrap_err();
        assert!(err_quota.contains("Kota Doldu"));

        let err_auth = pool.test_key_detailed("bad-key").await.unwrap_err();
        assert!(err_auth.contains("Gecersiz Anahtar"));

        let err_rate = pool.test_key_detailed("rate-key").await.unwrap_err();
        assert!(err_rate.contains("Hiz Siniri"));

        let mut cfg = cfg_with_keys(&["srv-key", "good-key"]);
        cfg.deepl_keys[0].status = KeyStatus::Active;
        let ok = pool.translate("Hello", &mut cfg).await.unwrap();
        assert_eq!(ok.used_engine, "DeepL [Slot 2]");
        assert!(pool.is_blocked("srv-key"));
        assert_eq!(cfg.deepl_keys[0].status, KeyStatus::Ready);
    }

    #[tokio::test]
    async fn test_test_key_detailed_detects_full_usage_and_reports_count() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(s) => s,
                    Err(_) => break,
                };
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("full-usage-key") {
                    r#"{"character_count":500000,"character_limit":500000}"#
                } else {
                    r#"{"character_count":12345,"character_limit":500000}"#
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            }
        });

        let url = format!("http://{}", addr);
        let pool = TranslationPool::with_deepl(DeepLClient::with_base_url(&url));

        let full_err = pool.test_key_detailed("full-usage-key").await.unwrap_err();
        assert!(full_err.contains("Kota Doldu"));
        assert!(pool.is_blocked("full-usage-key"));

        let ok_rep = pool.test_key_detailed("healthy-key").await.unwrap();
        assert_eq!(ok_rep.characters_used, 12345);
        assert_eq!(ok_rep.character_limit, 500000);
        assert!(ok_rep.message.contains("12345 / 500000"));
        assert!(!pool.is_blocked("healthy-key"));
    }
}
