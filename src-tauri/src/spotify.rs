use crate::{
    audio::Tags,
    matching::Candidate,
    providers::{Network, Settings},
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use spotapi_rust::{
    parse_spotify_resource, AuthSession, Catalogue, Id3LookupQuery, ResourceKind, ResponseCache,
    SpotifyId3Bundle,
};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Input contract passed from the locked Stage 2 Golden Anchor into the Stage 3 SpotAPI-Rust lookup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpotifyLookupRequest {
    /// Direct Spotify Track ID (22-char Base62) extracted from Shazam `spotify_uri`, if available.
    pub track_id: String,
    /// Normalized 12-char ISRC from Stage 1 / Stage 2, if available.
    pub isrc: String,
    /// Canonical cleaned song title from Stage 2 Golden Anchor.
    pub title: String,
    /// Canonical cleaned artist from Stage 2 Golden Anchor.
    pub artist: String,
    /// Audio file duration in milliseconds for strict duration verification.
    pub duration_ms: u64,
    /// Two-letter ISO 3166-1 alpha-2 market/country code (e.g. "HK", "US", "JP").
    pub country: String,
}

/// Structured trace recorded in `PivotTrace` so users and diagnostics can observe SpotAPI-Rust execution.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SpotifyTrace {
    /// One of: `"disabled"`, `"matched"`, `"no_match"`, `"error"`.
    pub status: String,
    /// Executed lookup strategy: `"track_id"`, `"isrc"`, `"track_artist"`, `"embed_fallback"`, or `""`.
    pub strategy: String,
    pub track_id: String,
    pub query: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub operations: Vec<String>,
    pub message: String,
}

/// Full structured ID3 metadata hydrated via `spotapi-rust` combo lookup
/// (`searchDesktop` → `getTrack` + `getAlbum` + `queryTrackCreditsGroupedModal` + optional `LyricsClient` / Embed fallback).
#[derive(Clone, Debug, Default)]
pub struct SpotifyTrackHit {
    pub track_id: String,
    pub isrc: String,
    pub label: String,
    pub copyright: String,
    pub composer: String,
    pub lyricist: String,
    pub remixer: String,
    pub genres: Vec<String>,
    pub cover_url: String,
    pub lyrics_lrc: Option<String>,
    pub lyrics_synced: bool,
    pub candidate: Candidate,
}

/// Shared lazily-initialized `spotapi-rust` session pool owned by `Network`.
/// Keeps one warmed WebPlayer TOTP + `client-token` + persisted-hash session across batch songs.
#[derive(Default)]
pub struct SpotApiPool {
    inner: Mutex<Option<(String, Catalogue)>>,
}

impl SpotApiPool {
    async fn get_or_init(
        &self,
        language: &str,
        proxy: Option<&str>,
        cookie: Option<&str>,
    ) -> spotapi_rust::Result<Catalogue> {
        let cookie_fingerprint = cookie
            .filter(|c| !c.trim().is_empty())
            .map(|c| {
                let d = Sha256::digest(c.trim().as_bytes());
                format!("{:02x}{:02x}{:02x}{:02x}", d[0], d[1], d[2], d[3])
            })
            .unwrap_or_default();
        let pool_key = format!(
            "{}|{}|{}",
            language,
            proxy.unwrap_or(""),
            cookie_fingerprint
        );

        let mut guard = self.inner.lock().await;
        if let Some((existing_key, cat)) = guard.as_ref() {
            if existing_key == &pool_key {
                return Ok(cat.clone());
            }
        }

        let cat = match cookie.map(str::trim).filter(|c| !c.is_empty()) {
            Some(c) => {
                let session = AuthSession::from_cookies(c, proxy, language).await?;
                Catalogue::from_session(session)
            }
            None => {
                let cache = Arc::new(ResponseCache::new(None, 1800.0, 256, 1_048_576)?);
                Catalogue::anonymous_cached(proxy, language, cache).await?
            }
        };

        *guard = Some((pool_key, cat.clone()));
        Ok(cat)
    }

