//! Authenticated account settings, CSRF handshake, subscription plan, and password reset.

use crate::blend::Blends;
use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::{HttpResponse, RequestOptions};
use crate::library::{Library, LikedTracks};
use crate::lyrics::LyricsClient;
use crate::models::account::{
    AccountChallenge, AccountPlan, AccountProfile, ProfileValidationError,
};
use crate::notifications::Notifications;
use crate::profiles::Profiles;
use crate::session::AuthSession;
use crate::stats::ListeningStats;
use crate::transcripts::Transcripts;
use regex::Regex;
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::{Arc, LazyLock};
use tokio::sync::Mutex;
use url::Url;

const ACCOUNT_RECAPTCHA_SITE_KEY: &str = "6LfCVLAUAAAAALFwwRnnCJ12DalriUGbj8FW_J39";

static DATA_CSRF_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"data-csrf=["']([^"']+)["']"#).unwrap());
static NEXT_DATA_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<script\s+id=["']__NEXT_DATA__["'][^>]*>(.*?)</script>"#).unwrap()
});

#[derive(Clone, Debug)]
pub struct AccountPage {
    pub csrf: Option<String>,
    pub data: Value,
}

impl AccountPage {
    pub fn parse(html: &str) -> Self {
        let csrf = DATA_CSRF_RE
            .captures(html)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());
        let data = NEXT_DATA_RE
            .captures(html)
            .and_then(|c| c.get(1))
            .and_then(|m| serde_json::from_str::<Value>(m.as_str()).ok())
            .unwrap_or(Value::Null);
        Self { csrf, data }
    }
}

/// Manages cookie-authenticated `www.spotify.com` / `accounts.spotify.com` CSRF requests.
pub struct AccountSession {
    client: AsyncClient,
    pub page: String,
    pub origin: String,
    pub locale: String,
    csrf: Mutex<Option<String>>,
}

impl AccountSession {
    pub fn new(client: AsyncClient, page: &str, locale: &str) -> Result<Self> {
        let parsed = Url::parse(page)
            .map_err(|_| SpotApiError::invalid(format!("Invalid account page URL: {page}")))?;
        let origin = format!(
            "{}://{}",
            parsed.scheme(),
            parsed.host_str().unwrap_or("")
        );
        Ok(Self {
            client,
            page: page.to_string(),
            origin,
            locale: locale.to_string(),
            csrf: Mutex::new(None),
        })
    }

    pub async fn prepare(&self, url_override: Option<&str>) -> Result<AccountPage> {
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.headers.push((
            "accept-language".into(),
            self.locale.replace('_', "-"),
        ));
        let resp = self
            .client
            .get(url_override.unwrap_or(&self.page), false, opts)
            .await?;
        let page = AccountPage::parse(&resp.text);
        let token = resp
            .header("x-csrf-token")
            .map(ToString::to_string)
            .or_else(|| page.csrf.clone())
            .or_else(|| {
                page.data
                    .pointer("/props/csrfToken")
                    .or_else(|| page.data.pointer("/props/pageProps/csrf"))
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::base("Spotify account page returned no CSRF token"))?;
        *self.csrf.lock().await = Some(token);
        Ok(page)
    }

    pub async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
        require_csrf: bool,
    ) -> Result<HttpResponse> {
        if require_csrf && self.csrf.lock().await.is_none() {
            self.prepare(None).await?;
        }
        let url = format!("{}{}", self.origin, path);
        for attempt in 0..2 {
            let sent_token = self.csrf.lock().await.clone();
            let mut opts = RequestOptions::new();
            opts.max_attempts = Some(1);
            opts.json = body.clone();
            opts.headers.push(("accept".into(), "application/json".into()));
            opts.headers
                .push(("accept-language".into(), self.locale.replace('_', "-")));
            opts.headers.push(("origin".into(), self.origin.clone()));
            opts.headers.push(("referer".into(), self.page.clone()));
            if let Some(tok) = &sent_token {
                opts.headers.push(("x-csrf-token".into(), tok.clone()));
            }
            let resp = self.client.transport().request(method.clone(), &url, opts).await?;
            let replacement = resp.header("x-csrf-token").map(ToString::to_string);
            if let Some(rep) = &replacement {
                *self.csrf.lock().await = Some(rep.clone());
            }
            if attempt == 0
                && matches!(resp.status, 400 | 401 | 403)
                && replacement.is_some()
                && replacement != sent_token
            {
                continue;
            }
            if !resp.ok() {
                return Err(SpotApiError::http_with_url(
                    format!("Spotify account request failed (HTTP {})", resp.status),
                    Some(resp.status),
                    url,
                ));
            }
            if resp
                .header("content-type")
                .is_some_and(|ct| ct.contains("text/html"))
            {
                return Err(SpotApiError::LoginExpired {
                    message: "Spotify returned an account login page".into(),
                    status_code: Some(401),
                });
            }
            return Ok(resp);
        }
        Err(SpotApiError::base("CSRF retry failed"))
    }
}

