//! Pathfinder v2 persisted GraphQL client, hash fallback registry, pagination, and shared pool.

use crate::cache::ResponseCache;
use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::{HttpResponse, RequestOptions};
use crate::operations::Operations;
use crate::session::AuthSession;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};
use std::sync::Arc;
use tokio::sync::Mutex;

const DEFAULT_PAGE_CAP: usize = 1000;

/// Built-in persisted query hash fallbacks synced with upstream SpotAPI v2.1.3.
/// Dynamic bundle discovery always takes precedence when present.
pub fn fallback_query_hash(operation: &str) -> Option<&'static str> {
    match operation {
        "similarAlbumsBasedOnThisTrack" => {
            Some("1d1f93a737498adca2c892c73af87fc0b052afe4e1a33c989540c32413dfae17")
        }
        "ArtistConcerts" => {
            Some("ef53c43b865496b9890b7167eab1dc614a8949ef9451b3c41184ea888de8bd2b")
        }
        "fetchExtractedColors" => {
            Some("36e90fcaea00d47c695fce31874efeb2519b97d4cd0ee1abfb4f8dc9348596ea")
        }
        "searchDesktop" => {
            Some("db61238974d27839a136c9dc02bfdbe3fab7635f21cf85976ebff9a1ee281345")
        }
        "getAlbum" => {
            Some("0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f")
        }
        "getTrack" => {
            Some("612585ae06ba435ad26369870deaae23b5c8800a256cd8a57e08eddc25a37294")
        }
        "queryArtistOverview" => {
            Some("eafb1620d783ece118e72fbfede2b0064483e029d3c1aafafa1c2de0e25a89e7")
        }
        "queryArtistRelated" => {
            Some("3d031d6cb22a2aa7c8d203d49b49df731f58b1e2799cc38d9876d58771aa66f3")
        }
        "queryPodcastEpisodes" => {
            Some("3539d746cf882f3909660de40b4ef472b3f5893a0761d617c282541de5d412c5")
        }
        "getEpisodeOrChapter" => {
            Some("9697538fe993af785c10725a40bb9265a20b998ccd2383bd6f586e01303824e9")
        }
        _ => None,
    }
}

/// Authenticated Pathfinder GraphQL v2 query executor.
#[derive(Clone)]
pub struct QueryClient {
    session: Arc<AuthSession>,
    client: AsyncClient,
    cache: Option<Arc<ResponseCache>>,
    cache_namespace: String,
}

impl QueryClient {
    pub fn new(session: Arc<AuthSession>) -> Self {
        let client = AsyncClient::from_session(session.clone());
        let cache_namespace = format!("{}|direct", session.language());
        Self {
            session,
            client,
            cache: None,
            cache_namespace,
        }
    }

    pub fn with_cache(mut self, cache: Arc<ResponseCache>, namespace: impl Into<String>) -> Self {
        self.cache = Some(cache);
        self.cache_namespace = namespace.into();
        self
    }

    pub async fn create(proxy: Option<&str>, language: &str) -> Result<Self> {
        let session = AuthSession::anonymous(proxy, language).await?;
        Ok(Self::new(session))
    }

    pub fn session(&self) -> &Arc<AuthSession> {
        &self.session
    }

    pub fn client(&self) -> &AsyncClient {
        &self.client
    }

    async fn resolve_hash(&self, operation: &str, force_refresh: bool) -> Result<String> {
        let bundles = self.session.bundles();
        if force_refresh {
            let _ = bundles.initialize(true).await;
        }
        if let Some(h) = bundles.query_hash(operation) {
            return Ok(h);
        }
        if let Some(h) = bundles.resolve_query(operation).await? {
            return Ok(h);
        }
        if let Some(h) = fallback_query_hash(operation) {
            return Ok(h.to_string());
        }
        Err(SpotApiError::base(format!(
            "No persisted query hash for '{operation}'; Spotify may have removed or renamed this operation"
        )))
    }

