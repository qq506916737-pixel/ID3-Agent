use serde_json::Value;
use std::collections::HashMap;

use crate::errors::ShazamError;

/// The mapping endpoint serves JSON with `application/octet-stream`.
pub const APPLE_TO_SHAZAM_CONTENT_TYPE: &str = "application/octet-stream";

/// Parses the response body of `services/sd/s/a2st/{country}/{language}/{apple_ids}`.
/// Matches upstream `shazamio.apple.parse_apple_to_shazam_keys`:
/// - Non-JSON -> `BadParseData`
/// - `{"error": ...}` -> `BadAppleIds`
/// - Anything other than a string-to-string JSON object -> `BadParseData`
pub fn parse_apple_to_shazam_keys(payload: &str) -> Result<HashMap<String, String>, ShazamError> {
    let answer: Value = serde_json::from_str(payload).map_err(|_| {
        let preview: String = payload.chars().take(200).collect();
        ShazamError::BadParseData(format!("Apple id mapping is not JSON: {preview}"))
    })?;

    let Some(obj) = answer.as_object() else {
        let preview: String = payload.chars().take(200).collect();
        return Err(ShazamError::BadParseData(format!(
            "Apple id mapping is not a map of ids to keys: {preview}"
        )));
    };

    if let Some(err_val) = obj.get("error") {
        return Err(ShazamError::BadAppleIds(format!(
            "Apple ids could not be resolved: {err_val}"
        )));
    }

    let mut out = HashMap::with_capacity(obj.len());
    for (k, v) in obj {
        let Some(s) = v.as_str() else {
            let preview: String = payload.chars().take(200).collect();
            return Err(ShazamError::BadParseData(format!(
                "Apple id mapping is not a map of ids to keys: {preview}"
            )));
        };
        out.insert(k.clone(), s.to_string());
    }
    Ok(out)
}
