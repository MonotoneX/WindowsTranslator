use crate::config::TranslationProvider;
use lru::LruCache;
use reqwest::Client;
use serde_json::{json, Value};
use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CACHE_CAPACITY: usize = 512;
const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(90);

#[derive(Default)]
struct ProviderCooldowns {
    google_gtx_until: Option<Instant>,
    google_clients5_until: Option<Instant>,
    mymemory_until: Option<Instant>,
}

/// English-to-Arabic translator with an in-memory LRU cache and automatic multi-provider fallback.
/// If Google's free endpoint returns HTTP 429, it cools down that provider and seamlessly falls back
/// to secondary free endpoints so hover lookups stay responsive.
pub struct TranslatorService {
    client: Client,
    cache: Mutex<LruCache<String, String>>,
    cooldowns: Mutex<ProviderCooldowns>,
}

impl TranslatorService {
    pub fn new() -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(8))
            .user_agent(
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36",
            )
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            client,
            cache: Mutex::new(LruCache::new(
                NonZeroUsize::new(CACHE_CAPACITY).expect("non-zero cache capacity"),
            )),
            cooldowns: Mutex::new(ProviderCooldowns::default()),
        }
    }

    pub async fn translate_en_to_ar(
        &self,
        raw_text: &str,
        provider: TranslationProvider,
        deepl_api_key: &str,
    ) -> Result<String, String> {
        let text = normalize_input(raw_text);
        if text.is_empty() {
            return Err("Empty text".to_string());
        }

        // Skip if text has no Latin letters (e.g., already Arabic or pure numbers/symbols)
        if !text.chars().any(|c| c.is_ascii_alphabetic()) {
            return Err("No English text detected".to_string());
        }

        let provider_tag = match provider {
            TranslationProvider::Free => "free",
            TranslationProvider::Deepl => "deepl",
        };
        let cache_key = format!("{provider_tag}:{}", text.to_lowercase());
        if let Ok(mut cache) = self.cache.lock() {
            if let Some(cached) = cache.get(&cache_key) {
                return Ok(cached.clone());
            }
        }

        if provider == TranslationProvider::Deepl {
            let ar = self.fetch_deepl(&text, deepl_api_key).await?;
            self.store_cache(cache_key, &ar);
            return Ok(ar);
        }

        let mut last_err = String::from("All translation providers failed");

        // Provider 1: Google Translate (gtx)
        if !self.is_cooled_down(|c| c.google_gtx_until) {
            match self.fetch_google_gtx(&text).await {
                Ok(ar) => {
                    self.store_cache(cache_key, &ar);
                    return Ok(ar);
                }
                Err((is_rate_limit, msg)) => {
                    if is_rate_limit {
                        self.set_cooldown(|c| c.google_gtx_until = Some(Instant::now() + RATE_LIMIT_COOLDOWN));
                    }
                    last_err = msg;
                }
            }
        }

        // Provider 2: Google Translate (clients5)
        if !self.is_cooled_down(|c| c.google_clients5_until) {
            match self.fetch_google_clients5(&text).await {
                Ok(ar) => {
                    self.store_cache(cache_key, &ar);
                    return Ok(ar);
                }
                Err((is_rate_limit, msg)) => {
                    if is_rate_limit {
                        self.set_cooldown(|c| c.google_clients5_until = Some(Instant::now() + RATE_LIMIT_COOLDOWN));
                    }
                    last_err = msg;
                }
            }
        }

        // Provider 3: MyMemory free translation API (completely separate quota)
        if !self.is_cooled_down(|c| c.mymemory_until) {
            match self.fetch_mymemory(&text).await {
                Ok(ar) => {
                    self.store_cache(cache_key, &ar);
                    return Ok(ar);
                }
                Err((is_rate_limit, msg)) => {
                    if is_rate_limit {
                        self.set_cooldown(|c| c.mymemory_until = Some(Instant::now() + RATE_LIMIT_COOLDOWN));
                    }
                    last_err = msg;
                }
            }
        }

        Err(last_err)
    }

    fn store_cache(&self, key: String, value: &str) {
        if let Ok(mut cache) = self.cache.lock() {
            cache.put(key, value.to_string());
        }
    }

    fn is_cooled_down<F: FnOnce(&ProviderCooldowns) -> Option<Instant>>(&self, getter: F) -> bool {
        if let Ok(guard) = self.cooldowns.lock() {
            if let Some(until) = getter(&guard) {
                return Instant::now() < until;
            }
        }
        false
    }

    fn set_cooldown<F: FnOnce(&mut ProviderCooldowns)>(&self, setter: F) {
        if let Ok(mut guard) = self.cooldowns.lock() {
            setter(&mut guard);
        }
    }

    async fn fetch_google_gtx(&self, text: &str) -> Result<String, (bool, String)> {
        let encoded = urlencoding::encode(text);
        let url = format!(
            "https://translate.googleapis.com/translate_a/single?client=gtx&sl=en&tl=ar&dt=t&q={encoded}"
        );

        let response = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| (false, format!("Network error: {e}")))?;

        let status = response.status();
        if status.as_u16() == 429 {
            return Err((true, "Rate limited by Google Translate (429)".to_string()));
        }
        if !status.is_success() {
            return Err((false, format!("Translation service returned HTTP {status}")));
        }

        let body: Value = response
            .json()
            .await
            .map_err(|e| (false, format!("Invalid translation response: {e}")))?;

        parse_google_gtx_response(&body)
            .ok_or_else(|| (false, "Could not parse Arabic translation".to_string()))
    }

    async fn fetch_google_clients5(&self, text: &str) -> Result<String, (bool, String)> {
        let encoded = urlencoding::encode(text);
        let url = format!(
            "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl=en&tl=ar&q={encoded}"
        );

        let response = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| (false, format!("Network error: {e}")))?;

        let status = response.status();
        if status.as_u16() == 429 {
            return Err((true, "Rate limited by secondary Google endpoint (429)".to_string()));
        }
        if !status.is_success() {
            return Err((false, format!("Secondary endpoint returned HTTP {status}")));
        }

        let body: Value = response
            .json()
            .await
            .map_err(|e| (false, format!("Invalid secondary response: {e}")))?;

        parse_google_clients5_response(&body)
            .ok_or_else(|| (false, "Could not parse secondary translation".to_string()))
    }

    async fn fetch_mymemory(&self, text: &str) -> Result<String, (bool, String)> {
        let encoded = urlencoding::encode(text);
        let url = format!("https://api.mymemory.translated.net/get?q={encoded}&langpair=en|ar");

        let response = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| (false, format!("Network error: {e}")))?;

        let status = response.status();
        if status.as_u16() == 429 {
            return Err((true, "Rate limited by MyMemory (429)".to_string()));
        }
        if !status.is_success() {
            return Err((false, format!("MyMemory returned HTTP {status}")));
        }

        let body: Value = response
            .json()
            .await
            .map_err(|e| (false, format!("Invalid MyMemory response: {e}")))?;

        parse_mymemory_response(&body)
            .ok_or_else(|| (false, "MyMemory quota exceeded or empty result".to_string()))
    }

    async fn fetch_deepl(&self, text: &str, api_key: &str) -> Result<String, String> {
        let key = api_key.trim();
        if key.is_empty() {
            return Err("DeepL API key is missing — add it in Settings".to_string());
        }

        let endpoint = deepl_endpoint_for_key(key);
        let response = self
            .client
            .post(endpoint)
            .header("Authorization", format!("DeepL-Auth-Key {key}"))
            .json(&json!({
                "text": [text],
                "source_lang": "EN",
                "target_lang": "AR"
            }))
            .send()
            .await
            .map_err(|e| format!("DeepL network error: {e}"))?;

        let status = response.status();
        if status.as_u16() == 403 {
            return Err("DeepL rejected the API key (HTTP 403)".to_string());
        }
        if status.as_u16() == 456 {
            return Err("DeepL character quota exceeded (HTTP 456)".to_string());
        }
        if status.as_u16() == 429 {
            return Err("DeepL rate limit reached (HTTP 429)".to_string());
        }
        if !status.is_success() {
            return Err(format!("DeepL returned HTTP {status}"));
        }

        let body: Value = response
            .json()
            .await
            .map_err(|e| format!("Invalid DeepL response: {e}"))?;

        parse_deepl_response(&body)
            .ok_or_else(|| "Could not parse DeepL Arabic translation".to_string())
    }
}

