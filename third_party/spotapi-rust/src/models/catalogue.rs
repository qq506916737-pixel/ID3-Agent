//! Strongly typed Spotify public catalogue & credits models matching SpotAPI v2.1.3.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageSource {
    pub url: String,
    pub height: Option<u32>,
    pub width: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ColorDark {
    pub hex: Option<String>,
    pub is_fallback: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExtractedColors {
    pub color_dark: Option<ColorDark>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CoverArt {
    pub extracted_colors: Option<ExtractedColors>,
    pub sources: Vec<ImageSource>,
}

impl CoverArt {
    /// Return the highest-resolution artwork URL available (typically 640x640).
    pub fn best_url(&self) -> Option<&str> {
        self.sources
            .iter()
            .filter(|s| !s.url.is_empty())
            .max_by_key(|s| s.width.unwrap_or(0).max(s.height.unwrap_or(0)))
            .map(|s| s.url.as_str())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Duration {
    pub total_milliseconds: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContentRating {
    pub label: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Playability {
    pub playable: Option<bool>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SharingInfo {
    pub share_id: Option<String>,
    pub share_url: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CopyrightItem {
    pub text: String,
    #[serde(rename = "type", default)]
    pub copyright_type: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Copyright {
    pub items: Vec<CopyrightItem>,
    pub total_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ReleaseDate {
    pub iso_string: Option<String>,
    pub precision: Option<String>,
    pub year: Option<i32>,
    pub month: Option<u32>,
    pub day: Option<u32>,
}

impl ReleaseDate {
    /// Return normalized ISO date (`YYYY-MM-DD`, `YYYY-MM`, or `YYYY`).
    pub fn normalized(&self) -> String {
        if let Some(iso) = &self.iso_string {
            let trimmed = iso.trim();
            if !trimmed.is_empty() {
                let date_part = trimmed.split('T').next().unwrap_or(trimmed);
                match self.precision.as_deref() {
                    Some("YEAR") => return date_part.chars().take(4).collect(),
                    Some("MONTH") => return date_part.chars().take(7).collect(),
                    _ => return date_part.to_string(),
                }
            }
        }
        if let Some(y) = self.year {
            if let Some(m) = self.month {
                if let Some(d) = self.day {
                    return format!("{y:04}-{m:02}-{d:02}");
                }
                return format!("{y:04}-{m:02}");
            }
            return format!("{y:04}");
        }
        String::new()
    }

    pub fn year_value(&self) -> Option<i32> {
        if self.year.is_some() {
            return self.year;
        }
        self.iso_string
            .as_deref()
            .and_then(|s| s.get(..4))
            .and_then(|y| y.parse::<i32>().ok())
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistProfile {
    pub name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistItem {
    pub uri: String,
    pub id: Option<String>,
    pub profile: Option<ArtistProfile>,
}

impl ArtistItem {
    pub fn name(&self) -> &str {
        self.profile
            .as_ref()
            .map(|p| p.name.as_str())
            .unwrap_or("")
    }

    pub fn resolved_id(&self) -> &str {
        self.id
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.uri.rsplit(':').next().unwrap_or(""))
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistsConnection {
    pub items: Vec<ArtistItem>,
    pub total_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumOfTrack {
    pub id: String,
    pub name: String,
    pub uri: String,
    pub cover_art: Option<CoverArt>,
    pub copyright: Option<Copyright>,
    pub courtesy_line: Option<String>,
    pub date: Option<ReleaseDate>,
    pub sharing_info: Option<SharingInfo>,
    pub tracks: Option<AlbumTrackSummaryConnection>,
    #[serde(rename = "type", default)]
    pub album_type: Option<String>,
}

impl AlbumOfTrack {
    pub fn resolved_id(&self) -> &str {
        if !self.id.is_empty() {
            &self.id
        } else {
            self.uri.rsplit(':').next().unwrap_or("")
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumTrackSummary {
    pub uri: String,
    pub track_number: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumTrackSummaryItem {
    pub track: Option<AlbumTrackSummary>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumTrackSummaryConnection {
    pub items: Vec<AlbumTrackSummaryItem>,
    pub total_count: Option<usize>,
}

/// Lightweight Track returned by `searchDesktop`, `searchTracks`, `LikedTracks`, and `ListeningStats`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub uri: String,
    pub album_of_track: Option<AlbumOfTrack>,
    pub artists: Option<ArtistsConnection>,
    pub content_rating: Option<ContentRating>,
    pub duration: Option<Duration>,
    pub track_media_type: Option<String>,
    pub playability: Option<Playability>,
}

impl Track {
    pub fn resolved_id(&self) -> &str {
        if !self.id.is_empty() {
            &self.id
        } else {
            self.uri.rsplit(':').next().unwrap_or("")
        }
    }

    pub fn artist_names(&self) -> Vec<String> {
        self.artists
            .as_ref()
            .map(|a| {
                a.items
                    .iter()
                    .map(|i| i.name().trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn duration_ms(&self) -> u64 {
        self.duration.as_ref().map_or(0, |d| d.total_milliseconds)
    }
}

/// Full Track lookup returned by `getTrack`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackDetails {
    pub id: String,
    pub name: String,
    pub uri: String,
    pub duration: Duration,
    pub playcount: Option<String>,
    pub album_of_track: Option<AlbumOfTrack>,
    pub content_rating: Option<ContentRating>,
    pub media_type: Option<String>,
    pub playability: Option<Playability>,
    pub saved: Option<bool>,
    pub sharing_info: Option<SharingInfo>,
    pub track_number: Option<u32>,
    pub first_artist: Option<ArtistsConnection>,
    pub other_artists: Option<ArtistsConnection>,
}

impl TrackDetails {
    pub fn resolved_id(&self) -> &str {
        if !self.id.is_empty() {
            &self.id
        } else {
            self.uri.rsplit(':').next().unwrap_or("")
        }
    }

    pub fn all_artists(&self) -> Vec<ArtistItem> {
        let mut out = Vec::new();
        if let Some(first) = &self.first_artist {
            out.extend(first.items.clone());
        }
        if let Some(other) = &self.other_artists {
            for item in &other.items {
                if !out.iter().any(|x| x.uri == item.uri && !item.uri.is_empty()) {
                    out.push(item.clone());
                }
            }
        }
        out
    }

    pub fn artist_names(&self) -> Vec<String> {
        self.all_artists()
            .into_iter()
            .map(|a| a.name().trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    }
}

/// Search Album hit.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Album {
    pub name: String,
    pub uri: String,
    pub artists: Option<ArtistsConnection>,
    pub cover_art: Option<CoverArt>,
    pub date: Option<ReleaseDate>,
    pub is_album_pre_release: Option<bool>,
    pub playability: Option<Playability>,
    #[serde(rename = "type", default)]
    pub album_type: Option<String>,
}

impl Album {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumArtist {
    pub uri: String,
    pub id: Option<String>,
    pub profile: Option<ArtistProfile>,
    pub sharing_info: Option<SharingInfo>,
}

impl AlbumArtist {
    pub fn name(&self) -> &str {
        self.profile
            .as_ref()
            .map(|p| p.name.as_str())
            .unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumArtistsConnection {
    pub items: Vec<AlbumArtist>,
    pub total_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumTrack {
    pub name: String,
    pub uri: String,
    pub artists: Option<ArtistsConnection>,
    pub content_rating: Option<ContentRating>,
    pub disc_number: Option<u32>,
    pub duration: Option<Duration>,
    pub media_type: Option<String>,
    pub playability: Option<Playability>,
    pub playcount: Option<String>,
    pub saved: Option<bool>,
    pub track_number: Option<u32>,
}

impl AlbumTrack {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumTrackWrapper {
    pub track: Option<AlbumTrack>,
    pub uid: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumTracksConnection {
    pub items: Vec<AlbumTrackWrapper>,
    pub total_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CountBox {
    pub total_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumDisc {
    pub number: u32,
    pub tracks: Option<CountBox>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumDiscsConnection {
    pub items: Vec<AlbumDisc>,
    pub total_count: Option<usize>,
}

/// Full Album lookup returned by `getAlbum` — exposes `label`, `copyright`, `artists`, `date`, `discs`, and `tracks_v2`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AlbumDetails {
    pub name: String,
    pub uri: String,
    pub date: Option<ReleaseDate>,
    pub artists: Option<AlbumArtistsConnection>,
    pub copyright: Option<Copyright>,
    pub courtesy_line: Option<String>,
    pub cover_art: Option<CoverArt>,
    pub discs: Option<AlbumDiscsConnection>,
    pub is_pre_release: Option<bool>,
    pub label: Option<String>,
    pub playability: Option<Playability>,
    pub saved: Option<bool>,
    pub sharing_info: Option<SharingInfo>,
    pub tracks_v2: Option<AlbumTracksConnection>,
    #[serde(rename = "type", default)]
    pub album_type: Option<String>,
}

impl AlbumDetails {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }

    pub fn tracks(&self) -> Vec<&AlbumTrack> {
        self.tracks_v2
            .as_ref()
            .map(|c| c.items.iter().filter_map(|i| i.track.as_ref()).collect())
            .unwrap_or_default()
    }

    pub fn total_tracks(&self) -> Option<usize> {
        self.tracks_v2
            .as_ref()
            .and_then(|c| c.total_count)
            .or_else(|| {
                let len = self.tracks().len();
                (len > 0).then_some(len)
            })
    }

    pub fn total_discs(&self) -> Option<usize> {
        self.discs
            .as_ref()
            .and_then(|d| d.total_count.or_else(|| (!d.items.is_empty()).then_some(d.items.len())))
    }

    pub fn artist_names(&self) -> Vec<String> {
        self.artists
            .as_ref()
            .map(|a| {
                a.items
                    .iter()
                    .map(|x| x.name().trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn copyright_text(&self) -> Option<String> {
        if let Some(c) = &self.copyright {
            if let Some(first) = c.items.iter().find(|i| !i.text.trim().is_empty()) {
                return Some(first.text.trim().to_string());
            }
        }
        self.courtesy_line
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
    }
}

/// Search Artist hit.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Artist {
    pub uri: String,
    pub profile: ArtistProfile,
    pub visuals: Option<ArtistVisuals>,
}

impl Artist {
    pub fn name(&self) -> &str {
        &self.profile.name
    }

    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistVisuals {
    pub avatar_image: Option<CoverArt>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistStats {
    pub followers: Option<u64>,
    pub monthly_listeners: Option<u64>,
    pub world_rank: Option<u32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistBiography {
    pub text: String,
    #[serde(rename = "type", default)]
    pub bio_type: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistProfileDetails {
    pub name: String,
    pub biography: Option<ArtistBiography>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistRelease {
    pub name: String,
    pub uri: String,
    pub id: Option<String>,
    #[serde(rename = "type", default)]
    pub release_type: Option<String>,
    pub date: Option<ReleaseDate>,
    pub cover_art: Option<CoverArt>,
    pub label: Option<String>,
    pub sharing_info: Option<SharingInfo>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistReleaseList {
    pub items: Vec<ArtistRelease>,
    pub total_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistReleaseGroup {
    pub releases: ArtistReleaseList,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistReleaseGroups {
    pub items: Vec<ArtistReleaseGroup>,
    pub total_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistTopTrack {
    pub name: String,
    pub uri: String,
    pub playcount: Option<String>,
    pub duration: Option<Duration>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistTopTrackItem {
    pub track: ArtistTopTrack,
    pub uid: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistTopTracks {
    pub items: Vec<ArtistTopTrackItem>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistDiscographyDetails {
    pub albums: Option<ArtistReleaseGroups>,
    pub singles: Option<ArtistReleaseGroups>,
    pub compilations: Option<ArtistReleaseGroups>,
    pub latest: Option<ArtistRelease>,
    pub popular_releases_albums: Option<ArtistReleaseList>,
    pub top_tracks: Option<ArtistTopTracks>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistRelatedArtist {
    pub uri: String,
    pub id: Option<String>,
    pub profile: ArtistProfileDetails,
}

impl ArtistRelatedArtist {
    pub fn name(&self) -> &str {
        &self.profile.name
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistRelatedArtists {
    pub items: Vec<ArtistRelatedArtist>,
    pub total_count: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistRelatedContent {
    pub related_artists: Option<ArtistRelatedArtists>,
}

/// Full artist overview returned by `queryArtistOverview`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ArtistDetails {
    pub id: String,
    pub uri: String,
    pub profile: ArtistProfileDetails,
    pub stats: Option<ArtistStats>,
    pub discography: Option<ArtistDiscographyDetails>,
    pub related_content: Option<ArtistRelatedContent>,
    pub visuals: Option<ArtistVisuals>,
    pub sharing_info: Option<SharingInfo>,
    pub saved: Option<bool>,
}

impl ArtistDetails {
    pub fn name(&self) -> &str {
        &self.profile.name
    }
}

/// Credit role group returned by `queryTrackCreditsGroupedModal`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct CreditGroup {
    pub name: String,
}

/// One credited contributor (composer, lyricist, remixer, producer, performer) on a track.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct Credit {
    pub name: String,
    pub role: Option<String>,
    pub uri: Option<String>,
    pub role_group: Option<CreditGroup>,
}

/// Full track credits envelope for one track URI.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrackCredits {
    pub uri: String,
    pub contributors: Vec<Credit>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaylistAttribute {
    pub key: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OwnerData {
    pub name: Option<String>,
    pub uri: Option<String>,
    pub username: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OwnerV2 {
    pub data: Option<OwnerData>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaylistImages {
    pub items: Vec<CoverArt>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Playlist {
    pub name: String,
    pub uri: String,
    pub attributes: Vec<PlaylistAttribute>,
    pub description: Option<String>,
    pub format: Option<String>,
    pub images: Option<PlaylistImages>,
    pub owner_v2: Option<OwnerV2>,
}

impl Playlist {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaylistDetails {
    pub name: String,
    pub uri: String,
    pub attributes: Vec<PlaylistAttribute>,
    pub description: Option<String>,
    pub format: Option<String>,
    pub images: Option<PlaylistImages>,
    pub owner_v2: Option<OwnerV2>,
    pub followers: Option<u64>,
    pub revision_id: Option<String>,
    pub content: Option<CountBox>,
}

impl PlaylistDetails {
    pub fn total_count(&self) -> Option<usize> {
        self.content.as_ref().and_then(|c| c.total_count)
    }

    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CamelotKey {
    pub value: Option<String>,
    pub color: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MusicalKey {
    pub key: Option<String>,
    pub mode: Option<String>,
    pub camelot_key: Option<CamelotKey>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaylistAudioAttributes {
    pub bpm: Option<f64>,
    pub key: Option<MusicalKey>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PlaylistTrack {
    pub name: String,
    pub uri: String,
    pub album_of_track: Option<AlbumOfTrack>,
    pub artists: Option<ArtistsConnection>,
    pub content_rating: Option<ContentRating>,
    pub media_type: Option<String>,
    pub playability: Option<Playability>,
    pub track_duration: Option<Duration>,
    pub playcount: Option<String>,
    pub playlist_audio_attributes: Option<PlaylistAudioAttributes>,
}

impl PlaylistTrack {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }

    pub fn bpm(&self) -> Option<f64> {
        self.playlist_audio_attributes.as_ref().and_then(|a| a.bpm)
    }

    pub fn camelot_key(&self) -> Option<&str> {
        self.playlist_audio_attributes
            .as_ref()
            .and_then(|a| a.key.as_ref())
            .and_then(|k| k.camelot_key.as_ref())
            .and_then(|c| c.value.as_deref())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PlaylistItem {
    Track(Box<PlaylistTrack>),
    Episode(Box<Episode>),
}

impl PlaylistItem {
    pub fn uri(&self) -> &str {
        match self {
            Self::Track(t) => &t.uri,
            Self::Episode(e) => &e.uri,
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub item: Option<PlaylistItem>,
    pub uid: Option<String>,
    pub added_at: Option<String>,
}

impl PlaylistEntry {
    pub fn uri(&self) -> Option<&str> {
        self.item.as_ref().map(PlaylistItem::uri)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Publisher {
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Podcast {
    pub name: String,
    pub uri: String,
    pub cover_art: Option<CoverArt>,
    pub media_type: Option<String>,
    pub publisher: Option<Publisher>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PodcastDetails {
    pub name: String,
    pub uri: String,
    pub description: Option<String>,
    pub cover_art: Option<CoverArt>,
    pub publisher: Option<Publisher>,
    pub media_type: Option<String>,
}

impl PodcastDetails {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EpisodePodcast {
    pub name: String,
    pub uri: String,
    pub cover_art: Option<CoverArt>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EpisodePodcastReference {
    pub data: Option<EpisodePodcast>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Episode {
    pub name: String,
    pub uri: String,
    pub description: Option<String>,
    pub duration: Option<Duration>,
    pub cover_art: Option<CoverArt>,
    pub release_date: Option<ReleaseDate>,
    pub podcast_v2: Option<EpisodePodcastReference>,
}

impl Episode {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PodcastEpisodeDetails {
    pub id: String,
    pub name: String,
    pub uri: String,
    #[serde(rename = "type", default)]
    pub episode_type: String,
    pub content_rating: Option<ContentRating>,
    pub cover_art: Option<CoverArt>,
    pub description: Option<String>,
    pub duration: Option<Duration>,
    pub html_description: Option<String>,
    pub media_types: Vec<String>,
    pub playability: Option<Playability>,
    pub podcast_v2: Option<EpisodePodcastReference>,
    pub release_date: Option<ReleaseDate>,
    pub sharing_info: Option<SharingInfo>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Author {
    pub name: String,
    pub uri: String,
}

impl Author {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Audiobook {
    pub name: String,
    pub uri: String,
    pub authors_v2: Vec<Author>,
    pub description: Option<String>,
    pub cover_art: Option<CoverArt>,
    pub audiobook_duration: Option<Duration>,
}

impl Audiobook {
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudiobookChapter {
    pub id: String,
    pub uri: String,
    pub name: String,
    pub description: Option<String>,
    pub duration: Option<Duration>,
    pub cover_art: Option<CoverArt>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Genre {
    pub name: String,
    pub uri: String,
    pub image: Option<CoverArt>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct User {
    pub display_name: String,
    pub uri: String,
    pub username: Option<String>,
    pub avatar: Option<CoverArt>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProfilePlaylist {
    pub name: String,
    pub uri: String,
    #[serde(alias = "followersCount")]
    pub followers_count: Option<i64>,
    #[serde(alias = "ownerName")]
    pub owner_name: Option<String>,
    #[serde(alias = "ownerUri")]
    pub owner_uri: Option<String>,
    #[serde(alias = "imageUrl")]
    pub image_url: Option<String>,
    #[serde(alias = "isFollowing")]
    pub is_following: Option<bool>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicProfile {
    pub name: String,
    pub uri: String,
    #[serde(alias = "imageUrl")]
    pub image_url: Option<String>,
    #[serde(alias = "followersCount")]
    pub followers_count: Option<i64>,
    #[serde(alias = "followingCount")]
    pub following_count: Option<i64>,
    #[serde(alias = "totalPublicPlaylistsCount")]
    pub total_public_playlists_count: Option<i64>,
    #[serde(alias = "publicPlaylists")]
    pub public_playlists: Vec<ProfilePlaylist>,
    #[serde(alias = "isVerified")]
    pub is_verified: Option<bool>,
    #[serde(alias = "isCurrentUser")]
    pub is_current_user: Option<bool>,
}

/// Authenticated user profile attributes returned by `profileAttributes`.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub account_id: String,
    pub name: String,
    pub uri: String,
    pub username: String,
    pub avatar: Option<String>,
    pub avatar_background_color: Option<i64>,
    pub social_handle: Option<String>,
}

/// Helper to construct a `Track` from arbitrary GraphQL/library track JSON payload.
pub fn track_from_value(data: &Value, fallback_uri: Option<&str>) -> Option<Track> {
    let mut obj = data.as_object()?.clone();
    let uri = fallback_uri
        .map(ToString::to_string)
        .or_else(|| obj.get("uri").and_then(Value::as_str).map(ToString::to_string))?;
    if !uri.starts_with("spotify:track:") {
        return None;
    }
    let id = uri.rsplit(':').next().unwrap_or("").to_string();
    obj.insert("uri".into(), Value::String(uri));
    obj.insert("id".into(), Value::String(id));
    if let Some(alb) = obj.get_mut("albumOfTrack").and_then(Value::as_object_mut) {
        if !alb.contains_key("id") {
            if let Some(auri) = alb.get("uri").and_then(Value::as_str) {
                alb.insert(
                    "id".into(),
                    Value::String(auri.rsplit(':').next().unwrap_or("").to_string()),
                );
            }
        }
    }
    serde_json::from_value(Value::Object(obj)).ok()
}
