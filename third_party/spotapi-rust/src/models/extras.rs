//! Additional SpotAPI models: History, Notifications, Blend, Stats, Profiles, Playback, Batch.

use crate::errors::{Result, SpotApiError};
use crate::models::catalogue::{Artist, ProfilePlaylist, Track};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use url::Url;

/// Per-input result returned by `fetch_many`, keeping individual errors isolated in input order.
#[derive(Debug)]
pub struct BatchItem<T> {
    pub index: usize,
    pub input: String,
    pub result: std::result::Result<T, SpotApiError>,
}

/// Paginated public playlists for a Spotify user profile.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ProfilePlaylists {
    pub items: Vec<ProfilePlaylist>,
    pub total: usize,
    pub offset: usize,
    pub limit: usize,
}

/// Dated recent context or saved action from Spotify's recents view.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecentItem {
    pub uri: String,
    pub name: String,
    pub kind: String,
    pub occurred_on: Option<String>,
    pub activity: String,
    pub contributors: Vec<String>,
    pub image_url: Option<String>,
}

impl RecentItem {
    pub fn from_value(row: &Value) -> Option<Self> {
        let entity = row.pointer("/entity/data")?;
        let uri = entity.get("uri").and_then(Value::as_str)?;
        if !uri.starts_with("spotify:") {
            return None;
        }
        let identity = entity.get("identityTrait");
        let name = identity
            .and_then(|i| i.get("name"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let contributors = identity
            .and_then(|i| i.pointer("/contributors/items"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.get("name").and_then(Value::as_str))
                    .map(ToString::to_string)
                    .collect()
            })
            .unwrap_or_default();

        let occurred_on = row.get("addedAt").and_then(|cal| {
            let y = cal.get("year").and_then(Value::as_i64)?;
            let m = cal.get("month").and_then(Value::as_u64)?;
            let d = cal.get("day").and_then(Value::as_u64)?;
            Some(format!("{y:04}-{m:02}-{d:02}"))
        });

        let saved = row
            .get("formatListAttributes")
            .and_then(Value::as_array)
            .is_some_and(|a| {
                a.iter()
                    .any(|x| x.get("key").and_then(Value::as_str) == Some("recent_type_saved"))
            });

        let image_url = entity
            .pointer("/visualIdentityTrait/squareCoverImage/image/data/sources")
            .and_then(Value::as_array)
            .and_then(|sources| {
                sources
                    .iter()
                    .min_by_key(|s| {
                        let w = s.get("width").and_then(Value::as_i64).unwrap_or(300);
                        (w - 300).abs()
                    })
                    .and_then(|s| s.get("url").and_then(Value::as_str))
                    .map(ToString::to_string)
            });

        Some(Self {
            uri: uri.to_string(),
            name,
            kind: uri.split(':').nth(1).unwrap_or("").to_string(),
            occurred_on,
            activity: if saved { "saved" } else { "played" }.to_string(),
            contributors,
            image_url,
        })
    }
}

/// Spotify notification entry.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Notification {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub uri: Option<String>,
    pub action: Option<String>,
    pub image_url: Option<String>,
    pub is_new: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct NotificationPage {
    pub items: Vec<Notification>,
    pub latest_cursor: Option<String>,
    pub forward_cursor: Option<String>,
}

impl NotificationPage {
    pub fn from_value(body: &Value) -> Result<Self> {
        let rows = body
            .get("notifications")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned no notification list"))?;
        let mut items = Vec::with_capacity(rows.len());
        for row in rows {
            let id = row
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| SpotApiError::base("Notification missing ID"))?
                .to_string();
            items.push(Notification {
                id,
                title: row
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                created_at: row
                    .get("createdTimestamp")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                uri: row
                    .pointer("/action/uri")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                action: row
                    .pointer("/action/type")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                image_url: row
                    .pointer("/userAndEntityImage/entityImage/imageUrl")
                    .and_then(Value::as_str)
                    .map(ToString::to_string),
                is_new: row.get("isNew").and_then(Value::as_bool).unwrap_or(false),
            });
        }
        Ok(Self {
            items,
            latest_cursor: body
                .get("latestCursor")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            forward_cursor: body
                .get("forwardCursor")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        })
    }
}

