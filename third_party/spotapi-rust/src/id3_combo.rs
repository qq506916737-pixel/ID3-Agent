//! High-level Spotify ID3 Combo Aggregation API built on top of `Catalogue` + `Embed` + `LyricsClient`.
//!
//! Combines `searchDesktop` -> `getTrack` + `getAlbum` + `queryTrackCreditsGroupedModal`
//! (+ optional `LyricsClient` / zero-auth `Embed` fallback) into one normalized ID3 metadata bundle.

use crate::catalogue::Catalogue;
use crate::embeds::get_embed_with_client;
use crate::errors::{Result, SpotApiError};
use crate::lyrics::LyricsClient;
use crate::models::catalogue::{AlbumDetails, Credit, Track, TrackCredits, TrackDetails};
use crate::operations::{SearchKind, SearchOptions};
use crate::resources::{parse_spotify_resource, ResourceKind};
use serde::{Deserialize, Serialize};

/// Input query for Spotify ID3 combo resolution.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Id3LookupQuery {
    /// Direct Spotify Track ID, URI, or share URL (highest priority when available).
    pub track_id: String,
    /// Normalized 12-char ISRC (second priority).
    pub isrc: String,
    /// Canonical song title (third priority / verification anchor).
    pub title: String,
    /// Canonical artist name (third priority / verification anchor).
    pub artist: String,
    /// Known audio duration in milliseconds (0 disables duration scoring/filtering).
    pub duration_ms: u64,
    /// Attempt to fetch synced lyrics when authenticated with `sp_dc` user cookie.
    pub fetch_lyrics: bool,
}

/// Complete structured ID3 metadata bundle aggregated across Spotify Track + Album + Credits + Lyrics.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SpotifyId3Bundle {
    pub track_id: String,
    pub track_uri: String,
    pub track_url: String,
    pub album_id: String,
    pub artist_id: String,
    pub strategy: String,
    pub query_used: String,

    // Core ID3 fields
    pub title: String,
    pub artist: String,
    pub artists: Vec<String>,
    pub album: String,
    pub album_artist: String,
    pub album_artists: Vec<String>,
    pub album_type: String,

    // Numbering & Release
    pub track_number: Option<u32>,
    pub total_tracks: Option<u32>,
    pub track_tag: String,
    pub disc_number: Option<u32>,
    pub total_discs: Option<u32>,
    pub disc_tag: String,
    pub release_date: String,
    pub year: String,
    pub label: String,
    pub copyright: String,
    pub isrc: String,

    // Credits (from `queryTrackCreditsGroupedModal`)
    pub composers: Vec<String>,
    pub composer: String,
    pub lyricists: Vec<String>,
    pub lyricist: String,
    pub remixers: Vec<String>,
    pub remixer: String,
    pub producers: Vec<String>,
    pub producer: String,
    pub performers: Vec<String>,

    // Audio / Media / Lyrics
    pub duration_ms: u64,
    pub playcount: Option<String>,
    pub explicit: bool,
    pub cover_url: String,
    pub preview_url: Option<String>,
    pub lyrics_lrc: Option<String>,
    pub lyrics_synced: bool,

    // Diagnostics
    pub operations_used: Vec<String>,
    pub warnings: Vec<String>,
}

/// Partition Spotify track credits into standard ID3 credit buckets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClassifiedCredits {
    pub composers: Vec<String>,
    pub lyricists: Vec<String>,
    pub remixers: Vec<String>,
    pub producers: Vec<String>,
    pub performers: Vec<String>,
}

fn push_unique(vec: &mut Vec<String>, raw: &str) {
    let clean = raw.trim();
    if clean.is_empty() {
        return;
    }
    let key = clean.to_ascii_lowercase();
    if !vec.iter().any(|x| x.to_ascii_lowercase() == key) {
        vec.push(clean.to_string());
    }
}

/// Classify raw Spotify `TrackCredits` contributors into Composer / Lyricist / Remixer / Producer / Performer.
pub fn classify_credits(credits: &TrackCredits) -> ClassifiedCredits {
    let mut out = ClassifiedCredits::default();
    for c in &credits.contributors {
        classify_single_credit(c, &mut out);
    }
    out
}

