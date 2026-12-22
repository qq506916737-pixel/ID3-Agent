//! Spotify Web Player session lifecycle: `appServerConfig`, bundle hash discovery,
//! dynamic TOTP web-token acquisition, `client-token` exchange, and disk hash cache.

use crate::errors::{Result, SpotApiError};
use crate::http::{HttpClient, HttpClientConfig, RequestOptions};
use crate::protocol::bundles::{
    combine_chunks, extract_app_server_config, extract_bundle_links, extract_hashes,
    extract_mappings,
};
use crate::protocol::routes::{CLIENT_TOKEN, OPEN_BASE, PARTNER, WEB_TOKEN};
use crate::protocol::totp::{extract_secrets, TotpGenerator};
use base64::{engine::general_purpose::STANDARD as BASE64_STD, Engine};
use futures::{stream, StreamExt};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const CACHE_TTL_SECS: u64 = 86_400;
const MAX_CACHE_BYTES: usize = 1_048_576;

/// Overridable Spotify auth/query endpoints (defaults to official production hosts;
/// can point at a local loopback test server during offline verification).
#[derive(Clone, Debug)]
pub struct SessionEndpoints {
    pub open_base: String,
    pub web_token: String,
    pub client_token: String,
    pub pathfinder: String,
    pub allow_insecure_loopback: bool,
}

impl Default for SessionEndpoints {
    fn default() -> Self {
        Self {
            open_base: OPEN_BASE.to_string(),
            web_token: WEB_TOKEN.to_string(),
            client_token: CLIENT_TOKEN.to_string(),
            pathfinder: PARTNER.to_string(),
            allow_insecure_loopback: false,
        }
    }
}

/// Normalize an Accept-Language tag (e.g. `"zh_HK"` -> `"zh-HK"`, default `"en"`).
pub fn normalize_language(raw: &str) -> Result<String> {
    let cleaned = raw.trim().replace('_', "-");
    if cleaned.is_empty() {
        return Ok("en".to_string());
    }
    if cleaned.len() > 35
        || !cleaned
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(SpotApiError::invalid(format!(
            "Invalid language tag: {raw}"
        )));
    }
    Ok(cleaned)
}

/// Normalized `appServerConfig` extracted from `https://open.spotify.com/`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ServerConfig {
    pub client_version: String,
    pub build_version: String,
    pub recaptcha_key: String,
    pub correlation_id: String,
}

impl ServerConfig {
    pub fn from_base64_json(encoded: &str) -> Result<Self> {
        let bytes = BASE64_STD
            .decode(encoded.trim())
            .map_err(|e| SpotApiError::base(format!("Invalid appServerConfig base64: {e}")))?;
        let val: Value = serde_json::from_slice(&bytes)
            .map_err(|e| SpotApiError::base(format!("Invalid appServerConfig JSON: {e}")))?;
        let get_str = |k: &str| -> Result<String> {
            val.get(k)
                .and_then(Value::as_str)
                .map(ToString::to_string)
                .ok_or_else(|| {
                    SpotApiError::base(format!("appServerConfig missing string field {k}"))
                })
        };
        Ok(Self {
            client_version: get_str("clientVersion")?,
            build_version: get_str("buildVersion")?,
            recaptcha_key: val
                .get("recaptchaWebPlayerFraudSiteKey")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            correlation_id: val
                .get("correlationId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        })
    }
}

/// Active Spotify Web Player access token + `client-token`.
#[derive(Clone)]
pub struct AccessToken {
    pub client_id: String,
    pub access_token: String,
    pub expires_at_ms: i64,
    pub client_token: Option<String>,
    pub is_anonymous: Option<bool>,
}

impl std::fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AccessToken")
            .field("client_id", &self.client_id)
            .field("expires_at_ms", &self.expires_at_ms)
            .field("is_anonymous", &self.is_anonymous)
            .field("has_client_token", &self.client_token.is_some())
            .finish()
    }
}

impl AccessToken {
    pub fn expires_in_secs(&self) -> f64 {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        (self.expires_at_ms - now_ms) as f64 / 1000.0
    }