/// Shareable Spotify Blend invitation.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlendInvitation {
    pub id: String,
    pub url: String,
}

impl BlendInvitation {
    pub fn parse(value: &str) -> Result<Self> {
        let trimmed = value.trim();
        let (id, url) = if trimmed.contains("://") {
            let parsed = Url::parse(trimmed)
                .map_err(|_| SpotApiError::invalid("Invalid Blend invitation URL"))?;
            if parsed.scheme() != "https" || parsed.host_str() != Some("open.spotify.com") {
                return Err(SpotApiError::invalid("Use a Spotify Blend invitation URL"));
            }
            let segs: Vec<&str> = parsed
                .path_segments()
                .map(|it| it.filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            if segs.len() != 3 || segs[0] != "blend" || segs[1] != "taste-match" {
                return Err(SpotApiError::invalid(
                    "This Spotify link is not a Blend invitation",
                ));
            }
            (segs[2].to_string(), trimmed.to_string())
        } else {
            (
                trimmed.to_string(),
                format!("https://open.spotify.com/blend/taste-match/{trimmed}"),
            )
        };

        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(SpotApiError::invalid("Invalid Blend invitation ID"));
        }
        Ok(Self { id, url })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeRange {
    ShortTerm,
    MediumTerm,
    LongTerm,
}

impl TimeRange {
    pub const fn graphql_value(self) -> &'static str {
        match self {
            Self::ShortTerm => "SHORT_TERM",
            Self::MediumTerm => "MID_TERM",
            Self::LongTerm => "LONG_TERM",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TopContent {
    pub artists: Vec<Artist>,
    pub tracks: Vec<Track>,
    pub total_artists: usize,
    pub total_tracks: usize,
}

/// Spotify Connect playback & device models.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlaybackTrack {
    pub uri: String,
    pub name: String,
    pub artist: String,
    pub album: String,
    pub image_url: Option<String>,
    pub duration_ms: u64,
    pub uid: Option<String>,
    pub provider: Option<String>,
}

impl PlaybackTrack {
    pub fn from_value(v: &Value) -> Self {
        let meta = v.get("metadata").filter(|m| m.is_object()).unwrap_or(v);
        let artist = meta
            .get("artist_name")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .unwrap_or_else(|| {
                meta.get("authors")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.get("name").and_then(Value::as_str))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default()
            });
        let image_url = meta
            .get("image_url")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .or_else(|| {
                meta.pointer("/images/0/url")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
            });
        Self {
            uri: v
                .get("uri")
                .or_else(|| meta.get("uri"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            name: meta
                .get("title")
                .or_else(|| meta.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            artist,
            album: meta
                .get("album_title")
                .or_else(|| meta.get("group_name"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            image_url,
            duration_ms: meta
                .get("duration")
                .and_then(|d| {
                    d.as_u64()
                        .or_else(|| d.as_str().and_then(|s| s.parse::<u64>().ok()))
                })
                .unwrap_or(0),
            uid: v.get("uid").and_then(Value::as_str).map(ToString::to_string),
            provider: v
                .get("provider")
                .and_then(Value::as_str)
                .map(ToString::to_string),
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub device_type: String,
    pub volume: Option<u32>,
    pub can_play: bool,
    pub is_active: bool,
    pub is_controllable: Option<bool>,
    pub volume_steps: Option<u32>,
}

impl Device {
    pub fn volume_percent(&self) -> Option<u32> {
        self.volume.map(|v| ((v as f64) * 100.0 / 65535.0).round() as u32)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PlaybackQuality {
    pub bitrate: Option<String>,
    pub target_bitrate: Option<String>,
    pub target_available: Option<bool>,
    pub strategy: Option<String>,
    pub file_origin: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayerState {
    pub timestamp: i64,
    pub active_device_id: Option<String>,
    pub track: Option<PlaybackTrack>,
    pub position: u64,
    pub duration_ms: u64,
    pub is_playing: bool,
    pub is_paused: bool,
    pub playback_speed: f64,
    pub context_uri: Option<String>,
    pub next_tracks: Vec<PlaybackTrack>,
    pub prev_tracks: Vec<PlaybackTrack>,
    pub shuffle: bool,
    pub repeat_context: bool,
    pub repeat_track: bool,
    pub queue_revision: Option<String>,
    pub quality: PlaybackQuality,
    pub modes: HashMap<String, String>,
    pub restrictions: HashMap<String, Vec<String>>,
    pub signals: Vec<String>,
}

impl PlayerState {
    pub fn from_cluster(cluster: &Value) -> Self {
        let ps = cluster.get("player_state").unwrap_or(&Value::Null);
        let opts = ps.get("options").unwrap_or(&Value::Null);
        let is_paused = ps.get("is_paused").and_then(Value::as_bool).unwrap_or(true);
        let is_playing =
            ps.get("is_playing").and_then(Value::as_bool).unwrap_or(false) && !is_paused;

        let mut restrictions = HashMap::new();
        if let Some(rm) = ps.get("restrictions").and_then(Value::as_object) {
            for (k, v) in rm {
                if let Some(arr) = v.as_array() {
                    restrictions.insert(
                        k.clone(),
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(ToString::to_string)
                            .collect(),
                    );
                }
            }
        }

        let mut modes = HashMap::new();
        if let Some(mm) = opts.get("modes").and_then(Value::as_object) {
            for (k, v) in mm {
                if let Some(s) = v.as_str() {
                    modes.insert(k.clone(), s.to_string());
                }
            }
        }

        let parse_tracks = |k: &str| -> Vec<PlaybackTrack> {
            ps.get(k)
                .and_then(Value::as_array)
                .map(|a| a.iter().map(PlaybackTrack::from_value).collect())
                .unwrap_or_default()
        };

        Self {
            timestamp: cluster
                .get("timestamp")
                .and_then(Value::as_i64)
                .unwrap_or(0),
            active_device_id: cluster
                .get("active_device_id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            track: ps
                .get("track")
                .filter(|t| t.is_object())
                .map(PlaybackTrack::from_value),
            position: ps
                .get("position_as_of_timestamp")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            duration_ms: ps.get("duration").and_then(Value::as_u64).unwrap_or(0),
            is_playing,
            is_paused,
            playback_speed: ps
                .get("playback_speed")
                .and_then(Value::as_f64)
                .filter(|s| s.is_finite() && *s >= 0.0)
                .unwrap_or(1.0),
            context_uri: ps
                .get("context_uri")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(ToString::to_string),
            next_tracks: parse_tracks("next_tracks"),
            prev_tracks: parse_tracks("prev_tracks"),
            shuffle: opts
                .get("shuffling_context")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            repeat_context: opts
                .get("repeating_context")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            repeat_track: opts
                .get("repeating_track")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            queue_revision: ps
                .get("queue_revision")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            quality: ps
                .get("playback_quality")
                .map(|q| PlaybackQuality {
                    bitrate: q
                        .get("bitrate_level")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    target_bitrate: q
                        .get("target_bitrate_level")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    target_available: q.get("target_bitrate_available").and_then(Value::as_bool),
                    strategy: q
                        .get("strategy")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                    file_origin: q
                        .get("file_origin")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                })
                .unwrap_or_default(),
            modes,
            restrictions,
            signals: ps
                .get("signals")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(ToString::to_string)
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    pub fn repeat_mode(&self) -> &'static str {
        if self.repeat_track {
            "track"
        } else if self.repeat_context {
            "context"
        } else {
            "off"
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlaybackUpdate {
    pub state_machine_id: String,
    pub state_id: Option<String>,
    pub state_index: i64,
    pub paused: bool,
    pub position_ms: Option<u64>,
    pub track: Option<PlaybackTrack>,
}
