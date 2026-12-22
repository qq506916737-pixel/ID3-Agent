//! HTTP transport with bounded per-host 429 cooldowns, exponential retry + jitter, and cookie jar.

use crate::errors::{Result, SpotApiError};
use crate::protocol::user_agent::{UserAgentInfo, DEFAULT_CHROME_UA};
use reqwest::cookie::Jar;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{Client, Method, Proxy};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use tokio::time::sleep;
use url::Url;

const MAX_TRACKED_COOLDOWNS: usize = 128;
const MAX_COOLDOWN_SLEEP_SECS: f64 = 3600.0;
const DEFAULT_MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

pub const SPOTIFY_COOKIE_URLS: &[&str] = &[
    "https://open.spotify.com",
    "https://www.spotify.com",
    "https://spotify.com",
    "https://accounts.spotify.com",
    "https://api.spotify.com",
    "https://api-partner.spotify.com",
    "https://spclient.wg.spotify.com",
    "https://dealer.spotify.com",
    "https://gds.spotify.com",
    "https://analytics.spotify.com",
];

fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 425 | 500 | 502 | 503 | 504)
}

/// Thread-safe per-host cooldown table honoring Spotify `429 Too Many Requests` / `Retry-After`.
#[derive(Debug, Default)]
pub struct RateLimiter {
    resume_at: Mutex<HashMap<String, Instant>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn wait(&self, host: &str) {
        let key = host.trim_end_matches('.').to_ascii_lowercase();
        loop {
            let remaining = {
                let mut map = self.resume_at.lock().unwrap();
                match map.get(&key).copied() {
                    None => return,
                    Some(deadline) => {
                        let now = Instant::now();
                        if deadline <= now {
                            map.remove(&key);
                            return;
                        }
                        deadline.saturating_duration_since(now)
                    }
                }
            };
            let capped = remaining.min(Duration::from_secs_f64(MAX_COOLDOWN_SLEEP_SECS));
            sleep(capped).await;
        }
    }

    pub fn pause(&self, host: &str, seconds: f64) {
        if !seconds.is_finite() || seconds < 0.0 {
            return;
        }
        let key = host.trim_end_matches('.').to_ascii_lowercase();
        let now = Instant::now();
        let deadline = now + Duration::from_secs_f64(seconds.min(MAX_COOLDOWN_SLEEP_SECS));
        let mut map = self.resume_at.lock().unwrap();
        if !map.contains_key(&key) && map.len() >= MAX_TRACKED_COOLDOWNS {
            map.retain(|_, v| *v > now);
            if map.len() >= MAX_TRACKED_COOLDOWNS {
                if let Some(soonest_key) = map
                    .iter()
                    .min_by_key(|(_, v)| **v)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&soonest_key);
                }
            }
        }
        map.entry(key)
            .and_modify(|e| {
                if deadline > *e {
                    *e = deadline;
                }
            })
            .or_insert(deadline);
    }

    pub fn active_hosts(&self) -> usize {
        self.resume_at.lock().unwrap().len()
    }
}

static SHARED_RATE_LIMITER: LazyLock<Arc<RateLimiter>> =
    LazyLock::new(|| Arc::new(RateLimiter::new()));