pub fn normalize_input(raw: &str) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > 1200 {
        collapsed.chars().take(1200).collect()
    } else {
        collapsed
    }
}

fn deepl_endpoint_for_key(api_key: &str) -> &'static str {
    if api_key.trim().ends_with(":fx") {
        "https://api-free.deepl.com/v2/translate"
    } else {
        "https://api.deepl.com/v2/translate"
    }
}

fn parse_deepl_response(body: &Value) -> Option<String> {
    let text = body
        .get("translations")?
        .as_array()?
        .first()?
        .get("text")?
        .as_str()?
        .trim();
    if text.is_empty() {
        None
    } else {
        Some(text.to_string())
    }
}

fn parse_google_gtx_response(body: &Value) -> Option<String> {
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

fn parse_google_clients5_response(body: &Value) -> Option<String> {
    let arr = body.as_array()?;
    let first = arr.first()?;
    if let Some(s) = first.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    if let Some(inner) = first.as_array() {
        if let Some(s) = inner.first().and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            return (!trimmed.is_empty()).then(|| trimmed.to_string());
        }
    }
    None
}

fn parse_mymemory_response(body: &Value) -> Option<String> {
    let status = body.get("responseStatus").and_then(|v| v.as_u64()).unwrap_or(200);
    if status == 429 {
        return None;
    }
    let translated = body
        .get("responseData")?
        .get("translatedText")?
        .as_str()?
        .trim();
    if translated.is_empty() || translated.contains("MYMEMORY WARNING") {
        None
    } else {
        Some(translated.to_string())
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
            parse_google_gtx_response(&sample),
            Some("مرحباً بالعالم".to_string())
        );
    }

    #[test]
    fn parses_google_clients5_formats() {
        assert_eq!(
            parse_google_clients5_response(&serde_json::json!(["مرحبا"])),
            Some("مرحبا".to_string())
        );
        assert_eq!(
            parse_google_clients5_response(&serde_json::json!([["مرحبا", "en"]])),
            Some("مرحبا".to_string())
        );
    }

    #[test]
    fn parses_mymemory_response() {
        let ok = serde_json::json!({
            "responseStatus": 200,
            "responseData": { "translatedText": "مرن" }
        });
        assert_eq!(parse_mymemory_response(&ok), Some("مرن".to_string()));

        let limited = serde_json::json!({
            "responseStatus": 429,
            "responseData": { "translatedText": "MYMEMORY WARNING: ..." }
        });
        assert_eq!(parse_mymemory_response(&limited), None);
    }

    #[test]
    fn normalizes_whitespace() {
        assert_eq!(normalize_input("  hello \n\t  world  "), "hello world");
    }

    #[test]
    fn selects_deepl_endpoint_and_parses_response() {
        assert_eq!(
            deepl_endpoint_for_key("abc-123:fx"),
            "https://api-free.deepl.com/v2/translate"
        );
        assert_eq!(
            deepl_endpoint_for_key("abc-123-pro"),
            "https://api.deepl.com/v2/translate"
        );
        let sample = serde_json::json!({
            "translations": [{ "detected_source_language": "EN", "text": "مرحباً بالعالم" }]
        });
        assert_eq!(
            parse_deepl_response(&sample),
            Some("مرحباً بالعالم".to_string())
        );
    }
}
