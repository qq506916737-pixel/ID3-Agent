//! Discovery models: Recommendations, Canvas, CoverColors, Concerts, and Charts.

use crate::errors::{Result, SpotApiError};
use crate::models::catalogue::{
    AlbumOfTrack, ArtistItem, ArtistProfile, ArtistsConnection, ContentRating, CoverArt, Duration,
    ImageSource, Track,
};
use crate::protocol::protobuf::ProtoMessage;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct RecommendedTrack {
    pub track: Track,
    pub score: Option<f64>,
    pub popularity: Option<u32>,
}

pub fn parse_recommended_tracks(body: &Value) -> Result<Vec<RecommendedTrack>> {
    let rows = body
        .get("recommendedTracks")
        .and_then(Value::as_array)
        .ok_or_else(|| SpotApiError::base("Spotify returned no playlist recommendations"))?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let id = row
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::base("Incomplete recommended track (missing id)"))?;
        let name = row
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| SpotApiError::base("Incomplete recommended track (missing name)"))?;

        let artists: Vec<ArtistItem> = row
            .get("artists")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| {
                        let aid = a.get("id").and_then(Value::as_str)?;
                        let aname = a.get("name").and_then(Value::as_str)?;
                        Some(ArtistItem {
                            uri: format!("spotify:artist:{aid}"),
                            id: Some(aid.to_string()),
                            profile: Some(ArtistProfile {
                                name: aname.to_string(),
                            }),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        let album_of_track = row.get("album").and_then(|alb| {
            let aid = alb.get("id").and_then(Value::as_str).filter(|s| !s.is_empty())?;
            let aname = alb.get("name").and_then(Value::as_str).filter(|s| !s.is_empty())?;
            let image_url = alb
                .get("largeImageUrl")
                .or_else(|| alb.get("imageUrl"))
                .and_then(Value::as_str);
            let sources = image_url
                .map(|u| {
                    vec![ImageSource {
                        url: u.to_string(),
                        width: Some(640),
                        height: Some(640),
                    }]
                })
                .unwrap_or_default();
            Some(AlbumOfTrack {
                id: aid.to_string(),
                name: aname.to_string(),
                uri: format!("spotify:album:{aid}"),
                cover_art: Some(CoverArt {
                    extracted_colors: None,
                    sources,
                }),
                ..Default::default()
            })
        });

        let track = Track {
            id: id.to_string(),
            uri: format!("spotify:track:{id}"),
            name: name.to_string(),
            duration: Some(Duration {
                total_milliseconds: row.get("duration").and_then(Value::as_u64).unwrap_or(0),
            }),
            content_rating: Some(ContentRating {
                label: Some(
                    if row.get("explicit").and_then(Value::as_bool) == Some(true) {
                        "EXPLICIT".into()
                    } else {
                        "NONE".into()
                    },
                ),
            }),
            artists: Some(ArtistsConnection {
                items: artists,
                total_count: None,
            }),
            album_of_track,
            ..Default::default()
        };

        out.push(RecommendedTrack {
            track,
            score: row.get("score").and_then(Value::as_f64),
            popularity: row
                .get("popularity")
                .and_then(Value::as_u64)
                .map(|n| n as u32),
        });
    }
    Ok(out)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Canvas {
    pub id: String,
    pub uri: String,
    pub url: String,
    pub track_uri: String,
    pub artist_uri: Option<String>,
    pub artist_name: Option<String>,
    pub artist_image_url: Option<String>,
}

impl Canvas {
    pub fn from_message(msg: &ProtoMessage) -> Self {
        let artists = msg.messages(6);
        let artist = artists.first();
        let non_empty = |s: String| (!s.is_empty()).then_some(s);
        Self {
            id: msg.string(1),
            uri: msg.string(11),
            url: msg.string(2),
            track_uri: msg.string(5),
            artist_uri: artist.and_then(|a| non_empty(a.string(1))),
            artist_name: artist.and_then(|a| non_empty(a.string(2))),
            artist_image_url: artist.and_then(|a| non_empty(a.string(3))),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoverColors {
    pub raw: String,
    pub dark: String,
    pub light: String,
    pub is_fallback: Option<bool>,
}

impl CoverColors {
    pub fn from_value(body: &Value) -> Result<Self> {
        let entries = body
            .get("extractedColors")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 1)
            .ok_or_else(|| SpotApiError::base("Spotify returned no unique image palette"))?;
        let entry = &entries[0];
        let hex = |key: &str| -> Result<String> {
            let v = entry
                .get(key)
                .and_then(|o| o.get("hex"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if v.len() == 7
                && v.starts_with('#')
                && v[1..].bytes().all(|b| b.is_ascii_hexdigit())
            {
                Ok(v.to_string())
            } else {
                Err(SpotApiError::base("Spotify returned an invalid palette color"))
            }
        };
        Ok(Self {
            raw: hex("colorRaw")?,
            dark: hex("colorDark")?,
            light: hex("colorLight")?,
            is_fallback: entry
                .pointer("/colorRaw/isFallback")
                .and_then(Value::as_bool),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConcertArtist {
    pub name: String,
    pub uri: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Concert {
    pub uri: String,
    pub title: String,
    pub start_date: Option<String>,
    pub city: Option<String>,
    pub artists: Vec<ConcertArtist>,
}

impl Concert {
    pub fn from_value(v: &Value) -> Result<Self> {
        let uri = v
            .get("uri")
            .and_then(Value::as_str)
            .filter(|s| s.starts_with("spotify:concert:"))
            .ok_or_else(|| SpotApiError::base("Spotify returned an invalid concert"))?;
        let title = v
            .get("title")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::base("Spotify returned an invalid concert title"))?;

        let mut artists = Vec::new();
        if let Some(items) = v.pointer("/artists/items").and_then(Value::as_array) {
            for item in items {
                if let Some(name) = item.pointer("/data/profile/name").and_then(Value::as_str) {
                    if !name.is_empty() {
                        artists.push(ConcertArtist {
                            name: name.to_string(),
                            uri: item
                                .pointer("/data/uri")
                                .and_then(Value::as_str)
                                .map(ToString::to_string),
                        });
                    }
                }
            }
        }

        Ok(Self {
            uri: uri.to_string(),
            title: title.to_string(),
            start_date: v
                .get("startDateIsoString")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            city: v
                .pointer("/location/city")
                .and_then(Value::as_str)
                .map(ToString::to_string),
            artists,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Chart {
    pub key: &'static str,
    pub name: &'static str,
    pub playlist_id: &'static str,
}

impl Chart {
    pub fn uri(&self) -> String {
        format!("spotify:playlist:{}", self.playlist_id)
    }
}