/// Normalized HTTP response returned by `HttpClient`.
#[derive(Clone, Debug)]
pub struct HttpResponse {
    pub status: u16,
    pub url: String,
    pub headers: HashMap<String, String>,
    pub text: String,
    pub json: Option<Value>,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

/// Request options for `HttpClient::request`.
#[derive(Clone, Debug, Default)]
pub struct RequestOptions {
    pub headers: Vec<(String, String)>,
    pub query: Vec<(String, String)>,
    pub json: Option<Value>,
    pub body: Option<Vec<u8>>,
    pub max_attempts: Option<usize>,
    pub retry_safe: Option<bool>,
    pub follow_redirects: bool,
    pub max_body_bytes: Option<usize>,
}

impl RequestOptions {
    pub fn new() -> Self {
        Self {
            follow_redirects: true,
            ..Self::default()
        }
    }
}

/// Configuration for building an `HttpClient`.
#[derive(Clone, Debug)]
pub struct HttpClientConfig {
    pub proxy: Option<String>,
    pub user_agent: String,
    pub timeout: Duration,
    pub max_attempts: usize,
    pub max_delay_secs: f64,
    pub rate_limiter: Option<Arc<RateLimiter>>,
}

impl Default for HttpClientConfig {
    fn default() -> Self {
        Self {
            proxy: None,
            user_agent: DEFAULT_CHROME_UA.to_string(),
            timeout: Duration::from_secs(30),
            max_attempts: 3,
            max_delay_secs: 60.0,
            rate_limiter: None,
        }
    }
}

/// Pooled asynchronous HTTP transport with shared cookie jar, retry logic, and host rate limiting.
#[derive(Clone)]
pub struct HttpClient {
    client: Client,
    no_redirect_client: Client,
    jar: Arc<Jar>,
    cookie_index: Arc<Mutex<HashMap<String, String>>>,
    user_agent: UserAgentInfo,
    max_attempts: usize,
    max_delay_secs: f64,
    rate_limiter: Arc<RateLimiter>,
}

impl HttpClient {
    pub fn new(cfg: HttpClientConfig) -> Result<Self> {
        if cfg.max_attempts == 0 {
            return Err(SpotApiError::invalid("max_attempts must be at least 1"));
        }
        let jar = Arc::new(Jar::default());

        let build_one = |follow_redirects: bool| -> Result<Client> {
            let mut builder = Client::builder()
                .cookie_provider(jar.clone())
                .user_agent(&cfg.user_agent)
                .timeout(cfg.timeout)
                .redirect(if follow_redirects {
                    reqwest::redirect::Policy::limited(10)
                } else {
                    reqwest::redirect::Policy::none()
                });
            if let Some(proxy_url) = cfg.proxy.as_deref().filter(|s| !s.trim().is_empty()) {
                let proxy = Proxy::all(proxy_url.trim()).map_err(|e| {
                    SpotApiError::invalid(format!("Invalid SpotAPI proxy URL: {e}"))
                })?;
                builder = builder.proxy(proxy);
            }
            builder
                .build()
                .map_err(|e| SpotApiError::http(format!("Failed to build HTTP client: {e}"), None))
        };

        let client = build_one(true)?;
        let no_redirect_client = build_one(false)?;
        let rate_limiter = cfg.rate_limiter.unwrap_or_else(|| {
            if cfg.proxy.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                Arc::new(RateLimiter::new())
            } else {
                SHARED_RATE_LIMITER.clone()
            }
        });

        Ok(Self {
            client,
            no_redirect_client,
            jar,
            cookie_index: Arc::new(Mutex::new(HashMap::new())),
            user_agent: UserAgentInfo::parse(&cfg.user_agent),
            max_attempts: cfg.max_attempts,
            max_delay_secs: cfg.max_delay_secs,
            rate_limiter,
        })
    }

    pub fn user_agent_info(&self) -> &UserAgentInfo {
        &self.user_agent
    }

    pub fn rate_limiter(&self) -> &Arc<RateLimiter> {
        &self.rate_limiter
    }

    /// Parse a Cookie header string (`sp_dc=...; sp_t=...`) and apply to all Spotify domains.
    pub fn set_cookie_header(&self, cookie_header: &str) {
        let mut pairs = Vec::new();
        for part in cookie_header.split(';') {
            let trimmed = part.trim();
            if let Some((name, val)) = trimmed.split_once('=') {
                let n = name.trim();
                let v = val.trim();
                if !n.is_empty() {
                    pairs.push((n.to_string(), v.to_string()));
                }
            }
        }
        self.set_cookies(&pairs);
    }

    /// Set `(name, value)` cookies across every Spotify domain used by the transport.
    pub fn set_cookies(&self, cookies: &[(String, String)]) {
        let mut idx = self.cookie_index.lock().unwrap();
        for (name, value) in cookies {
            idx.insert(name.to_ascii_lowercase(), value.clone());
            let header_val = format!("{name}={value}; Path=/; Secure");
            for &domain_url in SPOTIFY_COOKIE_URLS {
                if let Ok(url) = Url::parse(domain_url) {
                    self.jar.add_cookie_str(&header_val, &url);
                }
            }
        }
    }

    /// Also attach cookies for a custom origin (useful for mock/loopback tests).
    pub fn set_cookies_for_url(&self, origin_url: &str, cookies: &[(String, String)]) {
        let mut idx = self.cookie_index.lock().unwrap();
        if let Ok(url) = Url::parse(origin_url) {
            for (name, value) in cookies {
                idx.insert(name.to_ascii_lowercase(), value.clone());
                let header_val = format!("{name}={value}; Path=/");
                self.jar.add_cookie_str(&header_val, &url);
            }
        }
    }

