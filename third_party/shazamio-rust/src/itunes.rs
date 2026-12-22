use serde::Deserialize;

use crate::errors::ShazamError;

/// Apple's iTunes search returns JSON with `text/javascript`.
pub const ITUNES_SEARCH_CONTENT_TYPE: &str = "text/javascript";
pub const ITUNES_SEARCH_MAX_LIMIT: u32 = 200;

#[derive(Deserialize)]
struct ItunesSong {
    #[serde(rename = "trackId")]
    track_id: u64,
}

#[derive(Deserialize)]
struct ItunesSearchAnswer {
    results: Vec<ItunesSong>,
}

/// Extracts `results[*].trackId` in Apple's returned order.
pub fn parse_itunes_track_ids(payload: &str) -> Result<Vec<u64>, ShazamError> {
    let answer: ItunesSearchAnswer = serde_json::from_str(payload).map_err(|_| {
        let preview: String = payload.chars().take(200).collect();
        ShazamError::BadParseData(format!(
            "iTunes search answer carries no track ids: {preview}"
        ))
    })?;
    Ok(answer.results.into_iter().map(|s| s.track_id).collect())
}