    pub fn is_expired(&self) -> bool {
        self.expires_in_secs() <= 15.0
    }
}

#[derive(Serialize, Deserialize)]
struct DiskQueryCacheEnvelope {
    format: u32,
    build: String,
    hashes: HashMap<String, String>,
}

/// Best-effort 24-hour disk JSON cache for dynamically discovered persisted query hashes.
#[derive(Clone, Debug)]
pub struct QueryCache {
    pub path: PathBuf,
}

impl QueryCache {
    pub fn default_path() -> PathBuf {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(local)
                .join("spotapi-rust")
                .join("query_hashes_v2.json");
        }
        std::env::temp_dir()
            .join("spotapi-rust")
            .join("query_hashes_v2.json")
    }

    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn load(&self, build_version: Option<&str>) -> Option<HashMap<String, String>> {
        let meta = std::fs::metadata(&self.path).ok()?;
        let modified = meta.modified().ok()?;
        let age = SystemTime::now().duration_since(modified).ok()?;
        if age > Duration::from_secs(CACHE_TTL_SECS) || meta.len() as usize > MAX_CACHE_BYTES {
            return None;
        }
        let raw = std::fs::read_to_string(&self.path).ok()?;
        if raw.len() > MAX_CACHE_BYTES {
            return None;
        }
        let env: DiskQueryCacheEnvelope = serde_json::from_str(&raw).ok()?;
        if env.format != 2 || env.hashes.is_empty() {
            return None;
        }
        if let Some(expected_build) = build_version {
            if env.build != expected_build {
                return None;
            }
        }
        Some(env.hashes)
    }

    pub fn save(&self, build_version: &str, hashes: &HashMap<String, String>) {
        if hashes.is_empty() {
            return;
        }
        let Some(parent) = self.path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let env = DiskQueryCacheEnvelope {
            format: 2,
            build: build_version.to_string(),
            hashes: hashes.clone(),
        };
        let Ok(encoded) = serde_json::to_string(&env) else {
            return;
        };
        if encoded.len() > MAX_CACHE_BYTES {
            return;
        }
        let tmp = parent.join(format!(".spotapi-hashes-{}.tmp", uuid::Uuid::new_v4()));
        if std::fs::write(&tmp, encoded).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
        let _ = std::fs::remove_file(&tmp);
    }
}

/// Manages Web Player HTML parsing, JS bundle scanning, persisted query hashes, and TOTP secrets.
pub struct BundleSession {
    http: HttpClient,
    endpoints: SessionEndpoints,
    cache: Option<QueryCache>,
    server_config: StdMutex<Option<ServerConfig>>,
    hashes: StdMutex<HashMap<String, String>>,
    totp: StdMutex<Option<TotpGenerator>>,
    chunk_urls: StdMutex<Vec<String>>,
    scanned_urls: StdMutex<HashSet<String>>,
    load_lock: Mutex<()>,
}

impl BundleSession {
    pub fn new(http: HttpClient, endpoints: SessionEndpoints, cache: Option<QueryCache>) -> Self {
        Self {
            http,
            endpoints,
            cache,
            server_config: StdMutex::new(None),
            hashes: StdMutex::new(HashMap::new()),
            totp: StdMutex::new(None),
            chunk_urls: StdMutex::new(Vec::new()),
            scanned_urls: StdMutex::new(HashSet::new()),
            load_lock: Mutex::new(()),
        }
    }

    pub fn server_config(&self) -> Option<ServerConfig> {
        self.server_config.lock().unwrap().clone()
    }

    pub fn totp_generator(&self) -> Option<TotpGenerator> {
        self.totp.lock().unwrap().clone()
    }

    pub fn query_hash(&self, operation: &str) -> Option<String> {
        self.hashes.lock().unwrap().get(operation).cloned()
    }

    pub fn insert_hash(&self, operation: impl Into<String>, hash: impl Into<String>) {
        self.hashes
            .lock()
            .unwrap()
            .insert(operation.into(), hash.into());
    }

