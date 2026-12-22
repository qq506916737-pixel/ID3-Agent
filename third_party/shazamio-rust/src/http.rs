use reqwest::{Client, Method, Proxy, Response, StatusCode};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::Mutex as StdMutex,
    time::Duration,
};
use tokio::{
    sync::Mutex,
    time::{sleep, sleep_until, Instant},
};

use crate::errors::ShazamError;

const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
const MAX_CACHED_PROXY_CLIENTS: usize = 16;

pub type HeaderList = Vec<(String, String)>;

/// Retry, backoff, timeout, and rate-limiting policy for `ShazamHttpClient`.
#[derive(Debug, Clone)]
pub struct RetryOptions {
    pub attempts: u32,
    pub initial_backoff_ms: u64,
    pub max_backoff_ms: u64,
    pub connect_timeout_secs: u64,
    pub request_timeout_secs: u64,
    pub min_interval_ms: u64,
}

impl Default for RetryOptions {
    fn default() -> Self {
        Self {
            attempts: 6,
            initial_backoff_ms: 1_500,
            max_backoff_ms: 15_000,
            connect_timeout_secs: 6,
            request_timeout_secs: 15,
            min_interval_ms: 2_200,
        }
    }
}

impl RetryOptions {
    /// Fast retry configuration with zero rate-limit delay for offline tests.
    pub fn fast_for_tests(attempts: u32) -> Self {
        Self {
            attempts: attempts.max(1),
            initial_backoff_ms: 10,
            max_backoff_ms: 50,
            connect_timeout_secs: 2,
            request_timeout_secs: 4,
            min_interval_ms: 0,
        }
    }
}

#[derive(Default)]
struct Gate(Mutex<Option<Instant>>);

impl Gate {
    async fn wait(&self, ms: u64) {
        if ms == 0 {
            return;
        }
        let mut next = self.0.lock().await;
        if let Some(target) = *next {
            sleep_until(target).await;
        }
        *next = Some(Instant::now() + Duration::from_millis(ms));
    }
}

pub struct ShazamHttpClient {
    client: Client,
    retry: RetryOptions,
    gate: Gate,
    proxy_clients: StdMutex<HashMap<String, Client>>,
}