    /// Execute a persisted Pathfinder GraphQL v2 operation and return the unwrapped `data` JSON object.
    pub async fn pathfinder_query(
        &self,
        variables: Value,
        operation_name: &str,
        max_attempts: Option<usize>,
    ) -> Result<Value> {
        let is_read = Operations::is_read_operation_name(operation_name);

        // Optional anonymous public response cache check
        let cache_key = if is_read && !self.session.is_authenticated_user() {
            self.cache
                .as_ref()
                .map(|c| c.key(operation_name, &variables, &self.cache_namespace))
        } else {
            None
        };
        if let (Some(cache), Some(key)) = (&self.cache, &cache_key) {
            let c = cache.clone();
            let k = key.clone();
            if let Ok(Some(hit)) = tokio::task::spawn_blocking(move || c.get(&k)).await {
                return Ok(hit);
            }
        }

        let mut query_hash = self.resolve_hash(operation_name, false).await?;
        let endpoint = self.session.endpoints().pathfinder.clone();

        for round in 0..2 {
            let payload = json!({
                "variables": variables,
                "operationName": operation_name,
                "extensions": {
                    "persistedQuery": {
                        "version": 1,
                        "sha256Hash": query_hash
                    }
                }
            });

            let mut opts = RequestOptions::new();
            opts.json = Some(payload);
            opts.max_attempts = max_attempts;
            opts.retry_safe = Some(is_read);
            opts.headers.push(("accept".into(), "application/json".into()));
            opts.headers.push((
                "content-type".into(),
                "application/json;charset=UTF-8".into(),
            ));

            let resp = self.client.post(&endpoint, true, opts).await?;
            let body = resp.json.ok_or_else(|| {
                SpotApiError::base("Pathfinder query endpoint returned an empty response body")
            })?;

            // Detect PersistedQueryNotFound and refresh hashes once automatically
            let persisted_not_found = body
                .get("errors")
                .and_then(Value::as_array)
                .is_some_and(|errs| {
                    errs.iter().any(|e| {
                        e.get("message")
                            .and_then(Value::as_str)
                            .is_some_and(|m| m.contains("PersistedQueryNotFound"))
                    })
                });
            if persisted_not_found && round == 0 && is_read {
                if let Ok(new_hash) = self.resolve_hash(operation_name, true).await {
                    if new_hash != query_hash {
                        query_hash = new_hash;
                        continue;
                    }
                }
            }

            let data = body.get("data").filter(|v| v.is_object()).cloned();
            match data {
                Some(d) => {
                    if let (Some(cache), Some(key)) = (&self.cache, &cache_key) {
                        let c = cache.clone();
                        let k = key.clone();
                        let d_clone = d.clone();
                        let _ = tokio::task::spawn_blocking(move || c.put(&k, &d_clone)).await;
                    }
                    return Ok(d);
                }
                None => {
                    return Err(SpotApiError::base(format!(
                        "Pathfinder {operation_name} returned no object data; errors={:?}",
                        body.get("errors")
                    )));
                }
            }
        }

        Err(SpotApiError::base(format!(
            "Pathfinder {operation_name} failed after persisted-hash refresh"
        )))
    }

    pub async fn query_op(&self, op: Operations, variables: Value) -> Result<Value> {
        let max_attempts = if op.is_read_only() { None } else { Some(1) };
        self.pathfinder_query(variables, op.as_str(), max_attempts)
            .await
    }

    /// Execute a single-resource Pathfinder operation and validate the returned root object.
    pub async fn resource_raw(&self, uri: &str, op: Operations) -> Result<Value> {
        let variables = match op {
            Operations::GetTrack => json!({ "uri": uri }),
            Operations::GetAlbum => json!({ "uri": uri, "locale": "", "offset": 0, "limit": 50 }),
            Operations::QueryArtistOverview => json!({
                "uri": uri,
                "locale": "",
                "preReleaseV2": false,
                "includeMusicVideoPreviews": false
            }),
            Operations::FetchPlaylistMetadata => json!({
                "uri": uri,
                "offset": 0,
                "limit": 0,
                "enableWatchFeedEntrypoint": false
            }),
            Operations::QueryShowMetadataV2 => json!({ "uri": uri }),
            Operations::GetEpisodeOrChapter => json!({ "uri": uri }),
            _ => json!({ "uri": uri }),
        };

        let data = self.query_op(op, variables).await?;
        extract_resource_data(&data, op, Some(uri))
    }

