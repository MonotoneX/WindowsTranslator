use lru::LruCache;
use reqwest::Client;
use serde_json::Value;
use std::num::NonZeroUsize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const CACHE_CAPACITY: usize = 512;
const RATE_LIMIT_COOLDOWN: Duration = Duration::from_secs(90);

#[derive(Default)]
struct ProviderCooldowns {
    google_web_until: Option<Instant>,
    google_clients5_until: Option<Instant>,
    mymemory_until: Option<Instant>,
}

/// Google Translate service modeled after `github.com/iamtraction/google-translate`
/// (`translate.google.com/translate_a/single` with automatic GET/POST switching),
/// backed by an in-memory LRU cache and automatic rate-limit fallbacks.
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

    pub async fn translate(
        &self,
        raw_text: &str,
        source_lang: &str,
        target_lang: &str,
    ) -> Result<String, String> {
        let text = normalize_input(raw_text);
        if text.is_empty() {
            return Err("Empty text".to_string());
        }

        if !text.chars().any(|c| c.is_alphabetic()) {
            return Err("No translatable text detected".to_string());
        }

        let sl = if source_lang.trim().is_empty() {
            "auto"
        } else {
            source_lang.trim()
        };
        let tl = if target_lang.trim().is_empty() || target_lang.trim() == "auto" {
            "ar"
        } else {
            target_lang.trim()
        };

        let cache_key = format!("{sl}>{tl}:{}", text.to_lowercase());
        if let Ok(mut cache) = self.cache.lock() {
            if let Some(cached) = cache.get(&cache_key) {
                return Ok(cached.clone());
            }
        }

        let mut last_err = String::from("Translation failed");

        // Primary: iamtraction/google-translate protocol (translate.google.com/translate_a/single)
        if !self.is_cooled_down(|c| c.google_web_until) {
            match self.fetch_google_translate(&text, sl, tl).await {
                Ok(out) => {
                    self.store_cache(cache_key, &out);
                    return Ok(out);
                }
                Err((is_rate_limit, msg)) => {
                    if is_rate_limit {
                        self.set_cooldown(|c| {
                            c.google_web_until = Some(Instant::now() + RATE_LIMIT_COOLDOWN)
                        });
                    }
                    last_err = msg;
                }
            }
        }

        // Secondary fallback: clients5.google.com
        if !self.is_cooled_down(|c| c.google_clients5_until) {
            match self.fetch_google_clients5(&text, sl, tl).await {
                Ok(out) => {
                    self.store_cache(cache_key, &out);
                    return Ok(out);
                }
                Err((is_rate_limit, msg)) => {
                    if is_rate_limit {
                        self.set_cooldown(|c| {
                            c.google_clients5_until = Some(Instant::now() + RATE_LIMIT_COOLDOWN)
                        });
                    }
                    last_err = msg;
                }
            }
        }

        // Tertiary fallback: MyMemory (requires concrete source language; defaults to en if auto)
        if !self.is_cooled_down(|c| c.mymemory_until) {
            let mm_sl = if sl == "auto" { "en" } else { sl };
            match self.fetch_mymemory(&text, mm_sl, tl).await {
                Ok(out) => {
                    self.store_cache(cache_key, &out);
                    return Ok(out);
                }
                Err((is_rate_limit, msg)) => {
                    if is_rate_limit {
                        self.set_cooldown(|c| {
                            c.mymemory_until = Some(Instant::now() + RATE_LIMIT_COOLDOWN)
                        });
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

    /// Replicates `iamtraction/google-translate`'s exact query parameters and GET/POST strategy.
    async fn fetch_google_translate(
        &self,
        text: &str,
        sl: &str,
        tl: &str,
    ) -> Result<String, (bool, String)> {
        let base_query = build_google_query(sl, tl);
        let encoded_q = urlencoding::encode(text);
        let full_url = format!(
            "https://translate.google.com/translate_a/single?{base_query}&q={encoded_q}"
        );

        let response = if full_url.len() > 2048 {
            let post_url = format!("https://translate.google.com/translate_a/single?{base_query}");
            self.client
                .post(&post_url)
                .header("Content-Type", "application/x-www-form-urlencoded;charset=UTF-8")
                .body(format!("q={encoded_q}"))
                .send()
                .await
        } else {
            self.client.get(&full_url).send().await
        }
        .map_err(|e| (false, format!("Network error: {e}")))?;

        let status = response.status();
        if status.as_u16() == 429 {
            return Err((true, "Rate limited by Google Translate (429)".to_string()));
        }
        if !status.is_success() {
            return Err((false, format!("Google Translate returned HTTP {status}")));
        }

        let body: Value = response
            .json()
            .await
            .map_err(|e| (false, format!("Invalid Google Translate response: {e}")))?;

        parse_google_single_response(&body)
            .ok_or_else(|| (false, "Could not parse translation".to_string()))
    }

    async fn fetch_google_clients5(
        &self,
        text: &str,
        sl: &str,
        tl: &str,
    ) -> Result<String, (bool, String)> {
        let encoded = urlencoding::encode(text);
        let url = format!(
            "https://clients5.google.com/translate_a/t?client=dict-chrome-ex&sl={}&tl={}&q={encoded}",
            urlencoding::encode(sl),
            urlencoding::encode(tl)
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

    async fn fetch_mymemory(
        &self,
        text: &str,
        sl: &str,
        tl: &str,
    ) -> Result<String, (bool, String)> {
        let encoded = urlencoding::encode(text);
        let pair = format!("{sl}|{tl}");
        let langpair = urlencoding::encode(&pair);
        let url = format!("https://api.mymemory.translated.net/get?q={encoded}&langpair={langpair}");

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
}

fn build_google_query(sl: &str, tl: &str) -> String {
    let sl_enc = urlencoding::encode(sl);
    let tl_enc = urlencoding::encode(tl);
    format!(
        "client=gtx&sl={sl_enc}&tl={tl_enc}&hl={tl_enc}&dt=at&dt=bd&dt=ex&dt=ld&dt=md&dt=qca&dt=rw&dt=rm&dt=ss&dt=t&ie=UTF-8&oe=UTF-8&otf=1&ssel=0&tsel=0&kc=7"
    )
}

pub fn normalize_input(raw: &str) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > 1500 {
        collapsed.chars().take(1500).collect()
    } else {
        collapsed
    }
}

fn parse_google_single_response(body: &Value) -> Option<String> {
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
    fn builds_iamtraction_google_query() {
        let q = build_google_query("en", "ar");
        assert!(q.contains("client=gtx"));
        assert!(q.contains("sl=en"));
        assert!(q.contains("tl=ar"));
        assert!(q.contains("hl=ar"));
        assert!(q.contains("dt=t"));
        assert!(q.contains("kc=7"));
    }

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
            parse_google_single_response(&sample),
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
}