fn classify_single_credit(c: &Credit, out: &mut ClassifiedCredits) {
    let name = c.name.trim();
    if name.is_empty() {
        return;
    }
    let role = c
        .role
        .as_deref()
        .unwrap_or("")
        .to_ascii_lowercase();
    let group = c
        .role_group
        .as_ref()
        .map(|g| g.name.to_ascii_lowercase())
        .unwrap_or_default();

    let mut matched_specific = false;
    if role.contains("remix") || role.contains("混音") {
        push_unique(&mut out.remixers, name);
        matched_specific = true;
    }
    if role.contains("lyric") || role.contains("words") || role.contains("作词") || role.contains("作詞") {
        push_unique(&mut out.lyricists, name);
        matched_specific = true;
    }
    if role.contains("compos")
        || role.contains("songwriter")
        || role.contains("writer")
        || role.contains("written")
        || role.contains("music by")
        || role.contains("作曲")
    {
        push_unique(&mut out.composers, name);
        matched_specific = true;
    }
    if role.contains("produc")
        || role.contains("制作")
        || role.contains("製作")
        || role.contains("監製")
        || role.contains("监制")
    {
        push_unique(&mut out.producers, name);
        matched_specific = true;
    }

    // Only fall back to broad `role_group` when `role` did not specify a concrete discipline.
    if !matched_specific {
        if group.contains("remix") || group.contains("混音") {
            push_unique(&mut out.remixers, name);
            matched_specific = true;
        }
        if group.contains("lyric") || group.contains("作词") || group.contains("作詞") {
            push_unique(&mut out.lyricists, name);
            matched_specific = true;
        }
        if group.contains("compos")
            || group.contains("written")
            || group.contains("writer")
            || group.contains("作曲")
        {
            push_unique(&mut out.composers, name);
            matched_specific = true;
        }
        if group.contains("produc")
            || group.contains("制作")
            || group.contains("製作")
            || group.contains("監製")
        {
            push_unique(&mut out.producers, name);
            matched_specific = true;
        }
    }

    if !matched_specific
        || role.contains("perform")
        || role.contains("vocal")
        || role.contains("artist")
        || group.contains("perform")
    {
        push_unique(&mut out.performers, name);
    }
}

fn norm_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_space = true;
    for ch in s.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