    pub async fn reset(&self) {
        *self.inner.lock().await = None;
    }
}

/// Map ID3-Agent configured country code to Spotify `Accept-Language` locale.
pub fn country_to_spotify_language(country: &str) -> &'static str {
    match country.trim().to_ascii_uppercase().as_str() {
        "HK" => "zh-HK",
        "TW" => "zh-TW",
        "CN" | "SG" => "zh-CN",
        "JP" => "ja",
        _ => "en",
    }
}

/// Extracts a 22-character Base62 Spotify track ID from a `spotify:track:<id>` URI
/// or an `https://open.spotify.com/track/<id>` URL using `spotapi-rust`'s canonical parser.
pub fn extract_spotify_track_id(uri_or_url: &str) -> Option<String> {
    parse_spotify_resource(uri_or_url.trim(), Some(ResourceKind::Track))
        .ok()
        .filter(|r| (16..=32).contains(&r.id.len()))
        .map(|r| r.id)
}

/// Builds the ordered lookup strategy (`track_id` > `isrc` > `track + artist`) from a Golden Anchor.
pub fn plan_lookup(req: &SpotifyLookupRequest) -> (&'static str, String) {
    if !req.track_id.trim().is_empty() {
        return ("track_id", format!("spotify:track:{}", req.track_id.trim()));
    }
    if !req.isrc.trim().is_empty() {
        return ("isrc", format!("isrc:{}", req.isrc.trim()));
    }
    let title = req.title.trim();
    let artist = req.artist.trim();
    if !title.is_empty() && !artist.is_empty() {
        return ("track_artist", format!("track:{title} artist:{artist}"));
    }
    if !title.is_empty() {
        return ("track_artist", format!("track:{title}"));
    }
    ("", String::new())
}

/// Raw normalized payload fields from Spotify Track + Album + Credits responses.
#[derive(Clone, Debug, Default)]
pub struct SpotifyRawTrack {
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub album_id: String,
    pub album_type: String,
    pub track_num: String,
    pub disc_num: String,
    pub release_date: String,
    pub isrc: String,
    pub label: String,
    pub copyright: String,
    pub barcode: String,
    pub composer: String,
    pub lyricist: String,
    pub remixer: String,
    pub genres: Vec<String>,
    pub cover_url: String,
    pub duration_ms: u64,
    pub country: String,
    pub lyrics_lrc: Option<String>,
    pub lyrics_synced: bool,
    pub operations_used: Vec<String>,
}

fn normalize_album_type(raw: &str) -> String {
    match raw.trim().to_ascii_uppercase().as_str() {
        "ALBUM" => "Album".into(),
        "SINGLE" => "Single".into(),
        "EP" => "EP".into(),
        "COMPILATION" => "Compilation".into(),
        other => other.to_string(),
    }
}

/// Convert a `spotapi-rust` combo `SpotifyId3Bundle` into `SpotifyRawTrack`.
pub fn raw_from_bundle(bundle: SpotifyId3Bundle, country: &str) -> SpotifyRawTrack {
    SpotifyRawTrack {
        track_id: bundle.track_id,
        title: bundle.title,
        artist: bundle.artist,
        album: bundle.album,
        album_artist: bundle.album_artist,
        album_id: bundle.album_id,
        album_type: normalize_album_type(&bundle.album_type),
        track_num: bundle.track_tag,
        disc_num: bundle.disc_tag,
        release_date: if !bundle.release_date.is_empty() {
            bundle.release_date
        } else {
            bundle.year
        },
        isrc: bundle.isrc,
        label: bundle.label,
        copyright: bundle.copyright,
        barcode: String::new(),
        composer: bundle.composer,
        lyricist: bundle.lyricist,
        remixer: bundle.remixer,
        genres: Vec::new(),
        cover_url: bundle.cover_url,
        duration_ms: bundle.duration_ms,
        country: country.to_string(),
        lyrics_lrc: bundle.lyrics_lrc,
        lyrics_synced: bundle.lyrics_synced,
        operations_used: bundle.operations_used,
    }
}

