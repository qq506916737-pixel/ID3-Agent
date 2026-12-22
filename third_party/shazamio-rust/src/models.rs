use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use uuid::Uuid;

use crate::endpoints::Endpoints;
use crate::errors::ShazamError;

const SPOTIFY_TYPE: &str = "SPOTIFY";
const SPOTIFY_SEARCH_PREFIX: &str = "spotify:search:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShareModel {
    pub subject: String,
    pub text: String,
    pub href: String,
    pub image: String,
    pub twitter: String,
    pub html: String,
    pub snapchat: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionModel {
    pub name: String,
    #[serde(rename = "type")]
    pub action_type: String,
    pub share: ShareModel,
    pub uri: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongMetaPages {
    pub image: String,
    pub caption: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongMetadata {
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SongSection {
    #[serde(default, alias = "metapages")]
    pub meta_pages: Vec<SongMetaPages>,
    #[serde(alias = "tabname")]
    pub tab_name: String,
    #[serde(default)]
    pub metadata: Vec<SongMetadata>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BaseIdTypeModel {
    #[serde(rename = "type")]
    pub item_type: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TopTracksModel {
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArtistSection {
    pub id: String,
    pub name: String,
    pub verified: bool,
    #[serde(default)]
    pub actions: Vec<BaseIdTypeModel>,
    #[serde(alias = "tabname")]
    pub tab_name: String,
    #[serde(alias = "toptracks")]
    pub top_tracks: TopTracksModel,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BeaconDataLyricsSection {
    #[serde(default, alias = "lyricsid")]
    pub lyrics_id: Option<String>,
    #[serde(default, alias = "providername")]
    pub provider_name: Option<String>,
    #[serde(default, alias = "commontrackid")]
    pub common_track_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LyricsSection {
    #[serde(default)]
    pub text: Vec<String>,
    #[serde(default)]
    pub footer: String,
    #[serde(alias = "tabname")]
    pub tab_name: String,
    #[serde(default, alias = "beacondata")]
    pub beacon_data: Option<BeaconDataLyricsSection>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VideoSection {
    #[serde(alias = "tabname")]
    pub tab_name: String,
    #[serde(alias = "youtubeurl")]
    pub youtube_url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RelatedSection {
    pub url: String,
    #[serde(alias = "tabname")]
    pub tab_name: String,
}

/// Discriminated union of Shazam track sections (`type` tag).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum TrackSection {
    #[serde(rename = "SONG")]
    Song(SongSection),
    #[serde(rename = "VIDEO")]
    Video(VideoSection),
    #[serde(rename = "LYRICS")]
    Lyrics(LyricsSection),
    #[serde(rename = "RELATED")]
    Related(RelatedSection),
    #[serde(rename = "ARTIST")]
    Artist(ArtistSection),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HubProviderAction {
    pub name: String,
    #[serde(rename = "type")]
    pub action_type: String,
    pub uri: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HubProvider {
    pub caption: String,
    #[serde(rename = "type")]
    pub provider_type: String,
    #[serde(default)]
    pub actions: Vec<HubProviderAction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YoutubeDimensions {
    pub width: i64,
    pub height: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YoutubeImage {
    pub dimensions: YoutubeDimensions,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct YoutubeData {
    pub caption: String,
    pub image: YoutubeImage,
    pub actions: Vec<HubProviderAction>,
    pub uri: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl YoutubeData {
    pub fn from_value(payload: &Value) -> Result<Self, ShazamError> {
        let obj = payload.as_object().ok_or_else(|| {
            ShazamError::BadParseData(format!(
                "Shazam answer is not a `YoutubeData`: {}",
                snippet(payload)
            ))
        })?;
        let caption = obj
            .get("caption")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ShazamError::BadParseData(format!(
                    "Shazam answer is not a `YoutubeData`: {}",
                    snippet(payload)
                ))
            })?
            .to_string();
        let image_val = obj.get("image").ok_or_else(|| {
            ShazamError::BadParseData(format!(
                "Shazam answer is not a `YoutubeData`: {}",
                snippet(payload)
            ))
        })?;
        let image: YoutubeImage = serde_json::from_value(image_val.clone()).map_err(|e| {
            ShazamError::BadParseData(format!(
                "Shazam answer is not a `YoutubeData`: {e}; {}",
                snippet(payload)
            ))
        })?;
        let actions_val = obj.get("actions").ok_or_else(|| {
            ShazamError::BadParseData(format!(
                "Shazam answer is not a `YoutubeData`: {}",
                snippet(payload)
            ))
        })?;
        let actions: Vec<HubProviderAction> =
            serde_json::from_value(actions_val.clone()).map_err(|e| {
                ShazamError::BadParseData(format!(
                    "Shazam answer is not a `YoutubeData`: {e}; {}",
                    snippet(payload)
                ))
            })?;
        let uri = actions.first().map(|a| a.uri.clone());
        let mut extra = BTreeMap::new();
        for (k, v) in obj {
            if !matches!(k.as_str(), "caption" | "image" | "actions" | "uri") {
                extra.insert(k.clone(), v.clone());
            }
        }
        Ok(Self {
            caption,
            image,
            actions,
            uri,
            extra,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchModel {
    pub id: String,
    pub offset: f64,
    #[serde(alias = "timeskew")]
    pub time_skew: f64,
    #[serde(alias = "frequencyskew")]
    pub frequency_skew: f64,
    #[serde(default)]
    pub channel: Option<String>,
}

impl MatchModel {
    pub fn max_abs_skew(&self) -> f64 {
        self.time_skew.abs().max(self.frequency_skew.abs())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LocationModel {
    pub accuracy: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackInfo {
    pub key: u64,
    pub title: String,
    pub subtitle: String,
    pub artist_id: Option<String>,
    pub shazam_url: String,
    pub photo_url: Option<String>,
    pub spotify_uri_query: Option<String>,
    pub apple_music_url: Option<String>,
    pub ringtone: Option<String>,
    pub providers: Vec<HubProvider>,
    pub spotify_uri: Option<String>,
    pub youtube_link: String,
    pub sections: Vec<TrackSection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apple_track_id: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl TrackInfo {
    pub fn from_value(payload: &Value) -> Result<Self, ShazamError> {
        Self::parse_with_options(payload, &Endpoints::default(), true)
    }

    pub fn parse_with_options(
        payload: &Value,
        endpoints: &Endpoints,
        strict_sections: bool,
    ) -> Result<Self, ShazamError> {
        let obj = payload.as_object().ok_or_else(|| {
            ShazamError::BadParseData(format!(
                "Shazam answer is not a `TrackInfo`: {}",
                snippet(payload)
            ))
        })?;

        let key = parse_u64_key(obj.get("key")).ok_or_else(|| {
            ShazamError::BadParseData(format!(
                "Shazam answer is not a `TrackInfo`: missing or invalid `key`: {}",
                snippet(payload)
            ))
        })?;
        let title = obj
            .get("title")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ShazamError::BadParseData(format!(
                    "Shazam answer is not a `TrackInfo`: missing `title`: {}",
                    snippet(payload)
                ))
            })?
            .to_string();
        let subtitle = obj
            .get("subtitle")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                ShazamError::BadParseData(format!(
                    "Shazam answer is not a `TrackInfo`: missing `subtitle`: {}",
                    snippet(payload)
                ))
            })?
            .to_string();

        // `artists[0].id` is always literal "42" on Shazam payloads; `adamid` identifies the artist.
        let artist_id = obj
            .get("artists")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|first| first.get("adamid"))
            .and_then(value_as_string);

        let photo_url = obj
            .get("images")
            .and_then(|v| v.get("coverarthq"))
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let hub = obj.get("hub");
        let raw_apple_music_url = hub
            .and_then(|h| h.get("options"))
            .and_then(Value::as_array)
            .and_then(|opts| opts.first())
            .and_then(|opt| opt.get("actions"))
            .and_then(Value::as_array)
            .and_then(|acts| acts.first())
            .and_then(|act| act.get("uri"))
            .and_then(Value::as_str);
        let apple_music_url = raw_apple_music_url.map(strip_url_query);

        let ringtone = hub
            .and_then(|h| h.get("actions"))
            .and_then(Value::as_array)
            .and_then(|acts| acts.get(1))
            .and_then(|act| act.get("uri"))
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let apple_track_id = hub
            .and_then(|h| h.get("actions"))
            .and_then(Value::as_array)
            .and_then(|acts| acts.first())
            .and_then(|act| act.get("id"))
            .and_then(value_as_string)
            .or_else(|| {
                hub.and_then(|h| h.get("options"))
                    .and_then(Value::as_array)
                    .and_then(|opts| opts.first())
                    .and_then(|opt| opt.get("actions"))
                    .and_then(Value::as_array)
                    .and_then(|acts| acts.first())
                    .and_then(|act| act.get("id"))
                    .and_then(value_as_string)
            });

        let providers: Vec<HubProvider> = match hub.and_then(|h| h.get("providers")) {
            Some(Value::Array(arr)) => {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    match serde_json::from_value::<HubProvider>(item.clone()) {
                        Ok(p) => out.push(p),
                        Err(e) if strict_sections => {
                            return Err(ShazamError::BadParseData(format!(
                                "Shazam answer is not a `TrackInfo`: invalid hub provider: {e}"
                            )));
                        }
                        Err(_) => {}
                    }
                }
                out
            }
            Some(Value::Null) | None => Vec::new(),
            Some(_) if strict_sections => {
                return Err(ShazamError::BadParseData(
                    "Shazam answer is not a `TrackInfo`: `hub.providers` is not a list".into(),
                ));
            }
            Some(_) => Vec::new(),
        };

        let mut sections = Vec::new();
        if let Some(raw_sections) = obj.get("sections") {
            match raw_sections {
                Value::Array(arr) => {
                    for sec in arr {
                        match serde_json::from_value::<TrackSection>(sec.clone()) {
                            Ok(parsed) => sections.push(parsed),
                            Err(e) if strict_sections => {
                                return Err(ShazamError::BadParseData(format!(
                                    "Shazam answer is not a `TrackInfo`: invalid section: {e}"
                                )));
                            }
                            Err(_) => {}
                        }
                    }
                }
                Value::Null => {}
                _ => {
                    return Err(ShazamError::BadParseData(format!(
                        "Shazam answer is not a `TrackInfo`: `sections` is not a list: {}",
                        snippet(payload)
                    )));
                }
            }
        }

        let shazam_url = format!("https://www.shazam.com/track/{key}");
        let spotify_uri = providers
            .iter()
            .find(|p| p.provider_type == SPOTIFY_TYPE && !p.actions.is_empty())
            .map(|p| p.actions[0].uri.clone());
        let spotify_uri_query = spotify_uri.as_deref().and_then(|uri| {
            uri.split_once(SPOTIFY_SEARCH_PREFIX)
                .map(|(_, q)| q.to_string())
        });
        let youtube_link = sections
            .iter()
            .find_map(|s| match s {
                TrackSection::Video(v) => Some(v.youtube_url.clone()),
                _ => None,
            })
            .unwrap_or_else(|| endpoints.format_youtube_video(key, &subtitle, &title));

        let mut extra = BTreeMap::new();
        for (k, v) in obj {
            if !matches!(
                k.as_str(),
                "key" | "title" | "subtitle" | "artists" | "images" | "hub" | "sections"
            ) {
                extra.insert(k.clone(), v.clone());
            }
        }

        Ok(Self {
            key,
            title,
            subtitle,
            artist_id,
            shazam_url,
            photo_url,
            spotify_uri_query,
            apple_music_url,
            ringtone,
            providers,
            spotify_uri,
            youtube_link,
            sections,
            apple_track_id,
            extra,
        })
    }

    pub fn song_section(&self) -> Option<&SongSection> {
        self.sections.iter().find_map(|s| match s {
            TrackSection::Song(song) => Some(song),
            _ => None,
        })
    }

    pub fn lyrics_section(&self) -> Option<&LyricsSection> {
        self.sections.iter().find_map(|s| match s {
            TrackSection::Lyrics(lyrics) => Some(lyrics),
            _ => None,
        })
    }

    pub fn related_url(&self) -> Option<&str> {
        self.sections.iter().find_map(|s| match s {
            TrackSection::Related(rel) => Some(rel.url.as_str()),
            _ => None,
        })
    }

    pub fn metadata_value(&self, names: &[&str]) -> Option<&str> {
        let sec = self.song_section()?;
        for item in &sec.metadata {
            if names
                .iter()
                .any(|n| item.title.trim().eq_ignore_ascii_case(n))
            {
                let text = item.text.trim();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
        None
    }

    /// Album name from the `SONG` section metadata.
    pub fn album(&self) -> Option<&str> {
        self.metadata_value(&["Album", "专辑", "專輯"]).or_else(|| {
            self.song_section()
                .and_then(|s| s.metadata.first())
                .map(|m| m.text.trim())
                .filter(|s| !s.is_empty())
        })
    }

    /// Record label from the `SONG` section metadata.
    pub fn label(&self) -> Option<&str> {
        self.metadata_value(&["Label", "唱片公司", "厂牌", "廠牌"])
    }

    /// Release year or date from the `SONG` section metadata.
    pub fn released(&self) -> Option<&str> {
        self.metadata_value(&["Released", "发行日期", "發行日期", "发行年份", "發行年份"])
    }

    /// Primary genre from unmodeled `genres.primary` when present.
    pub fn primary_genre(&self) -> Option<&str> {
        self.extra
            .get("genres")
            .and_then(|g| g.get("primary"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// ISRC code from unmodeled `isrc` when present.
    pub fn isrc(&self) -> Option<&str> {
        self.extra
            .get("isrc")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResponseTrack {
    pub tag_id: Option<String>,
    pub retry_ms: Option<u64>,
    pub location: Option<LocationModel>,
    pub matches: Vec<MatchModel>,
    pub timestamp: Option<u64>,
    pub timezone: Option<String>,
    pub track: Option<TrackInfo>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub extra: BTreeMap<String, Value>,
}

impl ResponseTrack {
    pub fn from_value(payload: &Value) -> Result<Self, ShazamError> {
        Self::parse_with_options(payload, &Endpoints::default(), true)
    }

    pub fn parse_with_options(
        payload: &Value,
        endpoints: &Endpoints,
        strict_sections: bool,
    ) -> Result<Self, ShazamError> {
        let obj = payload.as_object().ok_or_else(|| {
            ShazamError::BadParseData(format!(
                "Shazam answer is not a `ResponseTrack`: {}",
                snippet(payload)
            ))
        })?;

        let tag_id = match obj.get("tagid").or_else(|| obj.get("tag_id")) {
            Some(Value::String(s)) => {
                let parsed = Uuid::parse_str(s).map_err(|_| {
                    ShazamError::BadParseData(format!(
                        "Shazam answer is not a `ResponseTrack`: invalid tagid {s:?}"
                    ))
                })?;
                Some(parsed.to_string())
            }
            Some(Value::Null) => None,
            None => {
                if strict_sections {
                    return Err(ShazamError::BadParseData(format!(
                        "Shazam answer is not a `ResponseTrack`: missing `tagid`: {}",
                        snippet(payload)
                    )));
                }
                None
            }
            Some(_) => {
                return Err(ShazamError::BadParseData(format!(
                    "Shazam answer is not a `ResponseTrack`: invalid `tagid`: {}",
                    snippet(payload)
                )));
            }
        };

        let retry_ms = match obj.get("retryms").or_else(|| obj.get("retry_ms")) {
            Some(Value::Number(n)) => n.as_u64(),
            Some(Value::Null) | None => None,
            Some(_) => {
                return Err(ShazamError::BadParseData(format!(
                    "Shazam answer is not a `ResponseTrack`: invalid `retryms`: {}",
                    snippet(payload)
                )));
            }
        };

        let location = match obj.get("location") {
            Some(Value::Null) | None => None,
            Some(v) => Some(serde_json::from_value::<LocationModel>(v.clone()).map_err(|e| {
                ShazamError::BadParseData(format!(
                    "Shazam answer is not a `ResponseTrack`: invalid `location`: {e}"
                ))
            })?),
        };

        let matches = match obj.get("matches") {
            Some(Value::Array(arr)) => {
                let mut out = Vec::with_capacity(arr.len());
                for item in arr {
                    out.push(serde_json::from_value::<MatchModel>(item.clone()).map_err(
                        |e| {
                            ShazamError::BadParseData(format!(
                                "Shazam answer is not a `ResponseTrack`: invalid match: {e}"
                            ))
                        },
                    )?);
                }
                out
            }
            Some(Value::Null) | None => Vec::new(),
            Some(_) => {
                return Err(ShazamError::BadParseData(format!(
                    "Shazam answer is not a `ResponseTrack`: `matches` is not a list: {}",
                    snippet(payload)
                )));
            }
        };

        let timestamp = obj.get("timestamp").and_then(Value::as_u64);
        let timezone = obj
            .get("timezone")
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let track = match obj.get("track") {
            Some(Value::Null) | None => None,
            Some(v) => Some(TrackInfo::parse_with_options(
                v,
                endpoints,
                strict_sections,
            )?),
        };

        let mut extra = BTreeMap::new();
        for (k, v) in obj {
            if !matches!(
                k.as_str(),
                "tagid"
                    | "tag_id"
                    | "retryms"
                    | "retry_ms"
                    | "location"
                    | "matches"
                    | "timestamp"
                    | "timezone"
                    | "track"
            ) {
                extra.insert(k.clone(), v.clone());
            }
        }

        Ok(Self {
            tag_id,
            retry_ms,
            location,
            matches,
            timestamp,
            timezone,
            track,
            extra,
        })
    }

    /// Rejects matches whose first match has `max(|time_skew|, |frequency_skew|) > max_skew`.
    /// Matches upstream `_reject_skewed`: clears both `matches` and `track`.
    pub fn reject_skewed(mut self, max_skew: f64) -> (Self, bool) {
        if let Some(first) = self.matches.first() {
            if first.max_abs_skew() > max_skew {
                self.matches.clear();
                self.track = None;
                return (self, true);
            }
        }
        (self, false)
    }
}

/// One row of a Shazam CSV chart (`Rank,Artist,Title`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartTrack {
    pub rank: u32,
    pub artist: String,
    pub title: String,
}

/// Convenience serializer helpers matching `shazamio.Serialize`.
pub struct SerializeHelper;

impl SerializeHelper {
    pub fn track(payload: &Value) -> Result<TrackInfo, ShazamError> {
        TrackInfo::from_value(payload)
    }

    pub fn full_track(payload: &Value) -> Result<ResponseTrack, ShazamError> {
        ResponseTrack::from_value(payload)
    }

    pub fn youtube(payload: &Value) -> Result<YoutubeData, ShazamError> {
        YoutubeData::from_value(payload)
    }
}

fn parse_u64_key(val: Option<&Value>) -> Option<u64> {
    match val? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn value_as_string(val: &Value) -> Option<String> {
    match val {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn strip_url_query(raw: &str) -> String {
    if let Ok(mut parsed) = reqwest::Url::parse(raw) {
        parsed.set_query(None);
        parsed.to_string()
    } else {
        raw.split('?').next().unwrap_or(raw).to_string()
    }
}

fn snippet(v: &Value) -> String {
    v.to_string().chars().take(200).collect()
}