    /// Fetch `open.spotify.com` HTML, decode `appServerConfig`, load primary web-player bundle,
    /// and populate TOTP secrets + persisted GraphQL hashes.
    pub async fn initialize(&self, force: bool) -> Result<ServerConfig> {
        let _guard = self.load_lock.lock().await;
        if !force {
            if let (Some(cfg), Some(_)) = (self.server_config(), self.totp_generator()) {
                return Ok(cfg);
            }
        }

        let mut opts = RequestOptions::new();
        opts.headers.push(("accept".into(), "text/html,application/xhtml+xml".into()));
        let html_resp = self
            .http
            .request(Method::GET, &self.endpoints.open_base, opts)
            .await?;
        if !html_resp.ok() {
            return Err(SpotApiError::http_with_url(
                "Failed to fetch Spotify web-player homepage",
                Some(html_resp.status),
                &self.endpoints.open_base,
            ));
        }

        let server_cfg = if let Some(raw_cfg) = extract_app_server_config(&html_resp.text) {
            ServerConfig::from_base64_json(raw_cfg)?
        } else {
            ServerConfig {
                client_version: "1.2.62.0".to_string(),
                build_version: "fallback".to_string(),
                recaptcha_key: String::new(),
                correlation_id: String::new(),
            }
        };
        *self.server_config.lock().unwrap() = Some(server_cfg.clone());

        // Try disk cache for persisted query hashes keyed by build_version
        if !force {
            if let Some(cache) = &self.cache {
                let build = server_cfg.build_version.clone();
                let cache_clone = cache.clone();
                if let Ok(Some(cached)) =
                    tokio::task::spawn_blocking(move || cache_clone.load(Some(&build))).await
                {
                    self.hashes.lock().unwrap().extend(cached);
                }
            }
        }

        let links = extract_bundle_links(&html_resp.text);
        let mut primary_links: Vec<String> = Vec::new();
        let mut secondary_links: Vec<String> = Vec::new();
        for link in links {
            if link.contains("/web-player.") || link.contains("xpui-routes-search") {
                primary_links.push(link);
            } else {
                secondary_links.push(link);
            }
        }

        // Fetch primary web-player JS bundles to extract TOTP secrets + webpack chunk map + core hashes
        let mut discovered_chunks = Vec::new();
        for url in primary_links {
            if let Ok(js) = self.fetch_bundle(&url).await {
                let extracted = extract_hashes(&js);
                if !extracted.is_empty() {
                    self.hashes.lock().unwrap().extend(extracted);
                }
                let secrets = extract_secrets(&js);
                if !secrets.is_empty() {
                    if let Ok(gen) = TotpGenerator::from_bundle_secrets(&secrets) {
                        *self.totp.lock().unwrap() = Some(gen);
                    }
                }
                let (names, hashes) = extract_mappings(&js);
                if !names.is_empty() && !hashes.is_empty() {
                    for chunk_url in combine_chunks(&names, &hashes) {
                        if !discovered_chunks.contains(&chunk_url) {
                            discovered_chunks.push(chunk_url);
                        }
                    }
                }
            }
        }

        {
            let mut chunks = self.chunk_urls.lock().unwrap();
            for url in secondary_links.into_iter().chain(discovered_chunks) {
                if !chunks.contains(&url) {
                    chunks.push(url);
                }
            }
        }

        self.persist_hashes(&server_cfg.build_version).await;
        Ok(server_cfg)
    }