    /// Retrieve the most recently observed cookie value (case-insensitive name).
    pub fn get_cookie(&self, name: &str) -> Option<String> {
        let key = name.to_ascii_lowercase();
        self.cookie_index.lock().unwrap().get(&key).cloned()
    }

    fn record_response_cookies(&self, headers: &HeaderMap) {
        let mut idx = self.cookie_index.lock().unwrap();
        for val in headers.get_all(reqwest::header::SET_COOKIE) {
            if let Ok(raw) = val.to_str() {
                if let Some(first_seg) = raw.split(';').next() {
                    if let Some((k, v)) = first_seg.split_once('=') {
                        let k = k.trim();
                        if !k.is_empty() {
                            idx.insert(k.to_ascii_lowercase(), v.trim().to_string());
                        }
                    }
                }
            }
        }
    }

    fn compute_delay(&self, attempt: usize) -> f64 {
        let base = 2.0f64.powi((attempt.min(10)) as i32);
        // Lightweight deterministic-free jitter (5%..40%) derived from UUID v4 entropy
        let rand_byte = uuid::Uuid::new_v4().as_bytes()[0] as f64 / 255.0;
        let jitter = base * (0.05 + 0.35 * rand_byte);
        (base + jitter).min(self.max_delay_secs)
    }

    pub async fn request(
        &self,
        method: Method,
        url: &str,
        opts: RequestOptions,
    ) -> Result<HttpResponse> {
        let parsed = Url::parse(url)
            .map_err(|e| SpotApiError::invalid(format!("Invalid request URL {url}: {e}")))?;
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();

        let retry_safe = opts.retry_safe.unwrap_or(matches!(
            method,
            Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
        ));
        let attempts = opts
            .max_attempts
            .unwrap_or(if retry_safe { self.max_attempts } else { 1 });
        if attempts == 0 {
            return Err(SpotApiError::invalid("max_attempts must be >= 1"));
        }

        let max_bytes = opts.max_body_bytes.unwrap_or(DEFAULT_MAX_BODY_BYTES);
        let transport = if opts.follow_redirects {
            &self.client
        } else {
            &self.no_redirect_client
        };

        for attempt in 0..attempts {
            let last_attempt = attempt + 1 == attempts;
            self.rate_limiter.wait(&host).await;

            let mut req = transport.request(method.clone(), url);
            if !opts.query.is_empty() {
                req = req.query(&opts.query);
            }
            if !opts.headers.is_empty() {
                let mut hmap = HeaderMap::new();
                for (k, v) in &opts.headers {
                    if let (Ok(hn), Ok(hv)) = (
                        HeaderName::from_bytes(k.as_bytes()),
                        HeaderValue::from_str(v),
                    ) {
                        hmap.insert(hn, hv);
                    }
                }
                req = req.headers(hmap);
            }
            if let Some(json_val) = &opts.json {
                req = req.json(json_val);
            } else if let Some(body_bytes) = &opts.body {
                req = req.body(body_bytes.clone());
            }

            let raw = match req.send().await {
                Ok(resp) => resp,
                Err(err) => {
                    let retryable = err.is_timeout() || err.is_connect() || err.is_request();
                    if retryable && !last_attempt {
                        let delay = self.compute_delay(attempt);
                        sleep(Duration::from_secs_f64(delay)).await;
                        continue;
                    }
                    return Err(SpotApiError::http_with_url(
                        format!("Transport error after {} attempt(s): {err}", attempt + 1),
                        err.status().map(|s| s.as_u16()),
                        url,
                    ));
                }
            };

            self.record_response_cookies(raw.headers());
            let resp = normalize_response(raw, max_bytes).await?;

            if resp.status == 429 {
                let retry_after = parse_retry_after(&resp.headers);
                if let Some(ra) = retry_after {
                    if ra > self.max_delay_secs {
                        self.rate_limiter.pause(&host, ra);
                        return Ok(resp);
                    }
                }
                let delay = retry_after.unwrap_or_else(|| self.compute_delay(attempt));
                self.rate_limiter.pause(&host, delay);
                if last_attempt {
                    return Ok(resp);
                }
                sleep(Duration::from_secs_f64(delay)).await;
                continue;
            }

            if is_retryable_status(resp.status) && !last_attempt {
                let delay = self.compute_delay(attempt);
                sleep(Duration::from_secs_f64(delay)).await;
                continue;
            }

            return Ok(resp);
        }

        Err(SpotApiError::http_with_url(
            "Request exhausted attempts without response",
            None,
            url,
        ))
    }

