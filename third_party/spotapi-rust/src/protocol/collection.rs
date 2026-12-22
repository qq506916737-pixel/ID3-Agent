//! Decoder for JSON collection notifications sent by Spotify's dealer WebSocket.

use crate::errors::{Result, SpotApiError};
use serde_json::Value;

/// Extract `(spotify:track:<id>, saved)` transitions from a `hm://collection/collection/.../json` packet.
pub fn collection_changes(packet: &Value) -> Result<Vec<(String, bool)>> {
    let uri = packet
        .get("uri")
        .or_else(|| packet.get("ident"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !uri.starts_with("hm://collection/collection/") || !uri.ends_with("/json") {
        return Ok(Vec::new());
    }

    let payloads = packet
        .get("payloads")
        .and_then(Value::as_array)
        .ok_or_else(|| SpotApiError::base("Collection notification has no payload list"))?;

    let mut changes = Vec::new();
    for payload in payloads {
        let raw = payload
            .as_str()
            .ok_or_else(|| SpotApiError::base("Collection notification has an invalid JSON payload"))?;
        let decoded: Value = serde_json::from_str(raw)
            .map_err(|_| SpotApiError::base("Collection notification contains invalid JSON"))?;
        let items = decoded
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Collection notification has no items"))?;
        for item in items {
            let entry = item
                .as_object()
                .ok_or_else(|| SpotApiError::base("Collection notification contains an invalid item"))?;
            if entry.get("type").and_then(Value::as_str) != Some("track") {
                continue;
            }
            let id = entry
                .get("identifier")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    SpotApiError::base("Collection notification has invalid track fields")
                })?;
            let removed = entry
                .get("removed")
                .and_then(Value::as_bool)
                .ok_or_else(|| {
                    SpotApiError::base("Collection notification has invalid track fields")
                })?;
            changes.push((format!("spotify:track:{id}"), !removed));
        }
    }

    Ok(changes)
}