    /// Lazily scan all remaining webpack route chunks concurrently when an operation hash
    /// was not found in the primary bundle, then persist the full map to disk for 24h.
    pub async fn resolve_query(&self, operation: &str) -> Result<Option<String>> {
        if let Some(found) = self.query_hash(operation) {
            return Ok(Some(found));
        }

        let _guard = self.load_lock.lock().await;
        if let Some(found) = self.query_hash(operation) {
            return Ok(Some(found));
        }

        let candidates: Vec<String> = {
            let chunks = self.chunk_urls.lock().unwrap();
            let scanned = self.scanned_urls.lock().unwrap();
            let mut ordered: Vec<String> = chunks
                .iter()
                .filter(|u| !scanned.contains(*u))
                .cloned()
                .collect();
            let op_lower = operation.to_ascii_lowercase();
            ordered.sort_by_key(|u| {
                let ul = u.to_ascii_lowercase();
                if (op_lower.contains("credit") && (ul.contains("credit") || ul.contains("modal") || ul.contains("track")))
                    || (op_lower.contains("search") && ul.contains("search"))
                    || (op_lower.contains("track") && ul.contains("track"))
                    || (op_lower.contains("album") && ul.contains("album"))
                    || (op_lower.contains("artist") && ul.contains("artist"))
                    || (op_lower.contains("playlist") && ul.contains("playlist"))
                    || (op_lower.contains("library") && ul.contains("library"))
                {
                    0u8
                } else if ul.contains("xpui-routes-") || ul.contains("xpui-") {
                    1u8
                } else {
                    2u8
                }
            });
            ordered
        };

        if candidates.is_empty() {
            return Ok(self.query_hash(operation));
        }

        // Scan in bounded concurrent batches (12 at a time) and stop early once found
        let mut any_new = false;
        for batch in candidates.chunks(12) {
            let fetched: Vec<std::result::Result<String, SpotApiError>> = stream::iter(batch.iter().cloned())
                .map(|url| async move { self.fetch_bundle(&url).await })
                .buffer_unordered(12)
                .collect()
                .await;

            for js in fetched.into_iter().flatten() {
                let extracted = extract_hashes(&js);
                if !extracted.is_empty() {
                    any_new = true;
                    self.hashes.lock().unwrap().extend(extracted);
                }
            }

            if let Some(found) = self.query_hash(operation) {
                if any_new {
                    if let Some(cfg) = self.server_config() {
                        self.persist_hashes(&cfg.build_version).await;
                    }
                }
                return Ok(Some(found));
            }
        }

        if any_new {
            if let Some(cfg) = self.server_config() {
                self.persist_hashes(&cfg.build_version).await;
            }
        }

        Ok(self.query_hash(operation))
    }

    async fn fetch_bundle(&self, url: &str) -> Result<String> {
        {
            let mut scanned = self.scanned_urls.lock().unwrap();
            if !scanned.insert(url.to_string()) {
                return Err(SpotApiError::base("Bundle already scanned"));
            }
        }
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(2);
        let resp = self.http.request(Method::GET, url, opts).await?;
        if !resp.ok() {
            return Err(SpotApiError::http_with_url(
                "Failed to fetch Spotify JS bundle",
                Some(resp.status),
                url,
            ));
        }
        Ok(resp.text)
    }

    async fn persist_hashes(&self, build_version: &str) {
        let Some(cache) = self.cache.clone() else {
            return;
        };
        let snapshot = self.hashes.lock().unwrap().clone();
        if snapshot.is_empty() {
            return;
        }
        let build = build_version.to_string();
        let _ = tokio::task::spawn_blocking(move || cache.save(&build, &snapshot)).await;
    }
}

/// Manages anonymous or cookie-authenticated Spotify Web Player credentials (`Bearer` + `client-token`).
pub struct AuthSession {
    http: HttpClient,
    bundles: Arc<BundleSession>,
    endpoints: SessionEndpoints,
    language: String,
    token: StdMutex<Option<AccessToken>>,
    refresh_lock: Mutex<()>,
    has_user_cookies: StdMutex<bool>,
}

impl AuthSession {
    pub fn new(
        http: HttpClient,
        language: &str,
        endpoints: SessionEndpoints,
        cache_path: Option<&Path>,
    ) -> Result<Self> {
        let language = normalize_language(language)?;
        let cache = Some(match cache_path {
            Some(p) => QueryCache::new(p),
            None => QueryCache::new(QueryCache::default_path()),
        });
        let bundles = Arc::new(BundleSession::new(http.clone(), endpoints.clone(), cache));
        Ok(Self {
            http,
            bundles,
            endpoints,
            language,
            token: StdMutex::new(None),
            refresh_lock: Mutex::new(()),
            has_user_cookies: StdMutex::new(false),
        })
    }

