//! Authenticated library & liked-tracks models.

use crate::errors::{Result, SpotApiError};
use crate::models::catalogue::{track_from_value, Track};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SavedTrack {
    pub uri: String,
    pub added_at: Option<String>,
    pub track: Option<Track>,
}

impl SavedTrack {
    pub fn from_value(row: &Value) -> Self {
        let wrapper = row.get("track");
        let data = wrapper.and_then(|w| w.get("data"));
        let uri = wrapper
            .and_then(|w| {
                w.get("_uri")
                    .or_else(|| w.get("uri"))
                    .and_then(Value::as_str)
            })
            .or_else(|| data.and_then(|d| d.get("uri")).and_then(Value::as_str))
            .unwrap_or("")
            .to_string();

        let track = data.and_then(|d| {
            let has_name = d.get("name").and_then(Value::as_str).is_some_and(|s| !s.is_empty());
            if has_name && !uri.is_empty() {
                track_from_value(d, Some(&uri))
            } else {
                None
            }
        });

        let added_at = row
            .pointer("/addedAt/isoString")
            .and_then(Value::as_str)
            .map(ToString::to_string);

        Self {
            uri,
            added_at,
            track,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryOption {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibraryItem {
    pub uri: String,
    pub name: String,
    pub kind: String,
    pub added_at: Option<String>,
    pub played_at: Option<String>,
    pub pinned: bool,
    pub pinnable: bool,
    pub depth: u32,
}

impl LibraryItem {
    pub fn from_value(row: &Value) -> Self {
        let wrapper = row.get("item");
        let data = wrapper.and_then(|w| w.get("data"));
        let uri = wrapper
            .and_then(|w| w.get("_uri").and_then(Value::as_str))
            .or_else(|| {
                data.and_then(|d| {
                    d.get("uri")
                        .or_else(|| d.get("folderUri"))
                        .and_then(Value::as_str)
                })
            })
            .unwrap_or("")
            .to_string();
        let name = data
            .and_then(|d| {
                d.get("name")
                    .or_else(|| d.pointer("/profile/name"))
                    .and_then(Value::as_str)
            })
            .unwrap_or("")
            .to_string();
        let kind = uri
            .split(':')
            .nth(1)
            .map(ToString::to_string)
            .or_else(|| {
                data.and_then(|d| d.get("__typename"))
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            })
            .unwrap_or_default();

        Self {
            uri,
            name,
            kind,
            added_at: row
                .pointer("/addedAt/isoString")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            played_at: row
                .pointer("/playedAt/isoString")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            pinned: row.get("pinned").and_then(Value::as_bool).unwrap_or(false),
            pinnable: row
                .get("pinnable")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            depth: row.get("depth").and_then(Value::as_u64).unwrap_or(0) as u32,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LibraryPage {
    pub items: Vec<LibraryItem>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
    pub filters: Vec<LibraryOption>,
    pub sort_orders: Vec<LibraryOption>,
}

impl LibraryPage {
    pub fn from_value(page: &Value) -> Result<Self> {
        let raw_items = page
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned no library items"))?;
        let parse_opts = |key: &str| -> Vec<LibraryOption> {
            page.get(key)
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|o| {
                            Some(LibraryOption {
                                id: o.get("id")?.as_str()?.to_string(),
                                name: o.get("name")?.as_str()?.to_string(),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        Ok(Self {
            items: raw_items.iter().map(LibraryItem::from_value).collect(),
            total: page
                .get("totalCount")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize,
            offset: page
                .pointer("/pagingInfo/offset")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize,
            limit: page
                .pointer("/pagingInfo/limit")
                .and_then(Value::as_u64)
                .unwrap_or(0) as usize,
            filters: parse_opts("availableFilters"),
            sort_orders: parse_opts("availableSortOrders"),
        })
    }
}