    /// Download raw bytes with strict size limit and no redirects (for Media CDN downloads).
    pub async fn download_bounded(
        &self,
        url: &str,
        expected_mime_prefix: &str,
        max_bytes: usize,
    ) -> Result<(Vec<u8>, String)> {
        let parsed = Url::parse(url)
            .map_err(|e| SpotApiError::invalid(format!("Invalid media URL: {e}")))?;
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        self.rate_limiter.wait(&host).await;

        let mut resp = self
            .no_redirect_client
            .get(url)
            .send()
            .await
            .map_err(|e| SpotApiError::http_with_url(format!("Media download failed: {e}"), None, url))?;

        let status = resp.status().as_u16();
        if !(200..300).contains(&status) {
            return Err(SpotApiError::http_with_url(
                format!("Media download failed with HTTP {status}"),
                Some(status),
                url,
            ));
        }

        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !expected_mime_prefix.is_empty() && !content_type.starts_with(expected_mime_prefix) {
            return Err(SpotApiError::base(format!(
                "Spotify returned unexpected media content-type: {content_type}"
            )));
        }

        if let Some(cl) = resp.content_length() {
            if cl as usize > max_bytes {
                return Err(SpotApiError::base("Spotify media exceeds max_bytes"));
            }
        }

        let mut buf = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| SpotApiError::http_with_url(format!("Stream read failed: {e}"), None, url))?
        {
            if buf.len().saturating_add(chunk.len()) > max_bytes {
                return Err(SpotApiError::base("Spotify media exceeds max_bytes"));
            }
            buf.extend_from_slice(&chunk);
        }

        Ok((buf, content_type))
    }
}

async fn normalize_response(mut raw: reqwest::Response, max_bytes: usize) -> Result<HttpResponse> {
    let status = raw.status().as_u16();
    let url = raw.url().to_string();
    let mut headers = HashMap::new();
    for (k, v) in raw.headers() {
        if let Ok(vs) = v.to_str() {
            headers.insert(k.as_str().to_ascii_lowercase(), vs.to_string());
        }
    }

    if let Some(cl) = raw.content_length() {
        if cl as usize > max_bytes {
            return Err(SpotApiError::http_with_url(
                format!("Response body exceeds max_bytes ({cl} > {max_bytes})"),
                Some(status),
                url,
            ));
        }
    }

    let mut raw_bytes = Vec::new();
    while let Some(chunk) = raw
        .chunk()
        .await
        .map_err(|e| SpotApiError::http_with_url(format!("Failed reading body: {e}"), Some(status), &url))?
    {
        if raw_bytes.len().saturating_add(chunk.len()) > max_bytes {
            return Err(SpotApiError::http_with_url(
                "Response body exceeded max_bytes limit",
                Some(status),
                url,
            ));
        }
        raw_bytes.extend_from_slice(&chunk);
    }

    let content_type = headers
        .get("content-type")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();

    let is_binary = !content_type.contains("json")
        && (content_type.contains("protobuf")
            || content_type.starts_with("application/vnd.spotify.")
            || content_type.starts_with("application/octet-stream")
            || content_type.starts_with("image/")
            || content_type.starts_with("audio/")
            || content_type.starts_with("video/"));

    if is_binary {
        return Ok(HttpResponse {
            status,
            url,
            headers,
            text: String::new(),
            json: None,
            body: raw_bytes,
        });
    }

    let text = String::from_utf8_lossy(&raw_bytes).into_owned();
    let looks_like_json = !content_type.contains("javascript")
        && !content_type.contains("text/html")
        && text
            .chars()
            .take(256)
            .find(|c| !c.is_whitespace())
            == Some('{');

    let json = if content_type.contains("json") || looks_like_json {
        serde_json::from_str::<Value>(&text)
            .ok()
            .filter(|v| v.is_object())
    } else {
        None
    };

    Ok(HttpResponse {
        status,
        url,
        headers,
        text,
        json,
        body: Vec::new(),
    })
}

pub fn parse_retry_after(headers: &HashMap<String, String>) -> Option<f64> {
    let raw = headers.get("retry-after")?.trim();
    if let Ok(secs) = raw.parse::<f64>() {
        if secs.is_finite() && secs >= 0.0 {
            return Some(secs);
        }
    }
    None
}