    pub async fn resource<T: DeserializeOwned>(&self, uri: &str, op: Operations) -> Result<T> {
        let node = self.resource_raw(uri, op).await?;
        serde_json::from_value(node).map_err(|e| {
            SpotApiError::base(format!("{}: failed to decode response model: {e}", op.as_str()))
        })
    }

    /// Paginate a Pathfinder operation and collect pages up to `max_pages` (default cap 1000 items).
    pub async fn paginate_collect<F>(
        &self,
        operation: &str,
        mut variables: Map<String, Value>,
        max_pages: usize,
        extract_page: F,
    ) -> Result<Vec<Value>>
    where
        F: Fn(&Value) -> Result<Value>,
    {
        let limit = variables
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50) as usize;
        if limit == 0 {
            return Err(SpotApiError::invalid("limit must be positive"));
        }
        let mut offset = variables
            .get("offset")
            .and_then(Value::as_u64)
            .unwrap_or(0) as usize;

        let mut pages = Vec::new();
        let mut seen = 0usize;

        for _ in 0..max_pages.max(1) {
            variables.insert("offset".into(), json!(offset));
            let data = self
                .pathfinder_query(Value::Object(variables.clone()), operation, None)
                .await?;
            let page = extract_page(&data)?;
            let count = page
                .get("items")
                .or_else(|| page.get("_items"))
                .and_then(Value::as_array)
                .map(|a| a.len())
                .unwrap_or(0);

            let total_count = page
                .get("totalCount")
                .and_then(Value::as_u64)
                .map(|n| n as usize);
            let next_offset = page
                .pointer("/pagingInfo/nextOffset")
                .and_then(Value::as_u64)
                .map(|n| n as usize);

            pages.push(page);
            if count == 0 {
                break;
            }
            seen += count;

            if let Some(total) = total_count {
                if offset + count >= total {
                    break;
                }
            } else if seen >= DEFAULT_PAGE_CAP {
                break;
            }

            if let Some(next) = next_offset {
                if next <= offset {
                    break;
                }
                offset = next;
            } else {
                offset += count.max(limit);
            }
        }

        Ok(pages)
    }

    pub async fn get_json(&self, url: &str, query: Vec<(String, String)>) -> Result<Value> {
        let mut opts = RequestOptions::new();
        opts.query = query;
        opts.headers.push(("accept".into(), "application/json".into()));
        let resp = self.client.get(url, true, opts).await?;
        resp.json
            .ok_or_else(|| SpotApiError::base("Spotify endpoint returned no JSON object"))
    }

    pub async fn authorized_request(
        &self,
        method: Method,
        url: &str,
        opts: RequestOptions,
    ) -> Result<HttpResponse> {
        self.client.request(method, url, true, &[], opts).await
    }

    /// Fetch the authenticated user's profile attributes (`profileAttributes`).
    pub async fn get_profile_attributes(&self) -> Result<crate::models::catalogue::Profile> {
        let data = self
            .query_op(Operations::ProfileAttributes, json!({}))
            .await?;
        let profile = data
            .pointer("/me/profile")
            .cloned()
            .ok_or_else(|| SpotApiError::base("Spotify returned no me.profile attributes"))?;
        serde_json::from_value(profile)
            .map_err(|e| SpotApiError::base(format!("Invalid profile attributes: {e}")))
    }
}

