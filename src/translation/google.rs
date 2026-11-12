use reqwest::Client;
use std::time::Duration;

const DEFAULT_GOOGLE_ENDPOINT: &str = "https://translate.googleapis.com/translate_a/single";
const MAX_GOOGLE_INPUT_CHARS: usize = 5000;
const MAX_ENCODED_QUERY_BYTES: usize = 1800;

pub struct GoogleTranslateClient {
    client: Client,
    base_url_override: Option<String>,
}

impl Default for GoogleTranslateClient {
    fn default() -> Self {
        Self::new()
    }
}

impl GoogleTranslateClient {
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

    #[cfg(test)]
    pub fn with_base_url(base_url: &str) -> Self {
        let mut c = Self::new();
        c.base_url_override = Some(base_url.trim_end_matches('/').to_string());
        c
    }

    fn endpoint_url(&self) -> &str {
        self.base_url_override
            .as_deref()
            .unwrap_or(DEFAULT_GOOGLE_ENDPOINT)
    }

    /// Google Translate public endpoint ile ucretsiz ve anahtarsiz cevirir.
    pub async fn translate(
        &self,
        text: &str,
        source_lang: &str,
        target_lang: &str,
    ) -> Result<String, String> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(String::new());
        }

        if trimmed.chars().count() > MAX_GOOGLE_INPUT_CHARS {
            return Err(format!(
                "Google Translate metin siniri asildi (maks {} karakter)",
                MAX_GOOGLE_INPUT_CHARS
            ));
        }

        let target = target_lang.trim();
        if target.is_empty() {
            return Err("Google Translate hedef dil bos olamaz".to_string());
        }
        let source = match source_lang.trim() {
            "" => "auto",
            s => s,
        };

        let sl_enc = urlencoding(source);
        let tl_enc = urlencoding(target);
        let chunks = split_text_for_query(trimmed, MAX_ENCODED_QUERY_BYTES);

        let mut parts = Vec::with_capacity(chunks.len());
        for chunk in chunks {
            let translated = self.translate_chunk(&chunk, &sl_enc, &tl_enc).await?;
            parts.push(translated);
        }

        Ok(parts.join(" "))
    }

    async fn translate_chunk(
        &self,
        chunk: &str,
        sl_enc: &str,
        tl_enc: &str,
    ) -> Result<String, String> {
        let url = format!(
            "{}?client=gtx&sl={}&tl={}&dt=t&q={}",
            self.endpoint_url(),
            sl_enc,
            tl_enc,
            urlencoding(chunk)
        );

        let resp = self
            .client
            .get(&url)
            .header("User-Agent", "Mozilla/5.0")
            .send()
            .await
            .map_err(|e| format!("Google Translate ag hatasi: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("Google Translate HTTP hatasi: {}", resp.status()));
        }

        let json_val = resp
            .json::<serde_json::Value>()
            .await
            .map_err(|e| format!("Google Translate yanit cozumlenemedi: {}", e))?;

        parse_google_response(&json_val)
    }
}

fn parse_google_response(json_val: &serde_json::Value) -> Result<String, String> {
    // Yanit yapisi: [[[ "Cevrilen Cumle", "Orijinal Cumle", null, null, 1 ], ...], ...]
    let mut result_text = String::new();
    if let Some(sentences) = json_val.get(0).and_then(|v| v.as_array()) {
        for sentence in sentences {
            if let Some(part) = sentence.get(0).and_then(|v| v.as_str()) {
                result_text.push_str(part);
            }
        }
    }

    if result_text.trim().is_empty() {
        Err("Google Translate metin cikartilamadi".to_string())
    } else {
        Ok(result_text)
    }
}

fn char_encoded_len(ch: char) -> usize {
    let mut buf = [0u8; 4];
    let bytes = ch.encode_utf8(&mut buf).as_bytes();
    bytes
        .iter()
        .map(|&byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => 1,
            _ => 3,
        })
        .sum()
}

fn split_text_for_query(input: &str, max_encoded_bytes: usize) -> Vec<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    let mut chunks = Vec::new();
    let mut start = 0usize;
    let len = trimmed.len();

    while start < len {
        // Baslangictaki bosluklari atla
        while let Some(ch) = trimmed[start..].chars().next() {
            if ch.is_whitespace() {
                start += ch.len_utf8();
            } else {
                break;
            }
        }
        if start >= len {
            break;
        }

        let mut acc_encoded = 0usize;
        let mut last_space: Option<usize> = None;
        let mut split_at = len;

        for (rel_idx, ch) in trimmed[start..].char_indices() {
            let abs_idx = start + rel_idx;
            let ch_enc = char_encoded_len(ch);
            if acc_encoded + ch_enc > max_encoded_bytes && abs_idx > start {
                split_at = match last_space {
                    Some(sp) if sp > start => sp,
                    _ => abs_idx,
                };
                break;
            }
            acc_encoded += ch_enc;
            if ch.is_whitespace() {
                last_space = Some(abs_idx);
            }
        }

        let piece = trimmed[start..split_at].trim();
        if !piece.is_empty() {
            chunks.push(piece.to_string());
        }
        start = split_at;
    }

    chunks
}

