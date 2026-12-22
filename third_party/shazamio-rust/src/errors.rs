use std::fmt;

/// Error hierarchy mirroring upstream `shazamio.exceptions` plus Rust core/transport errors.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShazamError {
    FailedDecodeJson {
        status: u16,
        snippet: String,
    },
    BadCityName(String),
    BadCountryName(String),
    BadMethod(String),
    BadParseData(String),
    BadResponseStatus {
        url: String,
        status: u16,
    },
    BadContentType {
        url: String,
        actual: String,
        expected: String,
    },
    BadAppleIds(String),
    RateLimited {
        url: String,
        retry_after_secs: Option<u64>,
    },
    InvalidArgument(String),
    Signature(String),
    Transport(String),
}

impl ShazamError {
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::FailedDecodeJson { .. } => "failed_decode_json",
            Self::BadCityName(_) => "bad_city_name",
            Self::BadCountryName(_) => "bad_country_name",
            Self::BadMethod(_) => "bad_method",
            Self::BadParseData(_) => "bad_parse_data",
            Self::BadResponseStatus { .. } => "bad_response_status",
            Self::BadContentType { .. } => "bad_content_type",
            Self::BadAppleIds(_) => "bad_apple_ids",
            Self::RateLimited { .. } => "rate_limited",
            Self::InvalidArgument(_) => "invalid_argument",
            Self::Signature(_) => "signature_error",
            Self::Transport(_) => "transport_error",
        }
    }

    pub const fn is_retryable_status(code: u16) -> bool {
        matches!(code, 429 | 500 | 502 | 503 | 504)
    }
}

impl fmt::Display for ShazamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::FailedDecodeJson { status, snippet } => {
                write!(f, "Failed to decode json (status={status}): {snippet}")
            }
            Self::BadCityName(msg) => write!(f, "BadCityName: {msg}"),
            Self::BadCountryName(msg) => write!(f, "BadCountryName: {msg}"),
            Self::BadMethod(msg) => write!(f, "BadMethod: {msg}"),
            Self::BadParseData(msg) => write!(f, "BadParseData: {msg}"),
            Self::BadResponseStatus { url, status } => {
                write!(f, "{url} answered {status}")
            }
            Self::BadContentType {
                url,
                actual,
                expected,
            } => write!(f, "{url} answered {actual}, expected {expected}"),
            Self::BadAppleIds(msg) => write!(f, "BadAppleIds: {msg}"),
            Self::RateLimited {
                url,
                retry_after_secs: Some(s),
            } => write!(f, "{url} rate limited the request (retry-after {s}s)"),
            Self::RateLimited {
                url,
                retry_after_secs: None,
            } => write!(f, "{url} rate limited the request"),
            Self::InvalidArgument(msg) => write!(f, "InvalidArgument: {msg}"),
            Self::Signature(msg) => write!(f, "SignatureError: {msg}"),
            Self::Transport(msg) => write!(f, "TransportError: {msg}"),
        }
    }
}

impl std::error::Error for ShazamError {}
