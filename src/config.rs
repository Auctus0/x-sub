use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const MAX_DEEPL_KEYS: usize = 10;
const CONFIG_FILE_NAME: &str = "config.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeepLKeyEntry {
    pub key: String,
    pub label: String,
    pub characters_used: usize,
    pub status: KeyStatus,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyStatus {
    Ready,
    Active,
    QuotaExceeded, // HTTP 456
    InvalidAuth,   // HTTP 403
    NetworkError,
    Untested,
}

impl KeyStatus {
    #[allow(dead_code)]
    pub fn as_str(&self) -> &'static str {
        match self {
            KeyStatus::Ready => "Hazir",
            KeyStatus::Active => "Aktif",
            KeyStatus::QuotaExceeded => "Kota Doldu (456)",
            KeyStatus::InvalidAuth => "Gecersiz Anahtar (403)",
            KeyStatus::NetworkError => "Baglanti Hatasi",
            KeyStatus::Untested => "Test Edilmedi",
        }
    }
}

impl Default for DeepLKeyEntry {
    fn default() -> Self {
        Self {
            key: String::new(),
            label: String::new(),
            characters_used: 0,
            status: KeyStatus::Untested,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubtitleRoi {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Default for SubtitleRoi {
    fn default() -> Self {
        // 1920x1080 ekran varsayimi ile alt orta bolge
        Self {
            x: 360,
            y: 860,
            width: 1200,
            height: 180,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverlayConfig {
    pub font_size: f32,
    pub bg_opacity: f32,         // 0.0 - 1.0
    pub text_color_rgb: [u8; 3], // varsayilan [255, 255, 255]
    pub bg_color_rgb: [u8; 3],   // varsayilan [20, 20, 20]
    pub window_x: f32,
    pub window_y: f32,
    pub window_w: f32,
    pub window_h: f32,
    pub is_locked: bool, // Mouse pass-through ve yer degistirilemezlik
    #[serde(default = "default_text_align")]
    pub text_align_x: f32, // Alan icindeki yatay konum: 0.0 (Sol) .. 0.5 (Orta) .. 1.0 (Sag)
    #[serde(default = "default_text_align")]
    pub text_align_y: f32, // Alan icindeki dikey konum: 0.0 (Ust) .. 0.5 (Orta) .. 1.0 (Alt)
}

fn default_text_align() -> f32 {
    0.5
}

impl Default for OverlayConfig {
    fn default() -> Self {
        Self {
            font_size: 24.0,
            bg_opacity: 0.0, // Varsayilan olarak %0 (tamamen seffaf arka plan)
            text_color_rgb: [255, 255, 255],
            bg_color_rgb: [18, 18, 18],
            window_x: 360.0,
            window_y: 840.0,
            window_w: 1200.0,
            window_h: 160.0,
            is_locked: true,
            text_align_x: 0.5,
            text_align_y: 0.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PreferredEngine {
    #[default]
    DeepLFirst,
    GoogleOnly,
    DeepLOnly,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub preferred_engine: PreferredEngine,
    pub deepl_keys: Vec<DeepLKeyEntry>,
    pub active_key_index: usize,
    pub fallback_to_google: bool,
    pub source_lang: String,
    pub target_lang: String,
    pub capture_interval_ms: u64,
    pub pixel_diff_threshold: f32,
    pub roi: SubtitleRoi,
    pub overlay: OverlayConfig,
    pub target_monitor_index: usize,
    pub target_window_title: Option<String>,
    #[serde(default = "default_auto_clear")]
    pub auto_clear_subtitles: bool,
    #[serde(default = "default_clear_delay_ms")]
    pub clear_delay_ms: u64,
    #[serde(default = "default_max_hold_timeout")]
    pub max_hold_timeout_secs: u64,
}

fn default_auto_clear() -> bool {
    true
}

fn default_clear_delay_ms() -> u64 {
    350
}

fn default_max_hold_timeout() -> u64 {
    6
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut keys = Vec::with_capacity(MAX_DEEPL_KEYS);
        for i in 1..=MAX_DEEPL_KEYS {
            keys.push(DeepLKeyEntry {
                key: String::new(),
                label: format!("Slot {}", i),
                characters_used: 0,
                status: KeyStatus::Untested,
            });
        }

        Self {
            preferred_engine: PreferredEngine::DeepLFirst,
            deepl_keys: keys,
            active_key_index: 0,
            fallback_to_google: true,
            source_lang: "en".to_string(),
            target_lang: "tr".to_string(),
            capture_interval_ms: 120,
            pixel_diff_threshold: 0.02,
            roi: SubtitleRoi::default(),
            overlay: OverlayConfig::default(),
            target_monitor_index: 0,
            target_window_title: None,
            auto_clear_subtitles: true,
            clear_delay_ms: 350,
            max_hold_timeout_secs: 6,
        }
    }
}

impl AppConfig {
    /// Sayisal ve dizin alanlarini guvenli sinirlara normalize eder.
    pub fn normalize(&mut self) {
        while self.deepl_keys.len() < MAX_DEEPL_KEYS {
            let i = self.deepl_keys.len() + 1;
            self.deepl_keys.push(DeepLKeyEntry {
                key: String::new(),
                label: format!("Slot {}", i),
                characters_used: 0,
                status: KeyStatus::Untested,
            });
        }
        if self.deepl_keys.len() > MAX_DEEPL_KEYS {
            self.deepl_keys.truncate(MAX_DEEPL_KEYS);
        }

        if self.active_key_index >= MAX_DEEPL_KEYS {
            self.active_key_index = 0;
        }

        if self.source_lang.trim().is_empty() {
            self.source_lang = "en".to_string();
        }
        if self.target_lang.trim().is_empty() {
            self.target_lang = "tr".to_string();
        }

        self.capture_interval_ms = self.capture_interval_ms.clamp(10, 60_000);
        if !self.pixel_diff_threshold.is_finite() {
            self.pixel_diff_threshold = 0.02;
        } else {
            self.pixel_diff_threshold = self.pixel_diff_threshold.clamp(0.0, 1.0);
        }

        let default_roi = SubtitleRoi::default();
        if self.roi.width == 0 {
            self.roi.width = default_roi.width;
        }
        if self.roi.height == 0 {
            self.roi.height = default_roi.height;
        }

        let default_overlay = OverlayConfig::default();
        if !self.overlay.font_size.is_finite() || self.overlay.font_size <= 0.0 {
            self.overlay.font_size = default_overlay.font_size;
        } else {
            self.overlay.font_size = self.overlay.font_size.clamp(8.0, 96.0);
        }

        if !self.overlay.bg_opacity.is_finite() {
            self.overlay.bg_opacity = default_overlay.bg_opacity;
        } else {
            self.overlay.bg_opacity = self.overlay.bg_opacity.clamp(0.0, 1.0);
        }

        if !self.overlay.window_w.is_finite() || self.overlay.window_w <= 0.0 {
            self.overlay.window_w = default_overlay.window_w;
        } else {
            self.overlay.window_w = self.overlay.window_w.max(100.0);
        }

        if !self.overlay.window_h.is_finite() || self.overlay.window_h <= 0.0 {
            self.overlay.window_h = default_overlay.window_h;
        } else {
            self.overlay.window_h = self.overlay.window_h.max(40.0);
        }

        if !self.overlay.window_x.is_finite() {
            self.overlay.window_x = default_overlay.window_x;
        }
        if !self.overlay.window_y.is_finite() {
            self.overlay.window_y = default_overlay.window_y;
        }

        if !self.overlay.text_align_x.is_finite() {
            self.overlay.text_align_x = 0.5;
        } else {
            self.overlay.text_align_x = self.overlay.text_align_x.clamp(0.0, 1.0);
        }

        if !self.overlay.text_align_y.is_finite() {
            self.overlay.text_align_y = 0.5;
        } else {
            self.overlay.text_align_y = self.overlay.text_align_y.clamp(0.0, 1.0);
        }

        self.clear_delay_ms = self.clear_delay_ms.min(60_000);
        self.max_hold_timeout_secs = self.max_hold_timeout_secs.min(3_600);
    }

    pub fn load() -> Self {
        Self::load_from_path(Path::new(CONFIG_FILE_NAME))
    }

    pub(crate) fn load_from_path(path: &Path) -> Self {
        if path.exists() {
            match fs::read_to_string(path) {
                Ok(data) => match serde_json::from_str::<AppConfig>(&data) {
                    Ok(mut cfg) => {
                        cfg.normalize();
                        return cfg;
                    }
                    Err(err) => {
                        eprintln!(
                            "[UYARI] Yapilandirma JSON ayristirilamadi ({}): {}",
                            path.display(),
                            err
                        );
                        let bak_path = format!("{}.bak", path.display());
                        let default_cfg = AppConfig::default();
                        if fs::copy(path, &bak_path).is_ok() {
                            let _ = default_cfg.save_to_path(path);
                        } else {
                            eprintln!(
                                "[UYARI] Yedek alinamadi ({}); mevcut dosya korunuyor.",
                                bak_path
                            );
                        }
                        return default_cfg;
                    }
                },
                Err(err) => {
                    // Okuma hatasinda mevcut dosyayi kesinlikle ezme!
                    eprintln!(
                        "[UYARI] Yapilandirma dosyasi okunamadi ({}): {}. Mevcut dosya korunuyor.",
                        path.display(),
                        err
                    );
                    return AppConfig::default();
                }
            }
        }

        let default_cfg = AppConfig::default();
        let _ = default_cfg.save_to_path(path);
        default_cfg
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to_path(Path::new(CONFIG_FILE_NAME))
    }

    pub(crate) fn save_to_path(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("JSON serilestirme hatasi: {}", e))?;
        fs::write(path, json).map_err(|e| format!("Dosya yazma hatasi: {}", e))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn temp_config_dir(name: &str) -> PathBuf {
        let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "x_sub_config_test_{}_{}_{}",
            name,
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp test dir olusturulamadi");
        dir
    }

    #[test]
    fn test_load_creates_default_when_missing() {
        let dir = temp_config_dir("missing");
        let cfg_path = dir.join("config.json");

        let loaded = AppConfig::load_from_path(&cfg_path);
        assert_eq!(loaded.deepl_keys.len(), MAX_DEEPL_KEYS);
        assert_eq!(loaded.active_key_index, 0);
        assert_eq!(loaded.preferred_engine, PreferredEngine::DeepLFirst);
        assert!(cfg_path.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_save_and_load_roundtrip() {
        let dir = temp_config_dir("roundtrip");
        let cfg_path = dir.join("config.json");

        let mut cfg = AppConfig {
            preferred_engine: PreferredEngine::GoogleOnly,
            active_key_index: 3,
            ..Default::default()
        };
        cfg.deepl_keys[3].key = "abc123:fx".to_string();
        cfg.deepl_keys[3].status = KeyStatus::Active;
        cfg.overlay.window_x = -1920.0;
        cfg.overlay.window_y = -120.0;

        cfg.save_to_path(&cfg_path).expect("save basarisiz");
        let loaded = AppConfig::load_from_path(&cfg_path);

        assert_eq!(loaded.preferred_engine, PreferredEngine::GoogleOnly);
        assert_eq!(loaded.active_key_index, 3);
        assert_eq!(loaded.deepl_keys[3].key, "abc123:fx");
        assert_eq!(loaded.deepl_keys[3].status, KeyStatus::Active);
        assert_eq!(loaded.overlay.window_x, -1920.0);
        assert_eq!(loaded.overlay.window_y, -120.0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_corrupt_json_creates_backup_and_restores_default() {
        let dir = temp_config_dir("corrupt");
        let cfg_path = dir.join("config.json");
        let bak_path = dir.join("config.json.bak");
        let corrupt = "{ not valid json ::: secret_key";
        fs::write(&cfg_path, corrupt).unwrap();

        let loaded = AppConfig::load_from_path(&cfg_path);
        assert_eq!(loaded.active_key_index, 0);
        assert_eq!(loaded.deepl_keys.len(), MAX_DEEPL_KEYS);
        assert_eq!(fs::read_to_string(&bak_path).unwrap(), corrupt);
        // Yeni config.json gecerli JSON olmali
        let reparsed = serde_json::from_str::<AppConfig>(&fs::read_to_string(&cfg_path).unwrap());
        assert!(reparsed.is_ok());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_read_error_preserves_existing_file() {
        let dir = temp_config_dir("read_error");
        let cfg_path = dir.join("config.json");
        // Gecersiz UTF-8 baytlari fs::read_to_string hatasina yol acar
        let invalid_utf8 = vec![0xFF, 0xFE, 0x00, 0x81, b'k', b'e', b'y'];
        fs::write(&cfg_path, &invalid_utf8).unwrap();

        let loaded = AppConfig::load_from_path(&cfg_path);
        assert_eq!(loaded.active_key_index, 0);
        // Mevcut dosya kesinlikle ezilmemis olmali
        assert_eq!(fs::read(&cfg_path).unwrap(), invalid_utf8);
        assert!(!dir.join("config.json.bak").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_load_pads_truncates_keys_and_clamps_active_index() {
        let dir = temp_config_dir("keys_clamp");
        let cfg_path = dir.join("config.json");

        // 2 anahtarli ve gecersiz active_key_index=99 JSON
        let mut small = AppConfig::default();
        small.deepl_keys.truncate(2);
        small.deepl_keys[0].key = "k1".to_string();
        small.active_key_index = 99;
        small.save_to_path(&cfg_path).unwrap();

        let loaded_small = AppConfig::load_from_path(&cfg_path);
        assert_eq!(loaded_small.deepl_keys.len(), MAX_DEEPL_KEYS);
        assert_eq!(loaded_small.deepl_keys[0].key, "k1");
        assert_eq!(loaded_small.deepl_keys[9].label, "Slot 10");
        assert_eq!(loaded_small.active_key_index, 0);

        // 14 anahtarli JSON -> 10'a kirpilir
        let mut large = AppConfig::default();
        for i in 11..=14 {
            large.deepl_keys.push(DeepLKeyEntry {
                key: format!("k{}", i),
                label: format!("Slot {}", i),
                characters_used: 0,
                status: KeyStatus::Untested,
            });
        }
        large.active_key_index = 12;
        large.save_to_path(&cfg_path).unwrap();

        let loaded_large = AppConfig::load_from_path(&cfg_path);
        assert_eq!(loaded_large.deepl_keys.len(), MAX_DEEPL_KEYS);
        assert_eq!(loaded_large.active_key_index, 0);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_normalize_clamps_invalid_numeric_fields() {
        let mut cfg = AppConfig {
            capture_interval_ms: 0,
            pixel_diff_threshold: 5.0,
            roi: SubtitleRoi {
                x: 10,
                y: 20,
                width: 0,
                height: 0,
            },
            source_lang: "   ".to_string(),
            target_lang: "".to_string(),
            ..Default::default()
        };
        cfg.overlay.font_size = -10.0;
        cfg.overlay.bg_opacity = f32::NAN;
        cfg.overlay.window_w = 0.0;
        cfg.overlay.window_h = f32::INFINITY;
        cfg.overlay.window_x = f32::NEG_INFINITY;
        cfg.overlay.window_y = -400.0;
        cfg.overlay.text_align_x = 2.0;
        cfg.overlay.text_align_y = -1.0;

        cfg.normalize();

        assert_eq!(cfg.capture_interval_ms, 10);
        assert_eq!(cfg.pixel_diff_threshold, 1.0);
        assert_eq!(cfg.roi.width, SubtitleRoi::default().width);
        assert_eq!(cfg.roi.height, SubtitleRoi::default().height);
        assert_eq!(cfg.overlay.font_size, OverlayConfig::default().font_size);
        assert_eq!(cfg.overlay.bg_opacity, 0.0);
        assert_eq!(cfg.overlay.window_w, OverlayConfig::default().window_w);
        assert_eq!(cfg.overlay.window_h, OverlayConfig::default().window_h);
        assert_eq!(cfg.overlay.window_x, OverlayConfig::default().window_x);
        assert_eq!(cfg.overlay.window_y, -400.0);
        assert_eq!(cfg.overlay.text_align_x, 1.0);
        assert_eq!(cfg.overlay.text_align_y, 0.0);
        assert_eq!(cfg.source_lang, "en");
        assert_eq!(cfg.target_lang, "tr");
    }

    #[test]
    fn test_load_serde_defaults_backward_compat() {
        let dir = temp_config_dir("serde_defaults");
        let cfg_path = dir.join("config.json");

        // preferred_engine, text_align_x/y, auto_clear_subtitles, clear_delay_ms, max_hold_timeout_secs eksik
        let legacy_json = r#"{
          "deepl_keys": [],
          "active_key_index": 0,
          "fallback_to_google": true,
          "source_lang": "en",
          "target_lang": "tr",
          "capture_interval_ms": 120,
          "pixel_diff_threshold": 0.02,
          "roi": { "x": 360, "y": 860, "width": 1200, "height": 180 },
          "overlay": {
            "font_size": 24.0,
            "bg_opacity": 0.0,
            "text_color_rgb": [255, 255, 255],
            "bg_color_rgb": [18, 18, 18],
            "window_x": 360.0,
            "window_y": 840.0,
            "window_w": 1200.0,
            "window_h": 160.0,
            "is_locked": true
          },
          "target_monitor_index": 0,
          "target_window_title": null
        }"#;
        fs::write(&cfg_path, legacy_json).unwrap();

        let loaded = AppConfig::load_from_path(&cfg_path);
        assert_eq!(loaded.preferred_engine, PreferredEngine::DeepLFirst);
        assert_eq!(loaded.overlay.text_align_x, 0.5);
        assert_eq!(loaded.overlay.text_align_y, 0.5);
        assert!(loaded.auto_clear_subtitles);
        assert_eq!(loaded.clear_delay_ms, 350);
        assert_eq!(loaded.max_hold_timeout_secs, 6);
        assert_eq!(loaded.deepl_keys.len(), MAX_DEEPL_KEYS);

        let _ = fs::remove_dir_all(&dir);
    }
}