pub(crate) fn urlencoding(input: &str) -> String {
    let mut encoded = String::new();
    for byte in input.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            b' ' => encoded.push_str("%20"),
            _ => {
                encoded.push_str(&format!("%{:02X}", byte));
            }
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn spawn_mock_google<F>(handler: F) -> (String, Arc<AtomicUsize>)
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

    #[test]
    fn test_urlencoding_reserved_and_utf8() {
        assert_eq!(
            urlencoding("a=1&b=2? c+d"),
            "a%3D1%26b%3D2%3F%20c%2Bd"
        );
        assert_eq!(urlencoding("şğü"), "%C5%9F%C4%9F%C3%BC");
        assert_eq!(urlencoding("A-Z_0.9~"), "A-Z_0.9~");
    }

    #[test]
    fn test_split_text_for_query_respects_limit_and_utf8() {
        let text = "Merhaba dünya ".repeat(200);
        let chunks = split_text_for_query(&text, 100);
        assert!(chunks.len() > 1);
        for chunk in &chunks {
            assert!(urlencoding(chunk).len() <= 100);
        }

        // Bosluksuz uzun Turkce metin UTF-8 karakter sinirindan bolunebilmeli
        let dense = "ş".repeat(50);
        let dense_chunks = split_text_for_query(&dense, 20);
        assert!(dense_chunks.len() > 1);
        assert_eq!(dense_chunks.concat(), dense);
    }

    #[tokio::test]
    async fn test_translate_empty_and_too_long_rejected() {
        let client = GoogleTranslateClient::new();
        assert_eq!(client.translate("   \n ", "en", "tr").await.unwrap(), "");

        let too_long = "a".repeat(MAX_GOOGLE_INPUT_CHARS + 1);
        let err = client.translate(&too_long, "en", "tr").await.unwrap_err();
        assert!(err.contains("siniri asildi"));

        let empty_tl = client.translate("Hello", "en", "  ").await.unwrap_err();
        assert!(empty_tl.contains("hedef dil"));
    }

    #[tokio::test]
    async fn test_translate_mock_encodes_params_and_parses_segments() {
        let (url, hits) = spawn_mock_google(|req| {
            // sl ve tl parametrelerinin URL-encoded oldugunu dogrula
            assert!(req.contains("sl=en%26x&tl=pt%20BR"));
            (
                "200 OK",
                r#"[[["Merhaba ", "Hello ", null, null, 1],["dunya", "world", null, null, 1]]]"#
                    .to_string(),
            )
        });

        let client = GoogleTranslateClient::with_base_url(&url);
        let out = client.translate("Hello world", "en&x", "pt BR").await.unwrap();
        assert_eq!(out, "Merhaba dunya");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn test_translate_mock_chunks_large_payload() {
        let (url, hits) = spawn_mock_google(|_req| {
            (
                "200 OK",
                r#"[[["parca", "chunk", null, null, 1]]]"#.to_string(),
            )
        });

        let client = GoogleTranslateClient::with_base_url(&url);
        // Turkce karakterlerle URL-encoded boyutunu 1800 byte ustune cikar (ama <= 5000 karakter)
        let big_text = "şğüöçı ".repeat(150);
        let out = client.translate(&big_text, "tr", "en").await.unwrap();
        assert!(hits.load(Ordering::SeqCst) >= 2);
        assert!(out.contains("parca"));
    }

    #[tokio::test]
    async fn test_translate_mock_error_responses() {
        let (url, _) = spawn_mock_google(|req| {
            if req.contains("q=rate") {
                ("429 Too Many Requests", String::new())
            } else if req.contains("q=html") {
                ("200 OK", "<html>Captcha</html>".to_string())
            } else {
                ("200 OK", "[[[]]]".to_string())
            }
        });

        let client = GoogleTranslateClient::with_base_url(&url);
        let e429 = client.translate("rate", "en", "tr").await.unwrap_err();
        assert!(e429.contains("429"));

        let ehtml = client.translate("html", "en", "tr").await.unwrap_err();
        assert!(ehtml.contains("cozumlenemedi"));

        let eempty = client.translate("empty", "en", "tr").await.unwrap_err();
        assert!(eempty.contains("cikartilamadi"));
    }
}
