use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug)]
pub enum DeepLError {
    QuotaExceeded(String), // HTTP 456
    InvalidAuth(String),   // HTTP 403
    RateLimited(String),   // HTTP 429
    Network(String),
    Other(u16, String),
}

#[derive(Serialize)]
struct TranslateRequest<'a> {
    text: Vec<&'a str>,
    target_lang: &'a str,
    source_lang: &'a str,
}

#[derive(Deserialize)]
struct TranslateResponse {
    translations: Vec<TranslationItem>,
}

#[derive(Deserialize)]
struct TranslationItem {
    text: String,
}

#[derive(Deserialize)]
pub struct UsageResponse {
    pub character_count: usize,
    pub character_limit: usize,
}

pub struct DeepLClient {
    client: Client,
    base_url_override: Option<String>,
}

impl Default for DeepLClient {
    fn default() -> Self {
        Self::new()
    }
}

impl DeepLClient {
    pub fn new() -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap_or_default();
        Self {
            client,
            base_url_override: None,
        }
    }

    /// Test amacli: istekleri verilen taban URL'ye yonlendirir.
    #[cfg(test)]
    pub fn with_base_url(base_url: &str) -> Self {
        let mut c = Self::new();
        c.base_url_override = Some(base_url.trim_end_matches('/').to_string());
        c
    }

    fn get_base_url(&self, api_key: &str) -> String {
        if let Some(url) = &self.base_url_override {
            return url.clone();
        }
        if api_key.trim().ends_with(":fx") {
            "https://api-free.deepl.com/v2".to_string()
        } else {
            "https://api.deepl.com/v2".to_string()
        }
    }

    /// Anahtarin gecerliligini ve bakiye/kullanimini test eder
    pub async fn check_usage(&self, api_key: &str) -> Result<UsageResponse, DeepLError> {
        let trimmed_key = api_key.trim();
        if trimmed_key.is_empty() {
            return Err(DeepLError::InvalidAuth("Anahtar bos".to_string()));
        }

        let url = format!("{}/usage", self.get_base_url(trimmed_key));
        let resp = self
            .client
            .get(&url)
            .header("Authorization", format!("DeepL-Auth-Key {}", trimmed_key))
            .send()
            .await
            .map_err(|e| DeepLError::Network(format!("Ag hatasi: {}", e)))?;

        let status = resp.status().as_u16();
        if status == 200 {
            let usage = resp
                .json::<UsageResponse>()
                .await
                .map_err(|e| DeepLError::Network(format!("JSON cozumleme hatasi: {}", e)))?;
            Ok(usage)
        } else if status == 403 {
            Err(DeepLError::InvalidAuth(
                "Gecersiz API anahtari (403)".to_string(),
            ))
        } else if status == 456 {
            Err(DeepLError::QuotaExceeded("Kota doldu (456)".to_string()))
        } else if status == 429 {
            Err(DeepLError::RateLimited("Cok fazla istek (429)".to_string()))
        } else {
            let text = resp.text().await.unwrap_or_default();
            Err(DeepLError::Other(status, text))
        }
    }

    /// Metni hedef dile cevirir
    pub async fn translate(
        &self,
        api_key: &str,
        text: &str,
        source_lang: &str,
        target_lang: &str,
    ) -> Result<String, DeepLError> {
        let trimmed_key = api_key.trim();
        if trimmed_key.is_empty() {
            return Err(DeepLError::InvalidAuth("Anahtar bos".to_string()));
        }
        let trimmed_text = text.trim();
        if trimmed_text.is_empty() {
            return Ok(String::new());
        }

        let url = format!("{}/translate", self.get_base_url(trimmed_key));
        let body = TranslateRequest {
            text: vec![trimmed_text],
            target_lang,
            source_lang,
        };

        let resp = self
            .client
            .post(&url)
            .header("Authorization", format!("DeepL-Auth-Key {}", trimmed_key))
            .json(&body)
            .send()
            .await
            .map_err(|e| DeepLError::Network(format!("Ag hatasi: {}", e)))?;

        let status = resp.status().as_u16();
        if status == 200 {
            let res = resp
                .json::<TranslateResponse>()
                .await
                .map_err(|e| DeepLError::Network(format!("JSON cozumleme hatasi: {}", e)))?;
            if let Some(first) = res.translations.into_iter().next() {
                if first.text.trim().is_empty() {
                    Err(DeepLError::Other(
                        200,
                        "DeepL bos ceviri metni dondurdu".to_string(),
                    ))
                } else {
                    Ok(first.text)
                }
            } else {
                Err(DeepLError::Other(
                    200,
                    "DeepL bos ceviri dizisi dondurdu".to_string(),
                ))
            }
        } else if status == 456 {
            Err(DeepLError::QuotaExceeded("Kota doldu (456)".to_string()))
        } else if status == 403 {
            Err(DeepLError::InvalidAuth(
                "Gecersiz API anahtari (403)".to_string(),
            ))
        } else if status == 429 {
            Err(DeepLError::RateLimited("Cok fazla istek (429)".to_string()))
        } else {
            let body_text = resp.text().await.unwrap_or_default();
            Err(DeepLError::Other(status, body_text))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn spawn_mock_server<F>(handler: F) -> String
    where
        F: Fn(&str) -> (&'static str, String) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handler = std::sync::Arc::new(handler);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = match stream {
                    Ok(s) => s,
                    Err(_) => break,
                };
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
        format!("http://{}", addr)
    }

    #[test]
    fn test_get_base_url_free_vs_pro() {
        let client = DeepLClient::new();
        assert_eq!(
            client.get_base_url("  abc123:fx  "),
            "https://api-free.deepl.com/v2"
        );
        assert_eq!(
            client.get_base_url("pro-secret-key"),
            "https://api.deepl.com/v2"
        );
    }

    #[tokio::test]
    async fn test_translate_empty_key_and_empty_text() {
        let client = DeepLClient::new();
        assert!(matches!(
            client.translate("   ", "Hello", "en", "tr").await,
            Err(DeepLError::InvalidAuth(_))
        ));
        assert_eq!(
            client
                .translate("valid-key:fx", "   \n\t ", "en", "tr")
                .await
                .unwrap(),
            ""
        );
    }

    #[tokio::test]
    async fn test_translate_empty_translations_and_errors() {
        let url = spawn_mock_server(|req| {
            if req.contains("empty-arr") {
                ("200 OK", r#"{"translations":[]}"#.to_string())
            } else if req.contains("html-resp") {
                ("200 OK", "<html><body>Blocked</body></html>".to_string())
            } else if req.contains("bad-req") {
                ("400 Bad Request", r#"{"message":"Bad lang"}"#.to_string())
            } else {
                (
                    "200 OK",
                    r#"{"translations":[{"text":"Merhaba"}]}"#.to_string(),
                )
            }
        });

        let client = DeepLClient::with_base_url(&url);

        assert!(matches!(
            client.translate("k", "empty-arr", "en", "tr").await,
            Err(DeepLError::Other(200, _))
        ));
        assert!(matches!(
            client.translate("k", "html-resp", "en", "tr").await,
            Err(DeepLError::Network(_))
        ));
        assert!(matches!(
            client.translate("k", "bad-req", "en", "tr").await,
            Err(DeepLError::Other(400, _))
        ));
        assert_eq!(
            client.translate("k", "Hello", "en", "tr").await.unwrap(),
            "Merhaba"
        );
    }

    #[tokio::test]
    async fn test_check_usage_all_status_codes() {
        let url = spawn_mock_server(|req| {
            if req.contains("DeepL-Auth-Key ok-key") {
                (
                    "200 OK",
                    r#"{"character_count":1234,"character_limit":500000}"#.to_string(),
                )
            } else if req.contains("DeepL-Auth-Key auth-err") {
                ("403 Forbidden", String::new())
            } else if req.contains("DeepL-Auth-Key quota-err") {
                ("456 Quota Exceeded", String::new())
            } else if req.contains("DeepL-Auth-Key rate-err") {
                ("429 Too Many Requests", String::new())
            } else {
                ("503 Service Unavailable", "busy".to_string())
            }
        });

        let client = DeepLClient::with_base_url(&url);

        let usage = client.check_usage("ok-key").await.unwrap();
        assert_eq!(usage.character_count, 1234);
        assert_eq!(usage.character_limit, 500000);

        assert!(matches!(
            client.check_usage("auth-err").await,
            Err(DeepLError::InvalidAuth(_))
        ));
        assert!(matches!(
            client.check_usage("quota-err").await,
            Err(DeepLError::QuotaExceeded(_))
        ));
        assert!(matches!(
            client.check_usage("rate-err").await,
            Err(DeepLError::RateLimited(_))
        ));
        assert!(matches!(
            client.check_usage("srv-err").await,
            Err(DeepLError::Other(503, _))
        ));
    }
}
