use crate::{
    adjudicate::RecognitionScheme,
    audio::{Song, Tags},
    matching::{self, Candidate},
    providers::{Network, Settings},
};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use shazamio_rust::{
    Device, Endpoints, MultiWindowRecognition, RetryOptions, SearchParams, Shazam, ShazamConfig,
    TrackInfo,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ProviderLink {
    pub caption: String,
    pub provider_type: String,
    pub uri: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowTrace {
    pub window_index: usize,
    pub offset_ms: u32,
    pub signature_ms: u32,
    pub rms: f32,
    pub status: String,
    pub track_key: String,
    pub title: String,
    pub artist: String,
    pub match_count: usize,
    pub time_skew: f64,
    pub frequency_skew: f64,
    pub retry_ms: Option<u64>,
    pub rejected_reason: String,
    pub error: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Trace {
    pub status: String,
    pub track_key: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub label: String,
    pub released: String,
    pub genre: String,
    pub isrc: String,
    pub artist_id: String,
    pub apple_track_id: String,
    pub signature_ms: u32,
    pub best_offset_ms: u32,
    pub windows_probed: usize,
    pub consensus_votes: usize,
    pub distinct_tracks: usize,
    pub match_count: usize,
    pub time_skew: f64,
    pub frequency_skew: f64,
    pub url: String,
    pub apple_music_url: String,
    pub spotify_uri: String,
    pub youtube_link: String,
    pub youtube_title: String,
    pub youtube_video_url: String,
    pub photo_url: String,
    pub has_lyrics: bool,
    pub lyrics_lines: usize,
    pub lyrics_provider: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lyrics_text: String,
    pub providers: Vec<ProviderLink>,
    pub warnings: Vec<String>,
    pub windows: Vec<WindowTrace>,
    pub skip_reason: String,
    pub error_kind: String,
    pub error: String,
}

/// Complete output of Path 2 (independent Rust ShazamIO song recognition pipeline).
pub struct ShazamPathOutcome {
    pub scheme: RecognitionScheme,
    pub trace: Trace,
    pub pool: Vec<Candidate>,
    pub notes: Vec<String>,
}

fn country_or_default(country: &str) -> String {
    let trimmed = country.trim();
    if trimmed.is_empty() {
        "GB".into()
    } else {
        trimmed.to_string()
    }
}

fn build_client(net: &Network, cfg: &Settings, endpoints: Endpoints) -> Result<Shazam, String> {
    let shazam_cfg = ShazamConfig {
        language: "en-US".into(),
        endpoint_country: country_or_default(&cfg.country),
        segment_duration_seconds: cfg.shazam_seconds.max(1),
        recognition_device: Device::Iphone,
        strict_sections: false,
        retry: RetryOptions::default(),
        endpoints,
        fixed_user_agent: None,
    };
    Shazam::with_http_client(shazam_cfg, net.shazam_http.clone()).map_err(|e| e.to_string())
}

fn skipped_outcome(status: &str, reason: String) -> ShazamPathOutcome {
    let trace = Trace {
        status: status.into(),
        skip_reason: reason.clone(),
        ..Default::default()
    };
    let scheme_status = if status == "disabled" {
        "disabled"
    } else {
        "skipped"
    };
    let scheme = RecognitionScheme {
        path_id: "shazam_rust".into(),
        label: "Rust ShazamIO 独立识别路径".into(),
        status: scheme_status.into(),
        confidence: 0,
        evidence_tier: 0,
        tags: Tags::default(),
        reason: reason.clone(),
        evidence_count: 0,
        top_url: String::new(),
        notes: vec![format!("ShazamIO-Rust · {reason}")],
    };
    ShazamPathOutcome {
        scheme,
        trace,
        pool: Vec::new(),
        notes: vec![format!("ShazamIO-Rust · {reason}")],
    }
}

/// Runs Path 2: independent Rust ShazamIO song recognition pipeline
/// (pre-flight suitability -> multi-window fingerprinting -> Shazam API + skew filter ->
/// `track_about` enrichment -> optional YouTube data -> catalog release verification).
#[allow(dead_code)]
pub async fn run_recognition_path(
    net: &Network,
    client: &Client,
    cfg: &Settings,
    song: &Song,
) -> ShazamPathOutcome {
    run_recognition_path_with_endpoints(net, client, cfg, song, Endpoints::default(), true).await
}

/// Decoupled Stage 1 discovery entrypoint for Path A (ShazamIO-Rust):
/// performs pure multi-window acoustic recognition + `track_about` enrichment, deferring
/// multi-platform catalog hydration (Spotify / MusicBrainz / iTunes / Deezer) to Stage 3
/// after Stage 2 locks the Golden Anchor.
pub async fn run_discovery_path(
    net: &Network,
    client: &Client,
    cfg: &Settings,
    song: &Song,
) -> ShazamPathOutcome {
    run_recognition_path_with_endpoints(net, client, cfg, song, Endpoints::default(), false).await
}

/// Internal entrypoint allowing mock endpoints in offline tests.
pub(crate) async fn run_recognition_path_with_endpoints(
    net: &Network,
    client: &Client,
    cfg: &Settings,
    song: &Song,
    endpoints: Endpoints,
    verify_catalog: bool,
) -> ShazamPathOutcome {
    if !cfg.shazam {
        return skipped_outcome("disabled", "设置中已关闭 ShazamIO-Rust 识别路径".into());
    }

    if song.duration > 0 && song.duration < 3_000 {
        return skipped_outcome(
            "skipped_short",
            format!(
                "音频过短（{:.2} 秒，低于 3 秒），跳过 Shazam 声纹识别",
                song.duration as f64 / 1000.0
            ),
        );
    }

    let shazam = match build_client(net, cfg, endpoints) {
        Ok(s) => s,
        Err(e) => {
            let trace = Trace {
                status: "error".into(),
                error_kind: "client_init".into(),
                error: e.clone(),
                ..Default::default()
            };
            let scheme = RecognitionScheme {
                path_id: "shazam_rust".into(),
                label: "Rust ShazamIO 独立识别路径".into(),
                status: "failed".into(),
                reason: format!("ShazamIO-Rust 初始化失败 · {e}"),
                notes: vec![format!("ShazamIO-Rust · 初始化失败 · {e}")],
                ..Default::default()
            };
            return ShazamPathOutcome {
                scheme,
                trace,
                pool: Vec::new(),
                notes: vec![format!("ShazamIO-Rust · {e}")],
            };
        }
    };

    let params = SearchParams::new(cfg.shazam_seconds.max(1)).ok();
    let max_skew = if cfg.shazam_max_skew > 0.0 && cfg.shazam_max_skew.is_finite() {
        Some(cfg.shazam_max_skew)
    } else {
        None
    };
    let max_windows = usize::from(cfg.shazam_windows.clamp(1, 5));
    let proxy = {
        let p = cfg.shazam_proxy.trim();
        if p.is_empty() {
            None
        } else {
            Some(p)
        }
    };

    let multi = match shazam
        .recognize_multi_window_path(
            &song.path,
            (song.duration > 0).then_some(song.duration),
            params,
            max_skew,
            max_windows,
            proxy,
        )
        .await
    {
        Ok(m) => m,
        Err(e) => {
            let status = if matches!(e, shazamio_rust::ShazamError::RateLimited { .. }) {
                "rate_limited"
            } else {
                "error"
            };
            let msg = e.to_string();
            let trace = Trace {
                status: status.into(),
                error_kind: e.kind().into(),
                error: msg.clone(),
                ..Default::default()
            };
            let scheme = RecognitionScheme {
                path_id: "shazam_rust".into(),
                label: "Rust ShazamIO 独立识别路径".into(),
                status: "failed".into(),
                reason: format!("ShazamIO-Rust 识别异常 · {msg}"),
                notes: vec![format!("ShazamIO-Rust · {msg}")],
                ..Default::default()
            };
            return ShazamPathOutcome {
                scheme,
                trace,
                pool: Vec::new(),
                notes: vec![format!("ShazamIO-Rust · {msg}")],
            };
        }
    };

    let mut trace = trace_from_multi(&multi);
    let mut notes = Vec::new();
    for w in &trace.warnings {
        notes.push(format!("ShazamIO-Rust 提示 · {w}"));
    }

    if multi.all_silent {
        trace.status = "skipped_silence".into();
        trace.skip_reason = "所有采样窗口均为静音，跳过 Shazam 识别".into();
        notes.push(format!("ShazamIO-Rust · {}", trace.skip_reason));
        let scheme = RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "Rust ShazamIO 独立识别路径".into(),
            status: "skipped".into(),
            reason: trace.skip_reason.clone(),
            notes: notes.clone(),
            ..Default::default()
        };
        return ShazamPathOutcome {
            scheme,
            trace,
            pool: Vec::new(),
            notes,
        };
    }

    let Some(best_resp) = multi.best_response else {
        let (status, reason) = if trace.windows.iter().any(|w| w.status == "rate_limited") {
            ("rate_limited", "Shazam 接口触发限流")
        } else if trace.windows.iter().any(|w| w.status == "error") {
            ("error", "Shazam 请求失败")
        } else if trace.windows.iter().any(|w| w.status == "skew_rejected") {
            ("skew_rejected", "Shazam 命中偏斜超出阈值已过滤")
        } else {
            ("no_match", "Shazam 多窗口声纹未命中曲目")
        };
        trace.status = status.into();
        if status == "skew_rejected" {
            trace.skip_reason = reason.into();
        }
        if let Some(err) = multi.last_error {
            trace.error = err;
        }
        if let Some(kind) = multi.last_error_kind {
            trace.error_kind = kind;
        }
        notes.push(format!(
            "ShazamIO-Rust · {reason}（已测 {} 窗口）",
            trace.windows_probed
        ));
        let scheme = RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "Rust ShazamIO 独立识别路径".into(),
            status: if matches!(status, "error" | "rate_limited") {
                "failed".into()
            } else {
                "unresolved".into()
            },
            reason: reason.into(),
            notes: notes.clone(),
            ..Default::default()
        };
        return ShazamPathOutcome {
            scheme,
            trace,
            pool: Vec::new(),
            notes,
        };
    };

    let Some(mut track) = best_resp.track else {
        trace.status = "no_match".into();
        notes.push("ShazamIO-Rust · 响应缺少曲目详情".into());
        let scheme = RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "Rust ShazamIO 独立识别路径".into(),
            status: "unresolved".into(),
            reason: "Shazam 返回缺少曲目详情".into(),
            notes: notes.clone(),
            ..Default::default()
        };
        return ShazamPathOutcome {
            scheme,
            trace,
            pool: Vec::new(),
            notes,
        };
    };

    let first_match = best_resp.matches.first();
    trace.match_count = best_resp.matches.len();
    trace.time_skew = first_match.map_or(0.0, |m| m.time_skew);
    trace.frequency_skew = first_match.map_or(0.0, |m| m.frequency_skew);

    // Multi-track mix / DJ set guard: if a long audio (>= 10 min) matched multiple different tracks
    // across windows, it is a mix/episode rather than a single track identity.
    if song.duration >= 600_000 && multi.distinct_track_keys.len() >= 2 {
        populate_trace_from_track(&mut trace, &track);
        trace.status = "multi_track_mix".into();
        trace.skip_reason = format!(
            "长音频多窗口命中 {} 首不同曲目，判定为混音/节目片段而非整轨单曲",
            multi.distinct_track_keys.len()
        );
        notes.push(format!("ShazamIO-Rust · {}", trace.skip_reason));
        let scheme = RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "Rust ShazamIO 独立识别路径".into(),
            status: "unresolved".into(),
            reason: trace.skip_reason.clone(),
            top_url: trace.url.clone(),
            notes: notes.clone(),
            ..Default::default()
        };
        return ShazamPathOutcome {
            scheme,
            trace,
            pool: Vec::new(),
            notes,
        };
    }

    // Enrich with `track_about` if recognition payload is missing album / ISRC / providers / lyrics.
    if track.album().is_none()
        || track.isrc().is_none()
        || track.providers.is_empty()
        || track.released().is_none()
    {
        if let Ok(full) = shazam.track_about(track.key, proxy).await {
            merge_track_about(&mut track, full);
        }
    }

    populate_trace_from_track(&mut trace, &track);

    // Optional YouTube metadata lookup from Shazam's video link (best-effort, non-blocking).
    if !track.youtube_link.is_empty() {
        if let Ok(yt) = shazam.get_youtube_data(&track.youtube_link, proxy).await {
            trace.youtube_title = yt.caption;
            trace.youtube_video_url = yt.uri.unwrap_or_default();
        }
    }

    trace.status = "matched".into();
    notes.push(format!(
        "ShazamIO-Rust · 命中 {} - {}（key {}，{} 窗口共识，偏斜 {:.5}）",
        trace.title,
        trace.artist,
        trace.track_key,
        trace.consensus_votes,
        trace.time_skew.abs().max(trace.frequency_skew.abs())
    ));

    // Independent catalog verification for Path 2 using Shazam's identified title + artist.
    let mut catalog_pool = Vec::new();
    if verify_catalog && !trace.title.is_empty() {
        let query = format!("{} {}", trace.artist, trace.title).trim().to_string();
        let clean_title = crate::providers::escaped(&matching::plain(&trace.title));
        let clean_artist = crate::providers::escaped(&trace.artist);
        let mbq = if !clean_title.is_empty() && !clean_artist.is_empty() {
            format!("recording:\"{clean_title}\" AND artist:\"{clean_artist}\"")
        } else {
            crate::providers::escaped(&query)
        };
        net.lookup(client, cfg, &query, &mbq, &mut catalog_pool, &mut notes)
            .await;
    }

    evaluate_shazam_outcome_inner(song, trace, catalog_pool, notes, !verify_catalog)
}