    pub fn new_without_disk_cache(
        http: HttpClient,
        language: &str,
        endpoints: SessionEndpoints,
    ) -> Result<Self> {
        let language = normalize_language(language)?;
        let bundles = Arc::new(BundleSession::new(http.clone(), endpoints.clone(), None));
        Ok(Self {
            http,
            bundles,
            endpoints,
            language,
            token: StdMutex::new(None),
            refresh_lock: Mutex::new(()),
            has_user_cookies: StdMutex::new(false),
        })
    }

    pub async fn anonymous(proxy: Option<&str>, language: &str) -> Result<Arc<Self>> {
        let http = HttpClient::new(HttpClientConfig {
            proxy: proxy.map(ToString::to_string),
            ..HttpClientConfig::default()
        })?;
        let session = Arc::new(Self::new(http, language, SessionEndpoints::default(), None)?);
        session.authorize().await?;
        Ok(session)
    }

    pub async fn from_cookies(
        cookies: &str,
        proxy: Option<&str>,
        language: &str,
    ) -> Result<Arc<Self>> {
        let http = HttpClient::new(HttpClientConfig {
            proxy: proxy.map(ToString::to_string),
            ..HttpClientConfig::default()
        })?;
        let session = Arc::new(Self::new(http, language, SessionEndpoints::default(), None)?);
        session.apply_cookies(cookies);
        session.authorize().await?;
        if session.token().and_then(|t| t.is_anonymous) == Some(true) {
            return Err(SpotApiError::LoginExpired {
                message: "Supplied Spotify cookies yielded an anonymous session (sp_dc expired or invalid)".into(),
                status_code: Some(401),
            });
        }
        Ok(session)
    }

    pub fn apply_cookies(&self, cookie_header: &str) {
        let normalized = if cookie_header.contains('=') {
            cookie_header.to_string()
        } else {
            format!("sp_dc={}", cookie_header.trim())
        };
        self.http.set_cookie_header(&normalized);
        *self.has_user_cookies.lock().unwrap() = true;
    }

    pub fn http(&self) -> &HttpClient {
        &self.http
    }

    pub fn bundles(&self) -> &Arc<BundleSession> {
        &self.bundles
    }

