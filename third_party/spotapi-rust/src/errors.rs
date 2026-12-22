//! Public error types matching upstream SpotAPI v2.1.3 exception hierarchy.

use std::fmt;

/// Unified error type returned by `spotapi-rust` operations.
#[derive(Debug)]
pub enum SpotApiError {
    /// An HTTP request failed or returned an unsuccessful response.
    Http {
        message: String,
        status_code: Option<u16>,
        url: Option<String>,
    },
    /// The Spotify login is missing or rejected; obtain a fresh session cookie.
    LoginExpired {
        message: String,
        status_code: Option<u16>,
    },
    /// A WebSocket / dealer operation failed.
    Websocket(String),
    /// A client-side request or response contract could not be processed.
    BaseClient(String),
    /// A playlist operation failed.
    Playlist(String),
    /// A CAPTCHA challenge is required and no token/solver was supplied.
    CaptchaRequired {
        url: String,
        site_key: String,
        action: String,
    },
    /// Invalid caller-supplied argument or Spotify resource identifier.
    InvalidArgument(String),
    /// Local filesystem / cache I/O error.
    Io(std::io::Error),
    /// JSON serialization or deserialization error.
    Json(serde_json::Error),
}

impl SpotApiError {
    pub fn http(message: impl Into<String>, status_code: Option<u16>) -> Self {
        Self::Http {
            message: message.into(),
            status_code,
            url: None,
        }
    }

    pub fn http_with_url(
        message: impl Into<String>,
        status_code: Option<u16>,
        url: impl Into<String>,
    ) -> Self {
        Self::Http {
            message: message.into(),
            status_code,
            url: Some(url.into()),
        }
    }

    pub fn base(message: impl Into<String>) -> Self {
        Self::BaseClient(message.into())
    }

    pub fn playlist(message: impl Into<String>) -> Self {
        Self::Playlist(message.into())
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::InvalidArgument(message.into())
    }

    pub fn status_code(&self) -> Option<u16> {
        match self {
            Self::Http { status_code, .. } | Self::LoginExpired { status_code, .. } => *status_code,
            _ => None,
        }
    }

    /// True if the failure is eligible for public embed fallback or bounded retry.
    pub fn is_fallback_eligible(&self) -> bool {
        match self {
            Self::Http { status_code, .. } => matches!(
                status_code,
                None | Some(404 | 408 | 429 | 500 | 502 | 503 | 504)
            ),
            Self::BaseClient(_) => true,
            _ => false,
        }
    }
}

impl fmt::Display for SpotApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http {
                message,
                status_code: Some(code),
                url: Some(url),
            } => write!(f, "HTTP {code} ({url}): {message}"),
            Self::Http {
                message,
                status_code: Some(code),
                url: None,
            } => write!(f, "HTTP {code}: {message}"),
            Self::Http { message, .. } => write!(f, "HTTP error: {message}"),
            Self::LoginExpired { message, .. } => write!(f, "Login expired: {message}"),
            Self::Websocket(m) => write!(f, "Websocket error: {m}"),
            Self::BaseClient(m) => write!(f, "{m}"),
            Self::Playlist(m) => write!(f, "Playlist error: {m}"),
            Self::CaptchaRequired { action, .. } => {
                write!(f, "CAPTCHA token required for action {action}")
            }
            Self::InvalidArgument(m) => write!(f, "Invalid argument: {m}"),
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Json(e) => write!(f, "JSON error: {e}"),
        }
    }
}

impl std::error::Error for SpotApiError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::Json(e) => Some(e),
            _ => None,
        }
    }
}

impl From<std::io::Error> for SpotApiError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value)
    }
}

impl From<serde_json::Error> for SpotApiError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value)
    }
}

pub type Result<T> = std::result::Result<T, SpotApiError>;