#[allow(dead_code)]
pub(crate) fn evaluate_shazam_outcome(
    song: &Song,
    trace: Trace,
    catalog_pool: Vec<Candidate>,
    notes: Vec<String>,
) -> ShazamPathOutcome {
    evaluate_shazam_outcome_inner(song, trace, catalog_pool, notes, false)
}

fn evaluate_shazam_outcome_inner(
    song: &Song,
    mut trace: Trace,
    catalog_pool: Vec<Candidate>,
    mut notes: Vec<String>,
    catalog_deferred: bool,
) -> ShazamPathOutcome {
    let shazam_tags = Tags {
        title: trace.title.clone(),
        artist: trace.artist.clone(),
        album: trace.album.clone(),
        date: trace.released.clone(),
        genre: trace.genre.clone(),
        publisher: trace.label.clone(),
        isrc: trace.isrc.clone(),
        shazam_key: trace.track_key.clone(),
        lyrics: trace.lyrics_text.clone(),
        ..Default::default()
    };

    // Matching catalog entries for this Shazam track.
    // Includes cross-script artist aliases (e.g. romanized Shazam artist vs native-script catalog
    // artist) when the track title matches and the catalog entry aligns with local artist/duration.
    let matching_catalog: Vec<Candidate> = catalog_pool
        .iter()
        .filter(|c| {
            matching::titles_compatible(&c.tags.title, &shazam_tags.title)
                && (shazam_tags.artist.is_empty()
                    || matching::artists_compatible(&c.tags.artist, &shazam_tags.artist)
                    || (matching::is_cross_script_pair(&c.tags.artist, &shazam_tags.artist)
                        && (song.tags.artist.is_empty()
                            || matching::artists_compatible(&c.tags.artist, &song.tags.artist))))
        })
        .cloned()
        .collect();

    // Long-mix single-segment guard: long audio (>= 10 min) where Shazam's track is a normal
    // short single (< 10 min, differing from file length by > 60s).
    if song.duration >= 600_000
        && !matching_catalog.is_empty()
        && matching_catalog
            .iter()
            .all(|c| c.ms > 0 && c.ms < 600_000 && c.ms.abs_diff(song.duration) > 60_000)
    {
        trace.status = "multi_track_mix".into();
        trace.skip_reason =
            "Shazam 命中的单曲时长远小于长音频总时长，属于节目/混音中的单曲片段".into();
        notes.push(format!("ShazamIO-Rust · {}", trace.skip_reason));
        let scheme = RecognitionScheme {
            path_id: "shazam_rust".into(),
            label: "Rust ShazamIO 独立识别路径".into(),
            status: "unresolved".into(),
            reason: trace.skip_reason.clone(),
            top_url: trace.url.clone(),
            notes: notes.clone(),
            ..Default::default()
        };
        return ShazamPathOutcome {
            scheme,
            trace,
            pool: Vec::new(),
            notes,
        };
    }

    // Check explicit local tag or version cue conflicts.
    // Allow cross-script bilingual artist aliases (e.g. "Eason Chan" vs "陳奕迅") when the title
    // matches cleanly and catalog confirms the song at matching duration.
    let bilingual_artist_verified = !song.tags.title.is_empty()
        && matching::titles_compatible(&song.tags.title, &shazam_tags.title)
        && matching::is_cross_script_pair(&song.tags.artist, &shazam_tags.artist)
        && (catalog_deferred
            || matching_catalog.iter().any(|c| {
                c.ms > 0
                    && c.ms.abs_diff(song.duration) <= 5000
                    && matching::artists_compatible(&c.tags.artist, &song.tags.artist)
            }));
    if let Some(conflict) = matching::acoustic_local_conflict(song, &shazam_tags) {
        if !(conflict == "指纹候选与本地艺人冲突" && bilingual_artist_verified) {
            let mut rejected_cand = build_shazam_candidate(song, &trace, shazam_tags, 0, conflict);
            rejected_cand.ms = matching_catalog
                .first()
                .map(|c| c.ms)
                .filter(|&m| m > 0)
                .unwrap_or(song.duration);
            notes.push(format!("ShazamIO-Rust · 候选排除 · {conflict}"));
            let scheme = RecognitionScheme {
                path_id: "shazam_rust".into(),
                label: "Rust ShazamIO 独立识别路径".into(),
                status: "unresolved".into(),
                confidence: 0,
                evidence_tier: 0,
                tags: Tags::default(),
                reason: format!("Shazam 命中「{} - {}」，但{conflict}", trace.title, trace.artist),
                evidence_count: 1,
                top_url: trace.url.clone(),
                notes: notes.clone(),
            };
            return ShazamPathOutcome {
                scheme,
                trace,
                pool: vec![rejected_cand],
                notes,
            };
        }
    }

    let expected = matching::expected_versions(song);
    let max_dur_diff = if expected.contains("live") { 5000 } else { 3000 };
    let max_skew = trace.time_skew.abs().max(trace.frequency_skew.abs());
    let skew_bonus: u8 = if max_skew <= 0.001 { 4 } else if max_skew <= 0.003 { 2 } else { 0 };
    let vote_bonus: u8 = if trace.consensus_votes >= 2 { 4 } else { 0 };

    let close_catalog: Vec<Candidate> = matching_catalog
        .iter()
        .filter(|c| c.ms > 0 && c.ms.abs_diff(song.duration) <= max_dur_diff)
        .filter(|c| !matching::versions_mismatch(&expected, &matching::found_versions(&c.tags)))
        .cloned()
        .collect();
    let video_window_catalog: Vec<Candidate> = matching_catalog
        .iter()
        .filter(|c| c.ms > 0 && c.ms.abs_diff(song.duration) <= 18_000)
        .filter(|c| !matching::versions_mismatch(&expected, &matching::found_versions(&c.tags)))
        .cloned()
        .collect();

    let mut pool = Vec::new();
    let shazam_ms = close_catalog
        .first()
        .or_else(|| video_window_catalog.first())
        .or_else(|| matching_catalog.first())
        .map(|c| c.ms)
        .filter(|&m| m > 0)
        .unwrap_or(song.duration);

    let mut best_tags = Tags {
        title: trace.title.clone(),
        artist: if bilingual_artist_verified && !song.tags.artist.is_empty() {
            song.tags.artist.clone()
        } else {
            trace.artist.clone()
        },
        genre: trace.genre.clone(),
        publisher: trace.label.clone(),
        isrc: trace.isrc.clone(),
        shazam_key: trace.track_key.clone(),
        lyrics: trace.lyrics_text.clone(),
        ..Default::default()
    };

    let stem_norm = matching::norm(
        song.name
            .rsplit_once('.')
            .map_or(song.name.as_str(), |p| p.0),
    );
    let title_supported_locally = (!song.tags.title.is_empty()
        && matching::titles_compatible(&song.tags.title, &trace.title))
        || {
            let tkey = matching::base(&trace.title);
            tkey.chars().count() >= 3 && stem_norm.contains(&tkey)
        };

    let (status, confidence, tier, reason) = if !close_catalog.is_empty() {
        // Check if we can also safely resolve release / track number via verified catalog rows.
        let mut release_rows: Vec<&Candidate> = close_catalog
            .iter()
            .filter(|c| {
                !c.album_id.is_empty()
                    && (( !song.tags.album.is_empty() && matching::album_fit(&song.tags.album, &c.tags.album) )
                        || (!trace.album.is_empty() && matching::album_fit(&trace.album, &c.tags.album)))
            })
            .collect();
        if release_rows.is_empty() && !song.tags.album.is_empty() {
            release_rows = close_catalog
                .iter()
                .filter(|c| matching::album_fit(&song.tags.album, &c.tags.album))
                .collect();
        }
        let complete: Vec<&Candidate> = release_rows
            .iter()
            .copied()
            .filter(|c| crate::audio::valid_track(&c.tags.track))
            .collect();

        if let Some(first_rel) = complete.first() {
            let conflict = complete.iter().any(|v| {
                v.tags.track != first_rel.tags.track
                    || (!v.tags.disc.is_empty()
                        && !first_rel.tags.disc.is_empty()
                        && v.tags.disc.split('/').next() != first_rel.tags.disc.split('/').next())
                    || (!v.tags.date.is_empty()
                        && !first_rel.tags.date.is_empty()
                        && v.tags.date != first_rel.tags.date)
                    || (first_rel.source == v.source && first_rel.album_id != v.album_id)
            });
            if !conflict {
                let mut t = first_rel.tags.clone();
                if first_rel.source == "iTunes"
                    && !complete
                        .iter()
                        .any(|x| x.source == "MusicBrainz" && x.tags.date == first_rel.tags.date)
                {
                    t.date.clear();
                }
                if t.isrc.is_empty() {
                    t.isrc = trace.isrc.clone();
                }
                if t.genre.is_empty() {
                    t.genre = trace.genre.clone();
                }
                if t.publisher.is_empty() {
                    t.publisher = trace.label.clone();
                }
                if t.shazam_key.is_empty() {
                    t.shazam_key = trace.track_key.clone();
                }
                if t.lyrics.is_empty() {
                    t.lyrics = trace.lyrics_text.clone();
                }
                best_tags = t;
                let diff_s = first_rel.ms.abs_diff(song.duration) as f64 / 1000.0;
                (
                    "matched".to_string(),
                    (90 + skew_bonus + vote_bonus).min(98),
                    4u8,
                    format!(
                        "ShazamIO-Rust 声纹命中并经 {} 发行核验 · 时长差 {:.2} 秒",
                        first_rel.source, diff_s
                    ),
                )
            } else {
                best_tags.album = first_rel.tags.album.clone();
                let diff_s = first_rel.ms.abs_diff(song.duration) as f64 / 1000.0;
                (
                    "partial".to_string(),
                    (85 + skew_bonus + vote_bonus).min(94),
                    4u8,
                    format!(
                        "ShazamIO-Rust 声纹命中且目录时长吻合（差 {:.2} 秒），多发行版本仅保留一致字段",
                        diff_s
                    ),
                )
            }
        } else {
            let closest = close_catalog
                .iter()
                .min_by_key(|c| c.ms.abs_diff(song.duration))
                .unwrap();
            if !trace.album.is_empty()
                && close_catalog
                    .iter()
                    .all(|c| c.tags.album.is_empty() || matching::album_fit(&trace.album, &c.tags.album))
            {
                best_tags.album = trace.album.clone();
            }
            let diff_s = closest.ms.abs_diff(song.duration) as f64 / 1000.0;
            (
                "partial".to_string(),
                (84 + skew_bonus + vote_bonus).min(93),
                4u8,
                format!(
                    "ShazamIO-Rust 声纹命中并经 {} 时长核验（差 {:.2} 秒），发行版未唯一确定",
                    closest.source, diff_s
                ),
            )
        }
    } else if !video_window_catalog.is_empty() {
        let closest = video_window_catalog
            .iter()
            .min_by_key(|c| c.ms.abs_diff(song.duration))
            .unwrap();
        let diff_s = closest.ms.abs_diff(song.duration) as f64 / 1000.0;
        (
            "partial".to_string(),
            (78 + skew_bonus + vote_bonus).min(88),
            3u8,
            format!(
                "ShazamIO-Rust 声纹命中并与 {} 曲目一致（时长差 {:.2} 秒，可能为视频/单曲版）",
                closest.source, diff_s
            ),
        )
    } else if song.duration > 0 && song.duration < 45_000 {
        // Short clip / excerpt: require either strict low skew (<= 0.0015), multi-window consensus
        // (>= 2 windows agreeing), or local title support; otherwise a lone high-skew hit on a
        // short percussion/background clip is conservatively kept unresolved.
        if max_skew > 0.0015 && trace.consensus_votes < 2 && !title_supported_locally {
            best_tags = Tags::default();
            (
                "unresolved".to_string(),
                0u8,
                0u8,
                format!(
                    "Shazam 短片段仅单窗口弱命中「{} - {}」（偏斜 {:.5} > 0.0015 且缺少多窗口或目录佐证），保守保留未确定",
                    trace.title, trace.artist, max_skew
                ),
            )
        } else {
            if !trace.album.is_empty() {
                best_tags.album = trace.album.clone();
            }
            (
                "partial".to_string(),
                (72 + skew_bonus + vote_bonus).min(84),
                3u8,
                format!(
                    "ShazamIO-Rust 短片段声纹命中（偏斜 {:.5}，{} 窗口共识，录音级识别）",
                    max_skew, trace.consensus_votes
                ),
            )
        }
    } else {
        let big_duration_mismatch = !matching_catalog.is_empty()
            && matching_catalog
                .iter()
                .all(|c| c.ms > 0 && c.ms.abs_diff(song.duration) > 45_000);
        if max_skew > 0.002 && trace.consensus_votes < 2 && !title_supported_locally {
            best_tags = Tags::default();
            (
                "unresolved".to_string(),
                0u8,
                0u8,
                format!(
                    "Shazam 仅单窗口弱命中「{} - {}」（偏斜 {:.5} 且无目录或标题佐证），保守保留未确定",
                    trace.title, trace.artist, max_skew
                ),
            )
        } else if big_duration_mismatch {
            (
                "partial".to_string(),
                (56 + skew_bonus + vote_bonus).min(66),
                2u8,
                format!(
                    "ShazamIO-Rust 声纹命中（偏斜 {:.5}），但目录曲目时长与文件相差较大",
                    max_skew
                ),
            )
        } else {
            if !trace.album.is_empty() {
                best_tags.album = trace.album.clone();
            }
            (
                "partial".to_string(),
                (72 + skew_bonus + vote_bonus).min(82),
                3u8,
                format!(
                    "ShazamIO-Rust 声纹命中（偏斜 {:.5}，{} 窗口共识，目录未核实发行版）",
                    max_skew, trace.consensus_votes
                ),
            )
        }
    };

    let shazam_rank = if status == "unresolved" {
        0
    } else {
        i32::from(confidence) + 60
    };
    let mut shazam_cand = build_shazam_candidate(
        song,
        &trace,
        shazam_tags,
        shazam_rank,
        &reason,
    );
    shazam_cand.ms = shazam_ms;
    pool.push(shazam_cand);

    for mut c in close_catalog.into_iter().take(3) {
        c.rank = i32::from(confidence) + 40;
        c.reason = format!(
            "ShazamIO-Rust 路径目录核验 · 时长差 {:.2} 秒",
            c.ms.abs_diff(song.duration) as f64 / 1000.0
        );
        pool.push(c);
    }

    let scheme = RecognitionScheme {
        path_id: "shazam_rust".into(),
        label: "Rust ShazamIO 独立识别路径".into(),
        status,
        confidence,
        evidence_tier: tier,
        tags: best_tags,
        reason,
        evidence_count: pool.len(),
        top_url: trace.url.clone(),
        notes: notes.clone(),
    };

    ShazamPathOutcome {
        scheme,
        trace,
        pool,
        notes,
    }
}

