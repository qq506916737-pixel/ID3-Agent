//! Sparse public Embed snapshot model parsed from `/embed/{kind}/{id}` HTML.

use crate::errors::{Result, SpotApiError};
use crate::protocol::embeds::entity_from_html;
use crate::resources::SpotifyResource;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Public embed snapshot obtained without Pathfinder authentication.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Embed {
    pub resource: SpotifyResource,
    pub name: String,
    pub subtitle: Option<String>,
    pub artists: Vec<String>,
    pub duration_ms: Option<u64>,
    pub preview_url: Option<String>,
    pub image_urls: Vec<String>,
    pub release_date: Option<String>,
}

impl Embed {
    pub fn from_html(html: &str, resource: SpotifyResource) -> Result<Self> {
        let entity = entity_from_html(html, &resource.uri)?;
        let name = entity
            .get("name")
            .or_else(|| entity.get("title"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::base("Spotify embed page returned no title"))?
            .to_string();

        let subtitle = entity
            .get("subtitle")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string);

        let artists: Vec<String> = entity
            .get("artists")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| a.get("name").and_then(Value::as_str))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let duration_ms = entity
            .get("duration")
            .and_then(Value::as_u64)
            .or_else(|| {
                entity
                    .get("duration")
                    .and_then(Value::as_i64)
                    .and_then(|v| (v >= 0).then_some(v as u64))
            });

        let preview_url = entity
            .pointer("/audioPreview/url")
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let image_urls: Vec<String> = entity
            .pointer("/visualIdentity/image")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|img| img.get("url").and_then(Value::as_str))
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let release_date = entity
            .pointer("/releaseDate/isoString")
            .and_then(Value::as_str)
            .map(|s| s.split('T').next().unwrap_or(s).to_string());

        Ok(Self {
            resource,
            name,
            subtitle,
            artists,
            duration_ms,
            preview_url,
            image_urls,
            release_date,
        })
    }
}