/// Converts a resolved Spotify Track + Album + Credits payload into a unified `SpotifyTrackHit`
/// compatible with Stage 3 (L3 weighted release distance, L4 cover/lyrics, L5 `WeightedPool`).
pub fn build_track_hit(raw: SpotifyRawTrack) -> SpotifyTrackHit {
    let primary_genre = raw.genres.first().cloned().unwrap_or_default();
    let compilation = if raw.album_type.eq_ignore_ascii_case("Compilation") {
        "1".to_string()
    } else {
        String::new()
    };
    let ops_summary = if raw.operations_used.is_empty() {
        String::new()
    } else {
        format!(" [{}]", raw.operations_used.join("+"))
    };
    let candidate = Candidate {
        source: "Spotify".into(),
        url: format!("https://open.spotify.com/track/{}", raw.track_id),
        ms: raw.duration_ms,
        album_id: raw.album_id,
        recording: format!("spotify:{}", raw.track_id),
        artwork_url: raw.cover_url.clone(),
        acoustic: !raw.isrc.is_empty(),
        rank: 162,
        reason: if !raw.isrc.is_empty() {
            format!("SpotAPI-Rust 组合查库命中（ISRC {}）{ops_summary}", raw.isrc)
        } else {
            format!("SpotAPI-Rust 黄金锚点组合查库命中{ops_summary}")
        },
        tags: Tags {
            title: raw.title,
            artist: raw.artist,
            album: raw.album,
            album_artist: raw.album_artist,
            track: raw.track_num,
            disc: raw.disc_num,
            date: raw.release_date,
            genre: primary_genre,
            isrc: raw.isrc.clone(),
            publisher: raw.label.clone(),
            copyright: raw.copyright.clone(),
            barcode: raw.barcode,
            release_country: raw.country,
            release_type: raw.album_type,
            compilation,
            composer: raw.composer.clone(),
            lyricist: raw.lyricist.clone(),
            remixer: raw.remixer.clone(),
            media_format: "Digital Media".into(),
            ..Default::default()
        },
    };
    SpotifyTrackHit {
        track_id: raw.track_id,
        isrc: raw.isrc,
        label: raw.label,
        copyright: raw.copyright,
        composer: raw.composer,
        lyricist: raw.lyricist,
        remixer: raw.remixer,
        genres: raw.genres,
        cover_url: raw.cover_url,
        lyrics_lrc: raw.lyrics_lrc,
        lyrics_synced: raw.lyrics_synced,
        candidate,
    }
}