fn build_shazam_candidate(
    song: &Song,
    trace: &Trace,
    tags: Tags,
    rank: i32,
    reason: &str,
) -> Candidate {
    Candidate {
        source: "ShazamIO-Rust".into(),
        url: trace.url.clone(),
        tags,
        ms: song.duration,
        album_id: String::new(),
        recording: if trace.track_key.is_empty() {
            String::new()
        } else {
            format!("shazam:{}", trace.track_key)
        },
        artwork_url: trace.photo_url.clone(),
        acoustic: true,
        rank,
        reason: reason.into(),
    }
}

fn trace_from_multi(multi: &MultiWindowRecognition) -> Trace {
    let windows: Vec<WindowTrace> = multi
        .windows
        .iter()
        .map(|w| WindowTrace {
            window_index: w.window_index,
            offset_ms: w.offset_ms,
            signature_ms: w.signature_ms,
            rms: (w.rms * 10000.0).round() / 10000.0,
            status: w.status.clone(),
            track_key: w.track_key.map(|k| k.to_string()).unwrap_or_default(),
            title: w.title.clone(),
            artist: w.artist.clone(),
            match_count: w.match_count,
            time_skew: w.time_skew,
            frequency_skew: w.frequency_skew,
            retry_ms: w.retry_ms,
            rejected_reason: w.rejected_reason.clone(),
            error: w.error.clone(),
        })
        .collect();
    let probed = windows
        .iter()
        .filter(|w| w.status != "skipped_silence")
        .count();
    Trace {
        signature_ms: multi.best_signature_ms,
        best_offset_ms: multi.best_offset_ms,
        windows_probed: probed,
        consensus_votes: multi.consensus_votes,
        distinct_tracks: multi.distinct_track_keys.len(),
        warnings: multi.warnings.clone(),
        windows,
        ..Default::default()
    }
}