/// Authenticated Spotify Account facade combining profile settings + all authenticated helpers.
pub struct Account {
    pub session: Arc<AuthSession>,
    pub http: AccountSession,
    pub library: Library,
    pub liked_tracks: LikedTracks,
    pub stats: ListeningStats,
    pub profiles: Profiles,
    pub notifications: Notifications,
    pub blends: Blends,
    pub transcripts: Transcripts,
    pub lyrics: LyricsClient,
    client_nonce: String,
}

impl Account {
    pub fn new(session: Arc<AuthSession>, locale: &str) -> Result<Self> {
        let client = AsyncClient::from_session(session.clone());
        let http = AccountSession::new(client, "https://www.spotify.com/account/profile/", locale)?;
        Ok(Self {
            library: Library::new(session.clone()),
            liked_tracks: LikedTracks::new(session.clone()),
            stats: ListeningStats::new(session.clone()),
            profiles: Profiles::new(session.clone(), false),
            notifications: Notifications::new(session.clone()),
            blends: Blends::new(session.clone()),
            transcripts: Transcripts::new(session.clone()),
            lyrics: LyricsClient::new(session.clone()),
            session,
            http,
            client_nonce: uuid::Uuid::new_v4().simple().to_string(),
        })
    }

    pub async fn from_cookies(cookies: &str, proxy: Option<&str>, language: &str) -> Result<Self> {
        let session = AuthSession::from_cookies(cookies, proxy, language).await?;
        Self::new(session, "en_US")
    }

    pub async fn get_profile(&self) -> Result<AccountProfile> {
        let resp = self
            .http
            .request(Method::GET, "/api/account-settings/v1/profile", None, false)
            .await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify returned no account profile JSON"))?;
        AccountProfile::from_value(&body)
    }

    pub async fn get_plan(&self) -> Result<AccountPlan> {
        let page = self
            .http
            .prepare(Some("https://www.spotify.com/account/overview/"))
            .await?;
        AccountPlan::from_next_data(&page.data)
    }

    pub async fn verify_login(&self) -> Result<bool> {
        match self.get_profile().await {
            Ok(_) => Ok(true),
            Err(SpotApiError::LoginExpired { .. }) => Ok(false),
            Err(SpotApiError::Http {
                status_code: Some(401 | 403),
                ..
            }) => Ok(false),
            Err(err) => Err(err),
        }
    }