    pub fn endpoints(&self) -> &SessionEndpoints {
        &self.endpoints
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn is_authenticated_user(&self) -> bool {
        self.token()
            .and_then(|t| t.is_anonymous)
            .map(|anon| !anon)
            .unwrap_or_else(|| *self.has_user_cookies.lock().unwrap())
    }

    pub fn token(&self) -> Option<AccessToken> {
        self.token.lock().unwrap().clone()
    }

    /// Ensure the session holds a valid, non-expired Bearer access token and `client-token`.
    pub async fn authorize(&self) -> Result<AccessToken> {
        if let Some(tok) = self.token() {
            if !tok.is_expired() && tok.client_token.is_some() {
                return Ok(tok);
            }
        }
        self.refresh(None).await
    }

    /// Single-flight token refresh. If another caller already rotated `previous_token`,
    /// reuse the fresh token immediately without redundant network calls.
    pub async fn refresh(&self, previous_token: Option<&str>) -> Result<AccessToken> {
        let _guard = self.refresh_lock.lock().await;
        if let Some(tok) = self.token() {
            if !tok.is_expired()
                && tok.client_token.is_some()
                && previous_token.is_none_or(|prev| tok.access_token != prev)
            {
                return Ok(tok);
            }
        }

        let server_cfg = self.bundles.initialize(false).await?;
        let mut token = self.fetch_web_token().await?;
        let client_token = self
            .fetch_client_token(&server_cfg.client_version, &token.client_id)
            .await?;
        token.client_token = Some(client_token);

        *self.token.lock().unwrap() = Some(token.clone());
        Ok(token)
    }

    async fn fetch_web_token(&self) -> Result<AccessToken> {
        let mut query = vec![
            ("reason".to_string(), "init".to_string()),
            ("productType".to_string(), "web-player".to_string()),
        ];
        if let Some(totp) = self.bundles.totp_generator() {
            let code = totp.generate_now();
            query.push(("totp".to_string(), code.clone()));
            query.push(("totpServer".to_string(), code));
            query.push(("totpVer".to_string(), totp.version.to_string()));
        }

        let mut opts = RequestOptions::new();
        opts.query = query;
        opts.headers.push(("accept".into(), "application/json".into()));
        opts.headers
            .push(("origin".into(), "https://open.spotify.com".into()));
        opts.headers
            .push(("referer".into(), "https://open.spotify.com/".into()));

        let resp = self
            .http
            .request(Method::GET, &self.endpoints.web_token, opts)
            .await?;

        if resp.status == 401 || resp.status == 403 {
            return Err(SpotApiError::LoginExpired {
                message: format!("Spotify /api/token rejected session (HTTP {})", resp.status),
                status_code: Some(resp.status),
            });
        }
        if !resp.ok() {
            return Err(SpotApiError::http_with_url(
                "Spotify /api/token request failed",
                Some(resp.status),
                &self.endpoints.web_token,
            ));
        }

        let body = resp.json.ok_or_else(|| {
            SpotApiError::base("Spotify /api/token returned empty or non-JSON body")
        })?;
        let client_id = body
            .get("clientId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::base("Spotify /api/token missing clientId"))?
            .to_string();
        let access_token = body
            .get("accessToken")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::base("Spotify /api/token missing accessToken"))?
            .to_string();
        let expires_at_ms = body
            .get("accessTokenExpirationTimestampMs")
            .and_then(Value::as_i64)
            .unwrap_or_else(|| {
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                now_ms + 3_600_000
            });
        let is_anonymous = body.get("isAnonymous").and_then(Value::as_bool);

        Ok(AccessToken {
            client_id,
            access_token,
            expires_at_ms,
            client_token: None,
            is_anonymous,
        })
    }

    async fn fetch_client_token(&self, client_version: &str, client_id: &str) -> Result<String> {
        let ua = self.http.user_agent_info();
        let device_id = self
            .http
            .get_cookie("sp_t")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

        let payload = json!({
            "client_data": {
                "client_version": client_version,
                "client_id": client_id,
                "js_sdk_data": {
                    "device_brand": "unknown",
                    "device_model": "unknown",
                    "os": ua.os,
                    "os_version": ua.os_version,
                    "device_id": device_id,
                    "device_type": "computer"
                }
            }
        });

        let mut opts = RequestOptions::new();
        opts.json = Some(payload);
        opts.retry_safe = Some(true);
        opts.headers.push(("accept".into(), "application/json".into()));
        opts.headers
            .push(("content-type".into(), "application/json".into()));
        opts.headers
            .push(("origin".into(), "https://open.spotify.com".into()));
        opts.headers
            .push(("referer".into(), "https://open.spotify.com/".into()));

        let resp = self
            .http
            .request(Method::POST, &self.endpoints.client_token, opts)
            .await?;

        if !resp.ok() {
            return Err(SpotApiError::http_with_url(
                "Spotify clienttoken exchange failed",
                Some(resp.status),
                &self.endpoints.client_token,
            ));
        }

        let body = resp.json.ok_or_else(|| {
            SpotApiError::base("Spotify clienttoken endpoint returned non-JSON body")
        })?;
        body.pointer("/granted_token/token")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .ok_or_else(|| SpotApiError::base("Spotify clienttoken response missing granted_token.token"))
    }

    /// Build the canonical Spotify Web Player authorized headers for Pathfinder / spclient requests.
    pub fn authorized_headers(&self) -> Result<Vec<(String, String)>> {
        let tok = self
            .token()
            .ok_or_else(|| SpotApiError::base("Session is not authorized yet"))?;
        let client_ver = self
            .bundles
            .server_config()
            .map(|c| c.client_version)
            .unwrap_or_else(|| "1.2.62.0".to_string());

        let mut headers = vec![
            ("authorization".into(), format!("Bearer {}", tok.access_token)),
            ("app-platform".into(), "WebPlayer".into()),
            ("spotify-app-version".into(), client_ver),
            ("accept-language".into(), self.language.clone()),
            ("origin".into(), "https://open.spotify.com".into()),
            ("referer".into(), "https://open.spotify.com/".into()),
        ];
        if let Some(ct) = tok.client_token {
            headers.push(("client-token".into(), ct));
        }
        Ok(headers)
    }
}