fn strip_parens(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth = 0usize;
    for ch in s.chars() {
        match ch {
            '(' | '[' | '（' | '【' => depth += 1,
            ')' | ']' | '）' | '】' => depth = depth.saturating_sub(1),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

fn token_similarity(a: &str, b: &str) -> f64 {
    let na = norm_text(a);
    let nb = norm_text(b);
    if na.is_empty() || nb.is_empty() {
        return 0.0;
    }
    if na == nb {
        return 1.0;
    }
    if na.contains(&nb) || nb.contains(&na) {
        let shorter = na.chars().count().min(nb.chars().count()) as f64;
        let longer = na.chars().count().max(nb.chars().count()) as f64;
        return (0.72 + 0.25 * (shorter / longer)).min(0.97);
    }
    // Character bigram Dice similarity (works cleanly for both CJK and Latin scripts)
    let bigrams = |s: &str| -> Vec<(char, char)> {
        let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace()).collect();
        if chars.len() < 2 {
            return chars.into_iter().map(|c| (c, '\0')).collect();
        }
        chars.windows(2).map(|w| (w[0], w[1])).collect()
    };
    let ba = bigrams(&na);
    let bb = bigrams(&nb);
    if ba.is_empty() || bb.is_empty() {
        return 0.0;
    }
    let mut bb_rem = bb.clone();
    let mut overlap = 0usize;
    for g in &ba {
        if let Some(pos) = bb_rem.iter().position(|x| x == g) {
            overlap += 1;
            bb_rem.swap_remove(pos);
        }
    }
    (2.0 * overlap as f64) / ((ba.len() + bb.len()) as f64)
}

fn version_penalty(query_title: &str, cand_title: &str) -> f64 {
    let ql = query_title.to_ascii_lowercase();
    let cl = cand_title.to_ascii_lowercase();
    let markers = [
        "live",
        "remix",
        "karaoke",
        "instrumental",
        "acoustic",
        "sped up",
        "slowed",
        "demo",
        "cover",
        "tribute",
        "伴奏",
        "现场",
        "現場",
    ];
    let mut penalty = 0.0;
    for m in markers {
        let q_has = ql.contains(m);
        let c_has = cl.contains(m);
        if c_has && !q_has {
            penalty += 0.35;
        } else if q_has && !c_has {
            penalty += 0.22;
        }
    }
    penalty
}

/// Score a search `Track` candidate against the requested `(title, artist, duration_ms)`.
/// Returns `None` when the candidate violates duration or title safety bounds.
pub fn score_search_track(
    cand: &Track,
    want_title: &str,
    want_artist: &str,
    want_duration_ms: u64,
) -> Option<f64> {
    if cand.resolved_id().is_empty() || cand.name.trim().is_empty() {
        return None;
    }

    let cand_dur = cand.duration_ms();
    let dur_score = if want_duration_ms >= 45_000 && cand_dur > 0 {
        let diff = cand_dur.abs_diff(want_duration_ms);
        if diff > 10_000 {
            return None;
        }
        if diff <= 1_500 {
            1.0
        } else if diff <= 3_500 {
            0.85
        } else if diff <= 6_000 {
            0.60
        } else {
            0.35
        }
    } else {
        0.70
    };

    let t_full = token_similarity(want_title, &cand.name);
    let t_base = token_similarity(&strip_parens(want_title), &strip_parens(&cand.name));
    let title_score = t_full.max(t_base * 0.96);
    if !want_title.trim().is_empty() && title_score < 0.35 {
        return None;
    }

    let cand_artists = cand.artist_names();
    let artist_score = if want_artist.trim().is_empty() {
        0.75
    } else if cand_artists.is_empty() {
        0.20
    } else {
        let joined = cand_artists.join(" ");
        let best_single = cand_artists
            .iter()
            .map(|a| token_similarity(want_artist, a))
            .fold(0.0f64, f64::max);
        best_single.max(token_similarity(want_artist, &joined))
    };

    let penalty = version_penalty(want_title, &cand.name);
    let total = title_score * 0.48 + artist_score * 0.30 + dur_score * 0.22 - penalty;
    Some(total)
}

impl Catalogue {
    /// Execute the complete Spotify ID3 Combo Lookup:
    /// 1. Resolve Track identity (`track_id` > `isrc` search > `title + artist` scored search)
    /// 2. Concurrently hydrate `getTrack` + `getAlbum` + `queryTrackCreditsGroupedModal` (+ optional `LyricsClient`)
    /// 3. Gracefully fall back to public `/embed/track/{id}` if Pathfinder track lookup fails.
    pub async fn fetch_id3_combo(&self, query: &Id3LookupQuery) -> Result<Option<SpotifyId3Bundle>> {
        let mut operations_used: Vec<String> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();

        let mut strategy = String::new();
        let mut query_used = String::new();
        let mut resolved_track_id = String::new();
        let mut search_hit: Option<Track> = None;

        // 1. Direct Track ID path
        if !query.track_id.trim().is_empty() {
            if let Ok(res) = parse_spotify_resource(query.track_id.trim(), Some(ResourceKind::Track))
            {
                resolved_track_id = res.id;
                strategy = "track_id".into();
                query_used = res.uri;
            }
        }

        // 2. ISRC search path
        if resolved_track_id.is_empty() && !query.isrc.trim().is_empty() {
            let isrc_q = format!("isrc:{}", query.isrc.trim());
            match self
                .search(
                    &isrc_q,
                    Some(&[SearchKind::Track]),
                    Some(SearchOptions::with_limit(8)),
                )
                .await
            {
                Ok(res) => {
                    operations_used.push("searchDesktop(isrc)".into());
                    let best = res
                        .tracks
                        .into_iter()
                        .filter_map(|t| {
                            let s = if query.title.trim().is_empty() {
                                Some(1.0)
                            } else {
                                score_search_track(
                                    &t,
                                    &query.title,
                                    &query.artist,
                                    query.duration_ms,
                                )
                            }?;
                            Some((s, t))
                        })
                        .max_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, t)| t);

                    if let Some(hit) = best {
                        resolved_track_id = hit.resolved_id().to_string();
                        strategy = "isrc".into();
                        query_used = isrc_q;
                        search_hit = Some(hit);
                    }
                }
                Err(err) => {
                    warnings.push(format!("ISRC search failed: {err}"));
                }
            }
        }

        // 3. Title + Artist scored search path
        if resolved_track_id.is_empty() && !query.title.trim().is_empty() {
            let clean_title = query.title.trim();
            let clean_artist = query.artist.trim();
            let search_term = if !clean_artist.is_empty() {
                format!("{clean_title} {clean_artist}")
            } else {
                clean_title.to_string()
            };

            match self
                .search(
                    &search_term,
                    Some(&[SearchKind::Track]),
                    Some(SearchOptions::with_limit(10)),
                )
                .await
            {
                Ok(res) => {
                    operations_used.push("searchDesktop(track_artist)".into());
                    let best = res
                        .tracks
                        .into_iter()
                        .enumerate()
                        .filter_map(|(idx, t)| {
                            let base = score_search_track(
                                &t,
                                clean_title,
                                clean_artist,
                                query.duration_ms,
                            )?;
                            // Slight tie-breaker favoring Spotify's top-ranked canonical album edition
                            // over later single/compilation duplicates.
                            let rank_bonus = (10usize.saturating_sub(idx) as f64) * 0.004;
                            let album_bonus = t
                                .album_of_track
                                .as_ref()
                                .map(|a| {
                                    let alb = norm_text(&a.name);
                                    let trk = norm_text(&t.name);
                                    if !alb.is_empty() && alb != trk {
                                        0.025
                                    } else {
                                        0.0
                                    }
                                })
                                .unwrap_or(0.0);
                            let total = base + rank_bonus + album_bonus;
                            (base >= 0.42).then_some((total, t))
                        })
                        .max_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, t)| t);

                    if let Some(hit) = best {
                        resolved_track_id = hit.resolved_id().to_string();
                        strategy = "track_artist".into();
                        query_used = search_term;
                        search_hit = Some(hit);
                    }
                }
                Err(err) => {
                    return Err(err);
                }
            }
        }

        if resolved_track_id.is_empty() {
            return Ok(None);
        }

        let track_uri = format!("spotify:track:{resolved_track_id}");
        let prelim_album_id = search_hit
            .as_ref()
            .and_then(|t| t.album_of_track.as_ref())
            .map(|a| a.resolved_id().to_string())
            .filter(|s| !s.is_empty());

        // 4. Concurrently fetch getTrack + getTrackCredits + (optional) getAlbum + (optional) Lyrics
        let track_fut = self.get_track(&track_uri);
        let credits_fut = self.get_track_credits(&track_uri);
        let album_prelim_fut = async {
            if let Some(aid) = &prelim_album_id {
                Some(self.get_album(&format!("spotify:album:{aid}")).await)
            } else {
                None
            }
        };
        let lyrics_fut = async {
            if query.fetch_lyrics && self.queries().session().is_authenticated_user() {
                Some(
                    LyricsClient::new(self.queries().session().clone())
                        .get(&track_uri, None)
                        .await,
                )
            } else {
                None
            }
        };

        let (track_res, credits_res, prelim_album_res, lyrics_res) =
            tokio::join!(track_fut, credits_fut, album_prelim_fut, lyrics_fut);

        let track_details: Option<TrackDetails> = match track_res {
            Ok(td) => {
                operations_used.push("getTrack".into());
                Some(td)
            }
            Err(err) => {
                warnings.push(format!("getTrack failed: {err}"));
                None
            }
        };

        let credits: Option<TrackCredits> = match credits_res {
            Ok(cr) => {
                operations_used.push("queryTrackCreditsGroupedModal".into());
                Some(cr)
            }
            Err(err) => {
                warnings.push(format!("getTrackCredits unavailable: {err}"));
                None
            }
        };

        // Resolve AlbumDetails (either already fetched in parallel or via track_details.album_of_track)
        let mut album_details: Option<AlbumDetails> = match prelim_album_res {
            Some(Ok(ad)) => {
                operations_used.push("getAlbum".into());
                Some(ad)
            }
            Some(Err(err)) => {
                warnings.push(format!("getAlbum failed: {err}"));
                None
            }
            None => None,
        };

        if album_details.is_none() {
            if let Some(aid) = track_details
                .as_ref()
                .and_then(|td| td.album_of_track.as_ref())
                .map(|a| a.resolved_id().to_string())
                .filter(|s| !s.is_empty())
            {
                match self.get_album(&format!("spotify:album:{aid}")).await {
                    Ok(ad) => {
                        operations_used.push("getAlbum".into());
                        album_details = Some(ad);
                    }
                    Err(err) => warnings.push(format!("getAlbum failed: {err}")),
                }
            }
        }

        // Embed zero-auth fallback if both `getTrack` and `search_hit` failed to provide core details
        let mut embed_fallback = None;
        if track_details.is_none() && search_hit.is_none() {
            match get_embed_with_client(
                self.queries().client(),
                &track_uri,
                Some(ResourceKind::Track),
                None,
            )
            .await
            {
                Ok(em) => {
                    operations_used.push("embedFallback".into());
                    strategy = "embed_fallback".into();
                    embed_fallback = Some(em);
                }
                Err(err) => {
                    return Err(SpotApiError::base(format!(
                        "Spotify lookup failed on both Pathfinder and Embed fallback: {err}"
                    )));
                }
            }
        }

        // 5. Merge all harvested fields into one cohesive SpotifyId3Bundle
        let mut bundle = SpotifyId3Bundle {
            track_id: resolved_track_id.clone(),
            track_uri: track_uri.clone(),
            track_url: format!("https://open.spotify.com/track/{resolved_track_id}"),
            strategy,
            query_used,
            isrc: query.isrc.trim().to_ascii_uppercase(),
            operations_used,
            warnings,
            ..Default::default()
        };

        // Title, Artists, Duration, Playcount, Explicit
        if let Some(td) = &track_details {
            bundle.title = td.name.trim().to_string();
            bundle.artists = td.artist_names();
            bundle.artist = bundle.artists.join(" / ");
            bundle.artist_id = td
                .all_artists()
                .first()
                .map(|a| a.resolved_id().to_string())
                .unwrap_or_default();
            bundle.duration_ms = td.duration.total_milliseconds;
            bundle.playcount = td.playcount.clone();
            bundle.explicit = td
                .content_rating
                .as_ref()
                .and_then(|r| r.label.as_deref())
                .is_some_and(|l| l.eq_ignore_ascii_case("EXPLICIT"));
            bundle.track_number = td.track_number;

            if let Some(alb) = &td.album_of_track {
                bundle.album_id = alb.resolved_id().to_string();
                bundle.album = alb.name.trim().to_string();
                if let Some(t) = &alb.album_type {
                    bundle.album_type = t.clone();
                }
                if let Some(d) = &alb.date {
                    let norm = d.normalized();
                    if !norm.is_empty() {
                        bundle.release_date = norm;
                    }
                    if let Some(y) = d.year_value() {
                        bundle.year = y.to_string();
                    }
                }
                if let Some(tot) = alb.tracks.as_ref().and_then(|t| t.total_count) {
                    bundle.total_tracks = Some(tot as u32);
                }
                if let Some(c) = &alb.copyright {
                    if let Some(first) = c.items.iter().find(|i| !i.text.trim().is_empty()) {
                        bundle.copyright = first.text.trim().to_string();
                    }
                }
                if bundle.copyright.is_empty() {
                    if let Some(cl) = &alb.courtesy_line {
                        bundle.copyright = cl.trim().to_string();
                    }
                }
                if let Some(url) = alb.cover_art.as_ref().and_then(|ca| ca.best_url()) {
                    bundle.cover_url = url.to_string();
                }
            }
        }

        // Fill gaps from search_hit if getTrack failed or omitted something
        if let Some(sh) = &search_hit {
            if bundle.title.is_empty() {
                bundle.title = sh.name.trim().to_string();
            }
            if bundle.artists.is_empty() {
                bundle.artists = sh.artist_names();
                bundle.artist = bundle.artists.join(" / ");
            }
            if bundle.artist_id.is_empty() {
                if let Some(first) = sh.artists.as_ref().and_then(|a| a.items.first()) {
                    bundle.artist_id = first.resolved_id().to_string();
                }
            }
            if bundle.duration_ms == 0 {
                bundle.duration_ms = sh.duration_ms();
            }
            if let Some(alb) = &sh.album_of_track {
                if bundle.album_id.is_empty() {
                    bundle.album_id = alb.resolved_id().to_string();
                }
                if bundle.album.is_empty() {
                    bundle.album = alb.name.trim().to_string();
                }
                if bundle.cover_url.is_empty() {
                    if let Some(url) = alb.cover_art.as_ref().and_then(|ca| ca.best_url()) {
                        bundle.cover_url = url.to_string();
                    }
                }
            }
        }

        // Hydrate rich AlbumDetails (Label, Album Artist, Copyright, Release Date, Disc/Track numbers, 640px Cover)
        if let Some(ad) = &album_details {
            if bundle.album_id.is_empty() {
                bundle.album_id = ad.id().to_string();
            }
            if !ad.name.trim().is_empty() {
                bundle.album = ad.name.trim().to_string();
            }
            let aa = ad.artist_names();
            if !aa.is_empty() {
                bundle.album_artists = aa;
                bundle.album_artist = bundle.album_artists.join(" / ");
            }
            if let Some(lbl) = ad.label.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                bundle.label = lbl.to_string();
            }
            if let Some(cp) = ad.copyright_text() {
                bundle.copyright = cp;
            }
            if let Some(t) = ad.album_type.as_deref().filter(|s| !s.is_empty()) {
                bundle.album_type = t.to_string();
            }
            if let Some(d) = &ad.date {
                let norm = d.normalized();
                if norm.len() > bundle.release_date.len() {
                    bundle.release_date = norm;
                }
                if bundle.year.is_empty() {
                    if let Some(y) = d.year_value() {
                        bundle.year = y.to_string();
                    }
                }
            }
            if let Some(tot) = ad.total_tracks() {
                bundle.total_tracks = Some(tot as u32);
            }
            if let Some(discs) = ad.total_discs() {
                bundle.total_discs = Some(discs as u32);
            }
            if let Some(url) = ad.cover_art.as_ref().and_then(|ca| ca.best_url()) {
                bundle.cover_url = url.to_string();
            }
            // Match exact track inside `tracks_v2` for accurate `disc_number` and `track_number`
            if let Some(at) = ad
                .tracks()
                .into_iter()
                .find(|t| t.uri == bundle.track_uri || t.id() == bundle.track_id)
            {
                if at.track_number.is_some() {
                    bundle.track_number = at.track_number;
                }
                if at.disc_number.is_some() {
                    bundle.disc_number = at.disc_number;
                }
                if bundle.duration_ms == 0 {
                    bundle.duration_ms = at.duration.as_ref().map_or(0, |d| d.total_milliseconds);
                }
            }
        }

        // Fill from Embed fallback if used
        if let Some(em) = &embed_fallback {
            if bundle.title.is_empty() {
                bundle.title = em.name.clone();
            }
            if bundle.artists.is_empty() && !em.artists.is_empty() {
                bundle.artists = em.artists.clone();
                bundle.artist = bundle.artists.join(" / ");
            }
            if bundle.artist.is_empty() {
                if let Some(sub) = &em.subtitle {
                    bundle.artist = sub.clone();
                }
            }
            if bundle.duration_ms == 0 {
                bundle.duration_ms = em.duration_ms.unwrap_or(0);
            }
            if bundle.cover_url.is_empty() {
                if let Some(u) = em.image_urls.first() {
                    bundle.cover_url = u.clone();
                }
            }
            if bundle.preview_url.is_none() {
                bundle.preview_url = em.preview_url.clone();
            }
            if bundle.release_date.is_empty() {
                if let Some(rd) = &em.release_date {
                    bundle.release_date = rd.clone();
                    if bundle.year.is_empty() && rd.len() >= 4 {
                        bundle.year = rd[..4].to_string();
                    }
                }
            }
        }

        // Format standard ID3 `track_tag` (`n/total` or `n`) and `disc_tag` (`d/total` or `d`)
        if let Some(tn) = bundle.track_number.filter(|&n| n > 0) {
            bundle.track_tag = match bundle.total_tracks.filter(|&tot| tot >= tn) {
                Some(tot) => format!("{tn}/{tot}"),
                None => tn.to_string(),
            };
        }
        if let Some(dn) = bundle.disc_number.filter(|&n| n > 0) {
            bundle.disc_tag = match bundle.total_discs.filter(|&tot| tot >= dn) {
                Some(tot) => format!("{dn}/{tot}"),
                None => dn.to_string(),
            };
        }

        // Default album_artist to primary artist on single-artist releases
        if bundle.album_artist.is_empty() && !bundle.artist.is_empty() {
            bundle.album_artist = bundle.artist.clone();
        }

        // Populate Track Credits (Composer, Lyricist, Remixer, Producer, Performer)
        if let Some(cr) = &credits {
            let cls = classify_credits(cr);
            bundle.composers = cls.composers;
            bundle.composer = bundle.composers.join(" / ");
            bundle.lyricists = cls.lyricists;
            bundle.lyricist = bundle.lyricists.join(" / ");
            bundle.remixers = cls.remixers;
            bundle.remixer = bundle.remixers.join(" / ");
            bundle.producers = cls.producers;
            bundle.producer = bundle.producers.join(" / ");
            bundle.performers = cls.performers;
        }

        // Optional authenticated synced lyrics
        if let Some(Ok(lyr)) = lyrics_res {
            let lrc = lyr.to_lrc();
            if !lrc.trim().is_empty() {
                bundle.operations_used.push("colorLyrics".into());
                bundle.lyrics_synced = lyr.sync_type == "LINE_SYNCED";
                bundle.lyrics_lrc = Some(lrc);
            }
        }

        Ok(Some(bundle))
    }
}