/// Extract and validate the canonical resource object from a Pathfinder `data` envelope.
pub fn extract_resource_data(
    data: &Value,
    op: Operations,
    expected_uri: Option<&str>,
) -> Result<Value> {
    let node = if let Some(root_key) = op.resource_root_key() {
        data.get(root_key)
    } else {
        data.as_object()
            .and_then(|m| m.values().find(|v| v.is_object()))
    }
    .ok_or_else(|| SpotApiError::base(format!("{}: missing resource root object", op.as_str())))?;

    let typename = node.get("__typename").and_then(Value::as_str).unwrap_or("");
    if matches!(
        typename,
        "NotFound" | "Unavailable" | "GenericError" | "RestrictedContent"
    ) {
        return Err(SpotApiError::base(format!(
            "{}: Spotify reported resource as {typename}",
            op.as_str()
        )));
    }

    if let Some(expected) = expected_uri {
        if let Some(actual) = node.get("uri").and_then(Value::as_str) {
            if !actual.is_empty() && actual != expected {
                // Allow audiobook URI stored under spotify:show:
                let ok_audiobook = expected.starts_with("spotify:show:")
                    && actual.starts_with("spotify:audiobook:");
                if !ok_audiobook {
                    return Err(SpotApiError::base(format!(
                        "{}: returned URI {actual} does not match expected {expected}",
                        op.as_str()
                    )));
                }
            }
        }
    }

    Ok(node.clone())
}

/// Extract typed items from a Pathfinder connection (`{ items: [ { item: { data: ... } } | { data: ... } ] }`).
pub fn parse_connection_items<T: DeserializeOwned>(
    section: &Value,
    op_name: &str,
    skip_invalid: bool,
) -> Result<Vec<T>> {
    let arr = section
        .get("items")
        .or_else(|| section.get("_items"))
        .and_then(Value::as_array)
        .ok_or_else(|| SpotApiError::base(format!("{op_name}: section has no items array")))?;

    let mut out = Vec::with_capacity(arr.len());
    for entry in arr {
        let payload = entry
            .pointer("/item/data")
            .or_else(|| entry.get("data"))
            .or_else(|| entry.get("track"))
            .unwrap_or(entry);
        let typename = payload
            .get("__typename")
            .and_then(Value::as_str)
            .unwrap_or("");
        if matches!(typename, "NotFound" | "Unavailable" | "GenericError") {
            continue;
        }
        match serde_json::from_value::<T>(payload.clone()) {
            Ok(parsed) => out.push(parsed),
            Err(err) => {
                if !skip_invalid {
                    return Err(SpotApiError::base(format!(
                        "{op_name}: failed parsing item: {err}"
                    )));
                }
            }
        }
    }
    Ok(out)
}

/// Lazily initialized, concurrency-safe shared owner of a single `QueryClient`.
/// Ideal for batch workflows so TOTP + bundle discovery + `client-token` warm up only once.
pub struct SharedQueryClient {
    proxy: Option<String>,
    language: String,
    cookies: Option<String>,
    cache: Option<Arc<ResponseCache>>,
    inner: Mutex<Option<QueryClient>>,
}

impl SharedQueryClient {
    pub fn new(proxy: Option<String>, language: impl Into<String>) -> Self {
        Self {
            proxy,
            language: language.into(),
            cookies: None,
            cache: None,
            inner: Mutex::new(None),
        }
    }

    pub fn with_cookies(mut self, cookies: Option<String>) -> Self {
        self.cookies = cookies;
        self
    }

    pub fn with_cache(mut self, cache: Arc<ResponseCache>) -> Self {
        self.cache = Some(cache);
        self
    }

    pub async fn get_or_init(&self) -> Result<QueryClient> {
        let mut guard = self.inner.lock().await;
        if let Some(qc) = guard.as_ref() {
            return Ok(qc.clone());
        }
        let session = match self
            .cookies
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(cookie) => {
                AuthSession::from_cookies(cookie, self.proxy.as_deref(), &self.language).await?
            }
            None => AuthSession::anonymous(self.proxy.as_deref(), &self.language).await?,
        };
        let mut qc = QueryClient::new(session);
        if let Some(cache) = &self.cache {
            let ns = format!(
                "{}|{}",
                self.language,
                self.proxy.as_deref().unwrap_or("direct")
            );
            qc = qc.with_cache(cache.clone(), ns);
        }
        *guard = Some(qc.clone());
        Ok(qc)
    }

    pub async fn reset(&self) {
        let mut guard = self.inner.lock().await;
        *guard = None;
    }
}
