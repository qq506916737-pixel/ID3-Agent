//! Validated high-level `AsyncClient` with managed Spotify authorization and 401 refresh replay.

use crate::errors::{Result, SpotApiError};
use crate::http::{HttpClient, HttpClientConfig, HttpResponse, RequestOptions};
use crate::session::AuthSession;
use reqwest::Method;
use std::sync::Arc;
use url::Url;

/// High-level asynchronous HTTP client mirroring upstream `spotapi.AsyncClient`.
#[derive(Clone)]
pub struct AsyncClient {
    http: HttpClient,
    session: Option<Arc<AuthSession>>,
}

impl AsyncClient {
    pub fn new(proxy: Option<&str>) -> Result<Self> {
        let http = HttpClient::new(HttpClientConfig {
            proxy: proxy.map(ToString::to_string),
            ..HttpClientConfig::default()
        })?;
        Ok(Self {
            http,
            session: None,
        })
    }

    pub fn from_session(session: Arc<AuthSession>) -> Self {
        let http = session.http().clone();
        Self {
            http,
            session: Some(session),
        }
    }

    pub async fn anonymous(proxy: Option<&str>, language: &str) -> Result<Self> {
        let session = AuthSession::anonymous(proxy, language).await?;
        Ok(Self::from_session(session))
    }

    pub async fn from_cookies(cookies: &str, proxy: Option<&str>, language: &str) -> Result<Self> {
        let session = AuthSession::from_cookies(cookies, proxy, language).await?;
        Ok(Self::from_session(session))
    }

    pub fn transport(&self) -> &HttpClient {
        &self.http
    }

    pub fn session(&self) -> Result<&Arc<AuthSession>> {
        self.session.as_ref().ok_or_else(|| {
            SpotApiError::base(
                "AsyncClient has no AuthSession attached; use AsyncClient::anonymous or from_cookies",
            )
        })
    }

    /// Send a validated HTTP request with optional managed Spotify authorization.
    pub async fn request(
        &self,
        method: Method,
        url: &str,
        authorized: bool,
        expected_statuses: &[u16],
        mut opts: RequestOptions,
    ) -> Result<HttpResponse> {
        let mut previous_token: Option<String> = None;
        let caller_headers = opts.headers.clone();

        if authorized {
            let session = self.session()?;
            require_spotify_url(url, session.endpoints().allow_insecure_loopback)?;
            for (k, _) in &caller_headers {
                let kl = k.to_ascii_lowercase();
                if kl == "authorization" || kl == "client-token" {
                    return Err(SpotApiError::invalid(
                        "Managed authorization headers cannot be overridden",
                    ));
                }
            }
            let tok = session.authorize().await?;
            previous_token = Some(tok.access_token);
            opts.headers = merge_headers(session.authorized_headers()?, &caller_headers);
            // Never forward Bearer / client-token headers across redirects.
            opts.follow_redirects = false;
        }

        let safe = opts.retry_safe.unwrap_or(matches!(
            method,
            Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
        ));
        let single_attempt = opts.max_attempts == Some(1);

        let mut resp = self.http.request(method.clone(), url, opts.clone()).await?;

        if resp.status == 401
            && !expected_statuses.contains(&401)
            && authorized
            && safe
            && !single_attempt
        {
            if let Ok(session) = self.session() {
                session.refresh(previous_token.as_deref()).await?;
                opts.headers = merge_headers(session.authorized_headers()?, &caller_headers);
                opts.max_attempts = Some(1);
                resp = self.http.request(method.clone(), url, opts).await?;
            }
        }

        validate_response(resp, &method, expected_statuses)
    }

    pub async fn get(
        &self,
        url: &str,
        authorized: bool,
        opts: RequestOptions,
    ) -> Result<HttpResponse> {
        self.request(Method::GET, url, authorized, &[], opts).await
    }

    pub async fn post(
        &self,
        url: &str,
        authorized: bool,
        opts: RequestOptions,
    ) -> Result<HttpResponse> {
        self.request(Method::POST, url, authorized, &[], opts).await
    }

    pub async fn put(
        &self,
        url: &str,
        authorized: bool,
        opts: RequestOptions,
    ) -> Result<HttpResponse> {
        self.request(Method::PUT, url, authorized, &[], opts).await
    }

    pub async fn delete(
        &self,
        url: &str,
        authorized: bool,
        expected_statuses: &[u16],
        opts: RequestOptions,
    ) -> Result<HttpResponse> {
        self.request(Method::DELETE, url, authorized, expected_statuses, opts)
            .await
    }
}

fn merge_headers(
    mut base: Vec<(String, String)>,
    extra: &[(String, String)],
) -> Vec<(String, String)> {
    for (k, v) in extra {
        let kl = k.to_ascii_lowercase();
        base.retain(|(bk, _)| bk.to_ascii_lowercase() != kl);
        base.push((kl, v.clone()));
    }
    base
}

fn require_spotify_url(url: &str, allow_loopback: bool) -> Result<()> {
    let parsed = Url::parse(url)
        .map_err(|e| SpotApiError::invalid(format!("Invalid Spotify endpoint URL: {e}")))?;
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let is_loopback = allow_loopback
        && parsed.scheme() == "http"
        && matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]");
    let is_spotify = parsed.scheme() == "https"
        && (host == "spotify.com" || host.ends_with(".spotify.com"));

    if (!is_spotify && !is_loopback) || !parsed.username().is_empty() || parsed.password().is_some()
    {
        return Err(SpotApiError::invalid(
            "Managed authorization requires an HTTPS Spotify endpoint",
        ));
    }
    Ok(())
}

fn validate_response(
    resp: HttpResponse,
    method: &Method,
    expected_statuses: &[u16],
) -> Result<HttpResponse> {
    if !resp.ok() && expected_statuses.contains(&resp.status) {
        return Ok(resp);
    }
    if !resp.ok() {
        return Err(SpotApiError::http_with_url(
            format!("Request returned non-ok status code: {}", resp.status),
            Some(resp.status),
            resp.url,
        ));
    }
    let body_allowed = *method != Method::HEAD && !matches!(resp.status, 204 | 205);
    if body_allowed
        && resp
            .header("content-type")
            .is_some_and(|ct| ct.to_ascii_lowercase().contains("json"))
        && resp.json.is_none()
    {
        return Err(SpotApiError::http_with_url(
            "Expected a JSON object payload but received empty or invalid body",
            Some(resp.status),
            resp.url,
        ));
    }
    Ok(resp)
}