/// Stage 3 (L2) live Spotify combo lookup powered by `spotapi-rust` (zero Spotify API key required).
///
/// Uses a shared warmed WebPlayer TOTP + `client-token` + Pathfinder GraphQL v2 session to resolve
/// Track (`track_id` → `isrc` → `title+artist`), then concurrently hydrates Track Details, Album
/// Details (`label`, `copyright`, `album_artist`, `track_number/total_tracks`, `disc_number`,
/// `release_date`, 640px cover), and Track Credits (`composer`, `lyricist`, `remixer`, `producer`),
/// with automatic public Embed fallback.
pub async fn query_spotify_pivot(
    net: &Network,
    _client: &Client,
    cfg: &Settings,
    req: &SpotifyLookupRequest,
) -> (SpotifyTrace, Option<SpotifyTrackHit>) {
    if !cfg.spotify {
        return (
            SpotifyTrace {
                status: "disabled".into(),
                message: "SpotAPI-Rust 通道已关闭".into(),
                ..Default::default()
            },
            None,
        );
    }

    let (planned_strategy, planned_query) = plan_lookup(req);
    if planned_strategy.is_empty() {
        return (
            SpotifyTrace {
                status: "no_match".into(),
                message: "缺少可用锚点（无 Track ID / ISRC / 曲名），跳过 SpotAPI-Rust 查库".into(),
                ..Default::default()
            },
            None,
        );
    }

    net.spotify.wait(350).await;

    let language = country_to_spotify_language(&cfg.country);
    let proxy = cfg.effective_spotify_proxy();
    let cookie = cfg.spotify_cookie();
    let proxy_opt = (!proxy.is_empty()).then_some(proxy.as_str());
    let cookie_opt = (!cookie.is_empty()).then_some(cookie.as_str());

    let catalogue = match net.spotapi.get_or_init(language, proxy_opt, cookie_opt).await {
        Ok(cat) => cat,
        Err(err) => {
            return (
                SpotifyTrace {
                    status: "error".into(),
                    strategy: planned_strategy.into(),
                    track_id: req.track_id.clone(),
                    query: planned_query,
                    operations: Vec::new(),
                    message: format!("SpotAPI-Rust 会话初始化失败：{err}"),
                },
                None,
            );
        }
    };

    let lookup_query = Id3LookupQuery {
        track_id: req.track_id.clone(),
        isrc: req.isrc.clone(),
        title: req.title.clone(),
        artist: req.artist.clone(),
        duration_ms: req.duration_ms,
        fetch_lyrics: cfg.fetch_lyrics && cookie_opt.is_some(),
    };

    match catalogue.fetch_id3_combo(&lookup_query).await {
        Ok(Some(bundle)) => {
            let strategy = bundle.strategy.clone();
            let query_used = bundle.query_used.clone();
            let ops = bundle.operations_used.clone();
            let mut extras = Vec::new();
            if !bundle.album.is_empty() {
                extras.push(format!("专辑「{}」", bundle.album));
            }
            if !bundle.label.is_empty() {
                extras.push(format!("厂牌 {}", bundle.label));
            }
            if !bundle.composer.is_empty() {
                extras.push(format!("作曲 {}", bundle.composer));
            }
            if !bundle.lyricist.is_empty() {
                extras.push(format!("作词 {}", bundle.lyricist));
            }
            if !bundle.remixer.is_empty() {
                extras.push(format!("混音 {}", bundle.remixer));
            }
            let detail_suffix = if extras.is_empty() {
                String::new()
            } else {
                format!(" · {}", extras.join(" · "))
            };
            let msg = format!(
                "SpotAPI-Rust 命中 {} - {}（策略 {strategy} · {}）{detail_suffix}",
                bundle.title,
                bundle.artist,
                ops.join(" + ")
            );
            let track_id = bundle.track_id.clone();
            let raw = raw_from_bundle(bundle, &cfg.country);
            let hit = build_track_hit(raw);
            (
                SpotifyTrace {
                    status: "matched".into(),
                    strategy,
                    track_id,
                    query: query_used,
                    operations: ops,
                    message: msg,
                },
                Some(hit),
            )
        }
        Ok(None) => (
            SpotifyTrace {
                status: "no_match".into(),
                strategy: planned_strategy.into(),
                track_id: req.track_id.clone(),
                query: planned_query,
                operations: vec!["searchDesktop".into()],
                message: "SpotAPI-Rust 未找到时长与曲名匹配的曲目".into(),
            },
            None,
        ),
        Err(err) => {
            // Reset pooled session on auth/transport failure so next track gets a fresh handshake
            if matches!(err.status_code(), Some(401 | 403)) {
                net.spotapi.reset().await;
            }
            (
                SpotifyTrace {
                    status: "error".into(),
                    strategy: planned_strategy.into(),
                    track_id: req.track_id.clone(),
                    query: planned_query,
                    operations: Vec::new(),
                    message: format!("SpotAPI-Rust 查库异常：{err}"),
                },
                None,
            )
        }
    }
}
