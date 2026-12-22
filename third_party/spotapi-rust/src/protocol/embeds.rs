//! Extraction of public Spotify entity JSON from `/embed/{kind}/{id}` HTML pages.

use crate::errors::{Result, SpotApiError};
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

static NEXT_DATA_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<script\s+id=["']__NEXT_DATA__["'][^>]*>(.*?)</script>"#).unwrap()
});

/// Parse `<script id="__NEXT_DATA__">` from an embed HTML page and validate the entity URI.
pub fn entity_from_html(html: &str, expected_uri: &str) -> Result<Value> {
    let raw_json = NEXT_DATA_RE
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim())
        .ok_or_else(|| SpotApiError::base("Spotify embed page has no __NEXT_DATA__ payload"))?;

    let root: Value = serde_json::from_str(raw_json)
        .map_err(|e| SpotApiError::base(format!("Spotify embed page contains invalid JSON: {e}")))?;

    let entity = root
        .pointer("/props/pageProps/state/data/entity")
        .cloned()
        .ok_or_else(|| SpotApiError::base("Spotify embed page returned no entity"))?;

    let returned_uri = entity.get("uri").and_then(Value::as_str).unwrap_or("");
    if !expected_uri.is_empty() && !returned_uri.is_empty() && returned_uri != expected_uri {
        return Err(SpotApiError::base(format!(
            "Spotify embed page returned unexpected URI: {returned_uri} (expected {expected_uri})"
        )));
    }

    Ok(entity)
}
