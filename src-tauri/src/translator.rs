use lru::LruCache;
use reqwest::Client;
use serde_json::Value;
use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::time::Duration;

const CACHE_CAPACITY: usize = 512;

/// English-to-Arabic translator with an in-memory LRU cache.
/// Designed so additional backends (DeepL, Azure, OpenAI/Gemini, offline) can be swapped in easily.
pub struct TranslatorService {
    client: Client,
    cache: Mutex<LruCache<String, String>>,
}

impl TranslatorService {
    pub fn new() -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            client,
            cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(CACHE_CAPACITY).expect("non-zero cache capacity"),
            )),
        }
    }

    pub async fn translate_en_to_ar(&self, raw_text: &str) -> Result<String, String> {
        let text = normalize_input(raw_text);
        if text.is_empty() {
            return Err("Empty text".to_string());
        }

        // Skip if text has no Latin letters (e.g., already Arabic or pure numbers/symbols)
        if !text.chars().any(|c| c.is_ascii_alphabetic()) {
            return Err("No English text detected".to_string());
        }

        let cache_key = text.to_lowercase();
        if let Ok(mut cache) = self.cache.lock() {
            if let Some(cached) = cache.get(&cache_key) {
                return Ok(cached.clone());
            }
        }

        let translated = self.fetch_google_free(&text).await?;

        if let Ok(mut cache) = self.cache.lock() {
            cache.put(cache_key, translated.clone());
        }

        Ok(translated)
    }

    async fn fetch_google_free(&self, text: &str) -> Result<String, String> {
        let encoded = urlencoding::encode(text);
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl=en&tl=ar&dt=t&q={encoded}"
        );

        let response = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Network error: {e}"))?;

        if !response.status().is_success() {
            return Err(format!("Translation service returned HTTP {}", response.status()));
        }

        let body: Value = response
            .json()
            .await
            .map_err(|e| format!("Invalid translation response: {e}"))?;

        parse_google_response(&body).ok_or_else(|| "Could not parse Arabic translation".to_string())
    }
}

pub fn normalize_input(raw: &str) -> String {
    let collapsed: String = raw
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    // Keep requests concise and responsive
    if collapsed.chars().count() > 400 {
        collapsed.chars().take(400).collect()
    } else {
        collapsed
    }
}

fn parse_google_response(body: &Value) -> Option<String> {
    let sentences = body.get(0)?.as_array()?;
    let mut out = String::new();
    for segment in sentences {
        if let Some(part) = segment.get(0).and_then(|v| v.as_str()) {
            out.push_str(part);
        }
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_google_translate_segments() {
        let sample = serde_json::json!([
            [
                ["مرحباً ", "Hello ", null, null, 1],
                ["بالعالم", "world", null, null, 1]
            ],
            null,
            "en"
        ]);
        assert_eq!(
            parse_google_response(&sample),
            Some("مرحباً بالعالم".to_string())
        );
    }

    #[test]
    fn normalizes_whitespace() {
        assert_eq!(normalize_input("  hello \n\t  world  "), "hello world");
    }
}