impl ShazamHttpClient {
    pub fn new(retry: RetryOptions) -> Result<Self, ShazamError> {
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(retry.connect_timeout_secs))
            .timeout(Duration::from_secs(retry.request_timeout_secs))
            .build()
            .map_err(|e| ShazamError::Transport(format!("Failed to build HTTP client: {e}")))?;
        Ok(Self {
            client,
            retry,
            gate: Gate::default(),
            proxy_clients: StdMutex::new(HashMap::new()),
        })
    }

    pub fn with_client(client: Client, retry: RetryOptions) -> Self {
        Self {
            client,
            retry,
            gate: Gate::default(),
            proxy_clients: StdMutex::new(HashMap::new()),
        }
    }

    fn client_for_proxy(&self, proxy: Option<&str>) -> Result<Client, ShazamError> {
        let Some(proxy_url) = proxy.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(self.client.clone());
        };
        if let Ok(guard) = self.proxy_clients.lock() {
            if let Some(cached) = guard.get(proxy_url) {
                return Ok(cached.clone());
            }
        }
        let p = Proxy::all(proxy_url)
            .map_err(|e| ShazamError::InvalidArgument(format!("Invalid proxy {proxy_url:?}: {e}")))?;
        let built = Client::builder()
            .proxy(p)
            .connect_timeout(Duration::from_secs(self.retry.connect_timeout_secs))
            .timeout(Duration::from_secs(self.retry.request_timeout_secs))
            .build()
            .map_err(|e| ShazamError::Transport(format!("Failed to build proxied client: {e}")))?;
        if let Ok(mut guard) = self.proxy_clients.lock() {
            if guard.len() >= MAX_CACHED_PROXY_CLIENTS {
                guard.clear();
            }
            guard.insert(proxy_url.to_string(), built.clone());
        }
        Ok(built)
    }

    pub async fn request_json(
        &self,
        method: &str,
        url: &str,
        headers: &HeaderList,
        json_body: Option<&Value>,
        proxy: Option<&str>,
    ) -> Result<Value, ShazamError> {
        let http_method = match method.to_ascii_uppercase().as_str() {
            "GET" => Method::GET,
            "POST" => Method::POST,
            _ => return Err(ShazamError::BadMethod("Accept only GET/POST".into())),
        };
        let client = self.client_for_proxy(proxy)?;
        let attempts = self.retry.attempts.max(1);

        for attempt in 1..=attempts {
            self.gate.wait(self.retry.min_interval_ms).await;
            let mut req = client.request(http_method.clone(), url);
            for (k, v) in headers {
                req = req.header(k.as_str(), v.as_str());
            }
            if let Some(body) = json_body {
                req = req.json(body);
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) if attempt < attempts => {
                    sleep(self.backoff(attempt, None)).await;
                    let _ = e;
                    continue;
                }
                Err(e) => return Err(ShazamError::Transport(format!("{url}: {e}"))),
            };

            let status = resp.status();
            let code = status.as_u16();
            let retry_after = parse_retry_after(resp.headers());

            if ShazamError::is_retryable_status(code) && attempt < attempts {
                if let Some(wait) = retry_after {
                    if wait.saturating_mul(1000) > self.retry.max_backoff_ms.saturating_mul(2) {
                        return if status == StatusCode::TOO_MANY_REQUESTS {
                            Err(ShazamError::RateLimited {
                                url: url.to_string(),
                                retry_after_secs: Some(wait),
                            })
                        } else {
                            Err(ShazamError::BadResponseStatus {
                                url: url.to_string(),
                                status: code,
                            })
                        };
                    }
                }
                sleep(self.backoff(attempt, retry_after)).await;
                continue;
            }

            if status == StatusCode::TOO_MANY_REQUESTS {
                return Err(ShazamError::RateLimited {
                    url: url.to_string(),
                    retry_after_secs: retry_after,
                });
            }

            let ct = explicit_media_type(resp.headers());
            let bytes = match read_bounded_bytes(resp, url, MAX_RESPONSE_BYTES).await {
                Ok(b) => b,
                Err(BodyReadError::TooLarge) => {
                    return Err(ShazamError::Transport(format!(
                        "{url}: response exceeded {MAX_RESPONSE_BYTES} byte limit"
                    )))
                }
                Err(BodyReadError::Transport(_)) if attempt < attempts => {
                    sleep(self.backoff(attempt, None)).await;
                    continue;
                }
                Err(BodyReadError::Transport(msg)) => return Err(ShazamError::Transport(msg)),
            };

            if !status.is_success() {
                if ct.contains("json") {
                    return Err(ShazamError::BadResponseStatus {
                        url: url.to_string(),
                        status: code,
                    });
                }
                let preview = text_preview(&bytes);
                return Err(ShazamError::FailedDecodeJson {
                    status: code,
                    snippet: preview,
                });
            }

            if !ct.is_empty() && !ct.contains("json") {
                return Err(ShazamError::FailedDecodeJson {
                    status: code,
                    snippet: text_preview(&bytes),
                });
            }

            return serde_json::from_slice(&bytes).map_err(|_| ShazamError::FailedDecodeJson {
                status: code,
                snippet: text_preview(&bytes),
            });
        }

        Err(ShazamError::Transport(format!(
            "{url}: exhausted retry attempts"
        )))
    }

    pub async fn request_text(
        &self,
        url: &str,
        expected_content_type: &str,
        headers: &HeaderList,
        query: &[(&str, String)],
        proxy: Option<&str>,
    ) -> Result<String, ShazamError> {
        let client = self.client_for_proxy(proxy)?;
        let attempts = self.retry.attempts.max(1);

        for attempt in 1..=attempts {
            self.gate.wait(self.retry.min_interval_ms).await;
            let mut req = client.get(url);
            if !query.is_empty() {
                req = req.query(query);
            }
            for (k, v) in headers {
                req = req.header(k.as_str(), v.as_str());
            }

            let resp = match req.send().await {
                Ok(r) => r,
                Err(e) if attempt < attempts => {
                    sleep(self.backoff(attempt, None)).await;
                    let _ = e;
                    continue;
                }
                Err(e) => return Err(ShazamError::Transport(format!("{url}: {e}"))),
            };

            let status = resp.status();
            let code = status.as_u16();
            let retry_after = parse_retry_after(resp.headers());

            if ShazamError::is_retryable_status(code) && attempt < attempts {
                if let Some(wait) = retry_after {
                    if wait.saturating_mul(1000) > self.retry.max_backoff_ms.saturating_mul(2) {
                        return if status == StatusCode::TOO_MANY_REQUESTS {
                            Err(ShazamError::RateLimited {
                                url: url.to_string(),
                                retry_after_secs: Some(wait),
                            })
                        } else {
                            Err(ShazamError::BadResponseStatus {
                                url: url.to_string(),
                                status: code,
                            })
                        };
                    }
                }
                sleep(self.backoff(attempt, retry_after)).await;
                continue;
            }

            if status == StatusCode::TOO_MANY_REQUESTS {
                return Err(ShazamError::RateLimited {
                    url: url.to_string(),
                    retry_after_secs: retry_after,
                });
            }

            if status != StatusCode::OK {
                return Err(ShazamError::BadResponseStatus {
                    url: url.to_string(),
                    status: code,
                });
            }

            let actual_ct = media_type_or_default(resp.headers());
            if !actual_ct.eq_ignore_ascii_case(expected_content_type) {
                return Err(ShazamError::BadContentType {
                    url: url.to_string(),
                    actual: actual_ct,
                    expected: expected_content_type.to_string(),
                });
            }

            match read_bounded_bytes(resp, url, MAX_RESPONSE_BYTES).await {
                Ok(bytes) => return Ok(String::from_utf8_lossy(&bytes).into_owned()),
                Err(BodyReadError::TooLarge) => {
                    return Err(ShazamError::Transport(format!(
                        "{url}: response exceeded {MAX_RESPONSE_BYTES} byte limit"
                    )))
                }
                Err(BodyReadError::Transport(_)) if attempt < attempts => {
                    sleep(self.backoff(attempt, None)).await;
                    continue;
                }
                Err(BodyReadError::Transport(msg)) => return Err(ShazamError::Transport(msg)),
            }
        }

        Err(ShazamError::Transport(format!(
            "{url}: exhausted retry attempts"
        )))
    }

    fn backoff(&self, attempt: u32, retry_after_secs: Option<u64>) -> Duration {
        if let Some(secs) = retry_after_secs {
            let ms = secs.saturating_mul(1000).min(self.retry.max_backoff_ms);
            return Duration::from_millis(ms);
        }
        let mult = 1u64.checked_shl(attempt.saturating_sub(1).min(8)).unwrap_or(256);
        let ms = self
            .retry
            .initial_backoff_ms
            .saturating_mul(mult)
            .min(self.retry.max_backoff_ms);
        Duration::from_millis(ms)
    }
}

enum BodyReadError {
    TooLarge,
    Transport(String),
}

async fn read_bounded_bytes(
    mut resp: Response,
    url: &str,
    limit: usize,
) -> Result<Vec<u8>, BodyReadError> {
    if resp
        .content_length()
        .is_some_and(|len| len > limit as u64)
    {
        return Err(BodyReadError::TooLarge);
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| BodyReadError::Transport(format!("{url}: response interrupted: {e}")))?
    {
        if buf.len().saturating_add(chunk.len()) > limit {
            return Err(BodyReadError::TooLarge);
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    headers
        .get("retry-after")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

fn explicit_media_type(headers: &reqwest::header::HeaderMap) -> String {
    headers
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|raw| raw.split(';').next().unwrap_or("").trim().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Mirrors `aiohttp.ClientResponse.content_type` (defaults to `application/octet-stream` when absent).
fn media_type_or_default(headers: &reqwest::header::HeaderMap) -> String {
    let ct = explicit_media_type(headers);
    if ct.is_empty() {
        "application/octet-stream".into()
    } else {
        ct
    }
}

fn text_preview(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .take(200)
        .collect()
}
