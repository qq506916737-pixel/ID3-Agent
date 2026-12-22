//! Normalization and validation of Spotify resource URLs, URIs, IDs, and image references.

use crate::errors::{Result, SpotApiError};
use serde::{Deserialize, Serialize};
use std::fmt;
use url::Url;

/// Canonical Spotify entity kinds supported across catalogue, embed, and authenticated APIs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ResourceKind {
    Track,
    Album,
    Artist,
    Playlist,
    Show,
    Episode,
    User,
    Audiobook,
    Chapter,
}

impl ResourceKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Artist => "artist",
            Self::Playlist => "playlist",
            Self::Show => "show",
            Self::Episode => "episode",
            Self::User => "user",
            Self::Audiobook => "audiobook",
            Self::Chapter => "chapter",
        }
    }

    pub fn parse_alias(value: &str) -> Result<Self> {
        let key = value.trim().to_ascii_lowercase();
        match key.as_str() {
            "track" | "tracks" | "song" | "songs" => Ok(Self::Track),
            "album" | "albums" => Ok(Self::Album),
            "artist" | "artists" => Ok(Self::Artist),
            "playlist" | "playlists" => Ok(Self::Playlist),
            "show" | "shows" | "podcast" | "podcasts" => Ok(Self::Show),
            "episode" | "episodes" => Ok(Self::Episode),
            "user" | "users" | "profile" | "profiles" => Ok(Self::User),
            "audiobook" | "audiobooks" => Ok(Self::Audiobook),
            "chapter" | "chapters" => Ok(Self::Chapter),
            _ => Err(SpotApiError::invalid(format!(
                "Unsupported Spotify resource kind: {value}"
            ))),
        }
    }

    pub const fn supports_public_embed(self) -> bool {
        matches!(
            self,
            Self::Track | Self::Album | Self::Artist | Self::Playlist | Self::Show | Self::Episode
        )
    }
}

impl fmt::Display for ResourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Normalized Spotify resource carrying canonical `kind`, `id`, `uri`, and `url`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpotifyResource {
    pub kind: ResourceKind,
    pub id: String,
    pub uri: String,
    pub url: String,
}

impl SpotifyResource {
    pub fn new(kind: ResourceKind, id: impl Into<String>) -> Self {
        let id = id.into();
        let kind_str = kind.as_str();
        let uri = format!("spotify:{kind_str}:{id}");
        let url = format!("https://open.spotify.com/{kind_str}/{id}");
        Self { kind, id, uri, url }
    }
}

fn validate_id(kind: ResourceKind, id: &str) -> Result<()> {
    if id.is_empty() || id.len() > 128 {
        return Err(SpotApiError::invalid(format!(
            "Invalid Spotify {kind} ID length"
        )));
    }
    let ok = match kind {
        ResourceKind::User => id.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')
        }),
        _ => id.bytes().all(|b| b.is_ascii_alphanumeric()),
    };
    if !ok {
        return Err(SpotApiError::invalid(format!(
            "Invalid characters in Spotify {kind} ID: {id}"
        )));
    }
    Ok(())
}

/// Parse a Spotify share URL, canonical URI (`spotify:track:...`), or bare ID (with `expected_kind`).
pub fn parse_spotify_resource(
    value: &str,
    expected_kind: Option<ResourceKind>,
) -> Result<SpotifyResource> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(SpotApiError::invalid("Spotify resource must not be empty"));
    }

    let (kind, id) = if let Some(rest) = trimmed.strip_prefix("spotify:") {
        let mut parts: Vec<&str> = rest.split(':').collect();
        // Legacy format: spotify:user:<owner>:playlist:<id>
        if parts.len() == 4 && parts[0] == "user" && parts[2] == "playlist" {
            parts = vec!["playlist", parts[3]];
        }
        if parts.len() != 2 {
            return Err(SpotApiError::invalid(format!(
                "Invalid Spotify URI: {trimmed}"
            )));
        }
        let kind = ResourceKind::parse_alias(parts[0])?;
        (kind, parts[1].to_string())
    } else if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        let parsed = Url::parse(trimmed)
            .map_err(|e| SpotApiError::invalid(format!("Invalid Spotify URL: {e}")))?;
        let host = parsed
            .host_str()
            .unwrap_or("")
            .to_ascii_lowercase();
        let host = host.trim_end_matches('.');
        if !matches!(host, "open.spotify.com" | "play.spotify.com" | "spotify.com") {
            return Err(SpotApiError::invalid(format!(
                "Unsupported Spotify host: {host}"
            )));
        }
        let mut segs: Vec<&str> = parsed
            .path_segments()
            .map(|it| it.filter(|s| !s.is_empty()).collect())
            .unwrap_or_default();
        // Strip optional `/embed`, `/embed-podcast`, `/intl-xx` prefixes
        while let Some(first) = segs.first().copied() {
            if first == "embed"
                || first == "embed-podcast"
                || first.starts_with("intl-")
            {
                segs.remove(0);
            } else {
                break;
            }
        }
        // Legacy `/user/<owner>/playlist/<id>`
        if segs.len() >= 4 && segs[0] == "user" && segs[2] == "playlist" {
            segs = vec!["playlist", segs[3]];
        }
        if segs.len() < 2 {
            return Err(SpotApiError::invalid(format!(
                "Spotify URL is missing resource path: {trimmed}"
            )));
        }
        let kind = ResourceKind::parse_alias(segs[0])?;
        (kind, segs[1].to_string())
    } else {
        let Some(kind) = expected_kind else {
            return Err(SpotApiError::invalid(format!(
                "Bare Spotify ID requires an explicit resource kind: {trimmed}"
            )));
        };
        if trimmed.contains(':') || trimmed.contains('/') || trimmed.contains('?') {
            return Err(SpotApiError::invalid(format!(
                "Invalid bare Spotify ID: {trimmed}"
            )));
        }
        (kind, trimmed.to_string())
    };

    if let Some(expected) = expected_kind {
        if kind != expected {
            return Err(SpotApiError::invalid(format!(
                "Expected Spotify {expected} resource, got {kind}"
            )));
        }
    }

    validate_id(kind, &id)?;
    Ok(SpotifyResource::new(kind, id))
}

/// Normalize a `spotify:image:<hex>` URI or Spotify CDN image URL (`i.scdn.co/image/<hex>`)
/// into the canonical `spotify:image:<id>` URI expected by `fetchExtractedColors`.
pub fn parse_spotify_image(value: &str) -> Result<String> {
    let trimmed = value.trim();
    if let Some(rest) = trimmed.strip_prefix("spotify:image:") {
        if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Ok(format!("spotify:image:{rest}"));
        }
        return Err(SpotApiError::invalid("Invalid spotify:image URI"));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|_| SpotApiError::invalid("Provide a spotify:image URI or Spotify image URL"))?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let is_cdn = host == "scdn.co"
        || host.ends_with(".scdn.co")
        || host == "spotifycdn.com"
        || host.ends_with(".spotifycdn.com");
    if parsed.scheme() != "https" || !is_cdn {
        return Err(SpotApiError::invalid(
            "Image URL must be an HTTPS Spotify CDN image URL",
        ));
    }
    let segs: Vec<&str> = parsed
        .path_segments()
        .map(|it| it.filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    if segs.len() >= 2 && segs[0] == "image" && segs[1].bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Ok(format!("spotify:image:{}", segs[1]));
    }
    Err(SpotApiError::invalid(
        "Could not extract Spotify image ID from URL",
    ))
}