    pub async fn validate_profile(&self, fields: Value) -> Result<Vec<ProfileValidationError>> {
        let resp = self
            .http
            .request(
                Method::POST,
                "/api/account-settings/v1/validate",
                Some(json!({ "profile": fields })),
                true,
            )
            .await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("No profile validation response"))?;
        let rows = body
            .get("validation_errors")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Missing validation_errors array"))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(ProfileValidationError {
                field: row
                    .get("field")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                errors: row
                    .get("errors")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            });
        }
        Ok(out)
    }

    pub async fn edit_profile(
        &self,
        changes: Value,
        password: Option<&str>,
        captcha_token: Option<&str>,
    ) -> Result<std::result::Result<AccountProfile, AccountChallenge>> {
        let token = captcha_token
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| SpotApiError::CaptchaRequired {
                url: "https://www.spotify.com".into(),
                site_key: ACCOUNT_RECAPTCHA_SITE_KEY.into(),
                action: "account_settings/profile_update".into(),
            })?;
        let mut body = json!({
            "profile": changes,
            "recaptcha_token": token,
            "client_nonce": self.client_nonce,
            "callback_url": "https://www.spotify.com/account/profile/challenge",
            "client_info": { "locale": self.http.locale, "capabilities": [1] }
        });
        if let Some(pwd) = password {
            body["password"] = json!(pwd);
        }
        let resp = self
            .http
            .request(Method::PUT, "/api/account-settings/v2/profile", Some(body), true)
            .await?;
        let result = resp
            .json
            .ok_or_else(|| SpotApiError::base("Empty profile edit response"))?;
        if let Some(ch) = result.get("challenge_response") {
            return Ok(Err(AccountChallenge {
                url: ch
                    .get("challenge_url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                session_id: ch
                    .get("session_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                server_nonce: ch
                    .get("server_nonce")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            }));
        }
        let profile_node = result.get("user_profile_response").unwrap_or(&result);
        Ok(Ok(AccountProfile::from_value(profile_node)?))
    }

    pub async fn change_password(&self, current_password: &str, new_password: &str) -> Result<()> {
        if current_password.is_empty() || new_password.is_empty() {
            return Err(SpotApiError::invalid(
                "Current and new passwords are required",
            ));
        }
        self.http
            .request(
                Method::PUT,
                "/api/account-settings/v1/change-password",
                Some(json!({
                    "old_password": current_password,
                    "new_password": new_password
                })),
                true,
            )
            .await?;
        Ok(())
    }

    pub async fn logout_everywhere(&self) -> Result<()> {
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.query
            .push(("continue".into(), "https://www.spotify.com".into()));
        let client = AsyncClient::from_session(self.session.clone());
        client
            .get("https://accounts.spotify.com/revoke_sessions/", false, opts)
            .await?;
        Ok(())
    }
}

/// Password recovery helper matching upstream `spotapi.PasswordReset`.
pub struct PasswordReset {
    http: AccountSession,
    flow_id: String,
}

impl PasswordReset {
    pub fn new(client: AsyncClient, locale: &str) -> Result<Self> {
        let page = format!("https://accounts.spotify.com/{locale}/password-reset");
        let http = AccountSession::new(client, &page, locale)?;
        Ok(Self {
            http,
            flow_id: uuid::Uuid::new_v4().to_string(),
        })
    }

    pub async fn request(&self, email_or_username: &str, captcha_token: &str) -> Result<()> {
        if email_or_username.trim().is_empty() || captcha_token.trim().is_empty() {
            return Err(SpotApiError::invalid(
                "Email/username and CAPTCHA token are required",
            ));
        }
        self.http
            .request(
                Method::POST,
                "/api/password/recovery",
                Some(json!({
                    "emailOrUsername": email_or_username,
                    "captcha": captcha_token,
                    "flowId": self.flow_id,
                    "attemptId": uuid::Uuid::new_v4().to_string()
                })),
                true,
            )
            .await?;
        Ok(())
    }

    pub async fn verify_token(&self, token: &str) -> Result<bool> {
        if token.is_empty() {
            return Err(SpotApiError::invalid("Reset token is required"));
        }
        match self
            .http
            .request(
                Method::POST,
                "/api/password/token-verify",
                Some(json!({ "token": token })),
                true,
            )
            .await
        {
            Ok(_) => Ok(true),
            Err(SpotApiError::Http {
                status_code: Some(400 | 401 | 403),
                ..
            }) => Ok(false),
            Err(e) => Err(e),
        }
    }

    pub async fn reset(
        &self,
        reset_token: &str,
        new_password: &str,
        captcha_token: &str,
    ) -> Result<()> {
        if reset_token.is_empty() || new_password.is_empty() || captcha_token.is_empty() {
            return Err(SpotApiError::invalid(
                "Reset token, new password, and CAPTCHA token are required",
            ));
        }
        self.http
            .request(
                Method::POST,
                "/api/password/reset",
                Some(json!({
                    "password": new_password,
                    "token": reset_token,
                    "captcha": captcha_token,
                    "flowId": self.flow_id
                })),
                true,
            )
            .await?;
        Ok(())
    }
}