fn merge_track_about(base: &mut TrackInfo, full: TrackInfo) {
    if base.artist_id.is_none() {
        base.artist_id = full.artist_id;
    }
    if base.photo_url.is_none() {
        base.photo_url = full.photo_url;
    }
    if base.apple_music_url.is_none() {
        base.apple_music_url = full.apple_music_url;
    }
    if base.ringtone.is_none() {
        base.ringtone = full.ringtone;
    }
    if base.providers.is_empty() {
        base.providers = full.providers;
    }
    if base.spotify_uri.is_none() {
        base.spotify_uri = full.spotify_uri;
        base.spotify_uri_query = full.spotify_uri_query;
    }
    if base.apple_track_id.is_none() {
        base.apple_track_id = full.apple_track_id;
    }
    if base.sections.len() < full.sections.len() {
        base.sections = full.sections;
    }
    for (k, v) in full.extra {
        base.extra.entry(k).or_insert(v);
    }
}

fn populate_trace_from_track(trace: &mut Trace, track: &TrackInfo) {
    trace.track_key = track.key.to_string();
    trace.title = track.title.clone();
    trace.artist = track.subtitle.clone();
    trace.album = track.album().unwrap_or("").to_string();
    trace.label = track.label().unwrap_or("").to_string();
    trace.released = track.released().unwrap_or("").to_string();
    trace.genre = track.primary_genre().unwrap_or("").to_string();
    trace.isrc = track.isrc().unwrap_or("").to_string();
    trace.artist_id = track.artist_id.clone().unwrap_or_default();
    trace.apple_track_id = track.apple_track_id.clone().unwrap_or_default();
    trace.url = track.shazam_url.clone();
    trace.apple_music_url = track.apple_music_url.clone().unwrap_or_default();
    trace.spotify_uri = track.spotify_uri.clone().unwrap_or_default();
    trace.youtube_link = track.youtube_link.clone();
    trace.photo_url = track.photo_url.clone().unwrap_or_default();
    if let Some(lyrics) = track.lyrics_section() {
        trace.has_lyrics = !lyrics.text.is_empty();
        trace.lyrics_lines = lyrics.text.len();
        trace.lyrics_text = lyrics.text.join("\n");
        trace.lyrics_provider = lyrics
            .beacon_data
            .as_ref()
            .and_then(|b| b.provider_name.clone())
            .unwrap_or_default();
    }
    trace.providers = track
        .providers
        .iter()
        .filter_map(|p| {
            let uri = p.actions.first()?.uri.clone();
            Some(ProviderLink {
                caption: p.caption.clone(),
                provider_type: p.provider_type.clone(),
                uri,
            })
        })
        .collect();
}
