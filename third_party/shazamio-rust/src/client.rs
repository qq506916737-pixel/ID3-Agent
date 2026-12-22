use futures::future::try_join_all;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use shazamio_core_rust::{Recognizer, SearchParams, Signature, WindowSignature};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::Arc,
};
use uuid::Uuid;

use crate::apple::{parse_apple_to_shazam_keys, APPLE_TO_SHAZAM_CONTENT_TYPE};
use crate::charts::{parse_chart_csv, CHART_CONTENT_TYPE};
use crate::endpoints::Endpoints;
use crate::enums::{Device, GenreMusic};
use crate::errors::ShazamError;
use crate::geo::GeoService;
use crate::http::{HeaderList, RetryOptions, ShazamHttpClient};
use crate::itunes::{parse_itunes_track_ids, ITUNES_SEARCH_CONTENT_TYPE, ITUNES_SEARCH_MAX_LIMIT};
use crate::models::{ChartTrack, ResponseTrack, TrackInfo, YoutubeData};
use crate::user_agent::pick_user_agent;

/// Optimal Shazam signature window duration in seconds (SongRec / ShazamIO default).
pub const WINDOW_SECONDS: u32 = 12;
/// Shazam returns `matches: []` for windows of 15 seconds or longer (ShazamIO#150).
pub const NO_MATCH_WINDOW_SECONDS: u32 = 15;
/// RMS threshold below which a sampled window is treated as silence.
pub const SILENCE_RMS_THRESHOLD: f32 = 0.002;
/// High-confidence skew ceiling used to allow early stop on normal tracks.
const EARLY_STOP_SKEW: f64 = 0.0012;

/// Configuration for building a [`Shazam`] client.
#[derive(Debug, Clone)]
pub struct ShazamConfig {
    pub language: String,
    pub endpoint_country: String,
    pub segment_duration_seconds: u32,
    pub recognition_device: Device,
    pub strict_sections: bool,
    pub retry: RetryOptions,
    pub endpoints: Endpoints,
    pub fixed_user_agent: Option<String>,
}

impl Default for ShazamConfig {
    fn default() -> Self {
        Self {
            language: "en-US".into(),
            endpoint_country: "GB".into(),
            segment_duration_seconds: WINDOW_SECONDS,
            recognition_device: Device::Iphone,
            strict_sections: true,
            retry: RetryOptions::default(),
            endpoints: Endpoints::default(),
            fixed_user_agent: None,
        }
    }
}

/// Diagnostic record for a single audio window probed during multi-window recognition.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowAttempt {
    pub window_index: usize,
    pub offset_ms: u32,
    pub signature_ms: u32,
    pub rms: f32,
    pub status: String,
    pub track_key: Option<u64>,
    pub title: String,
    pub artist: String,
    pub match_count: usize,
    pub time_skew: f64,
    pub frequency_skew: f64,
    pub retry_ms: Option<u64>,
    pub rejected_reason: String,
    pub error: String,
}

/// Aggregated result of multi-window sliding recognition.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MultiWindowRecognition {
    pub best_response: Option<ResponseTrack>,
    pub best_window_index: Option<usize>,
    pub best_offset_ms: u32,
    pub best_signature_ms: u32,
    pub consensus_votes: usize,
    pub distinct_track_keys: Vec<u64>,
    pub all_silent: bool,
    pub warnings: Vec<String>,
    pub windows: Vec<WindowAttempt>,
    pub last_error: Option<String>,
    pub last_error_kind: Option<String>,
}

/// Full asynchronous Rust port of `shazamio.Shazam`.
#[derive(Clone)]
pub struct Shazam {
    language: String,
    endpoint_country: String,
    recognition_device: Device,
    strict_sections: bool,
    fixed_user_agent: Option<String>,
    recognizer: Recognizer,
    http: Arc<ShazamHttpClient>,
    geo: GeoService,
    endpoints: Arc<Endpoints>,
    warnings: Vec<String>,
}

impl Shazam {
    pub fn new(config: ShazamConfig) -> Result<Self, ShazamError> {
        let recognizer = Recognizer::new(config.segment_duration_seconds)
            .map_err(|e| ShazamError::InvalidArgument(e.to_string()))?;
        let warnings = window_warning(config.segment_duration_seconds)
            .into_iter()
            .collect();
        let http = Arc::new(ShazamHttpClient::new(config.retry)?);
        let endpoints = Arc::new(config.endpoints);
        let geo = GeoService::new(Arc::clone(&http), Arc::clone(&endpoints), config.language.clone());
        Ok(Self {
            language: config.language,
            endpoint_country: config.endpoint_country,
            recognition_device: config.recognition_device,
            strict_sections: config.strict_sections,
            fixed_user_agent: config.fixed_user_agent,
            recognizer,
            http,
            geo,
            endpoints,
            warnings,
        })
    }

    pub fn with_http_client(
        config: ShazamConfig,
        http: Arc<ShazamHttpClient>,
    ) -> Result<Self, ShazamError> {
        let recognizer = Recognizer::new(config.segment_duration_seconds)
            .map_err(|e| ShazamError::InvalidArgument(e.to_string()))?;
        let warnings = window_warning(config.segment_duration_seconds)
            .into_iter()
            .collect();
        let endpoints = Arc::new(config.endpoints);
        let geo = GeoService::new(Arc::clone(&http), Arc::clone(&endpoints), config.language.clone());
        Ok(Self {
            language: config.language,
            endpoint_country: config.endpoint_country,
            recognition_device: config.recognition_device,
            strict_sections: config.strict_sections,
            fixed_user_agent: config.fixed_user_agent,
            recognizer,
            http,
            geo,
            endpoints,
            warnings,
        })
    }

    pub fn language(&self) -> &str {
        &self.language
    }

    pub fn endpoint_country(&self) -> &str {
        &self.endpoint_country
    }

    pub fn recognition_device(&self) -> Device {
        self.recognition_device
    }

    pub fn segment_duration_seconds(&self) -> u32 {
        self.recognizer.segment_duration_seconds()
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn geo_service(&self) -> &GeoService {
        &self.geo
    }

    /// Standard Shazam API request headers (matching `shazamio.misc.Request.headers`).
    pub fn headers(&self) -> HeaderList {
        let ua: String = match self.fixed_user_agent.as_deref() {
            Some(v) => v.to_string(),
            None => pick_user_agent().to_string(),
        };
        vec![
            ("X-Shazam-Platform".into(), "IPHONE".into()),
            ("X-Shazam-AppVersion".into(), "14.1.0".into()),
            ("Accept".into(), "*/*".into()),
            ("Accept-Language".into(), self.language.clone()),
            ("User-Agent".into(), ua),
        ]
    }

    /// Builds the JSON payload posted to `SEARCH_FROM_FILE`.
    pub fn data_search(sig: &Signature) -> Value {
        json!({
            "timezone": sig.timezone,
            "signature": {
                "uri": sig.uri,
                "samplems": sig.samples_ms,
            },
            "timestamp": sig.timestamp,
            "context": {},
            "geolocation": {},
        })
    }

    /// Recognizes a song file using a single window (exact upstream `Shazam.recognize(path)` parity).
    pub async fn recognize_path(
        &self,
        path: impl AsRef<Path>,
        options: Option<SearchParams>,
        max_skew: Option<f64>,
        proxy: Option<&str>,
    ) -> Result<ResponseTrack, ShazamError> {
        validate_max_skew(max_skew)?;
        let path_buf = path.as_ref().to_path_buf();
        let recognizer = self.recognizer.clone();
        let signature = tokio::task::spawn_blocking(move || {
            recognizer
                .recognize_path_with_params(&path_buf, options.as_ref())
                .map_err(|e| ShazamError::Signature(e.to_string()))
        })
        .await
        .map_err(|_| ShazamError::Signature("Shazam fingerprint worker stopped".into()))??;

        let answer = self.send_recognize_request_v2(&signature, proxy).await?;
        Ok(match max_skew {
            Some(limit) => answer.reject_skewed(limit).0,
            None => answer,
        })
    }

    /// Recognizes audio bytes using a single window (exact upstream `Shazam.recognize(bytes)` parity).
    pub async fn recognize_bytes(
        &self,
        bytes: Vec<u8>,
        options: Option<SearchParams>,
        max_skew: Option<f64>,
        proxy: Option<&str>,
    ) -> Result<ResponseTrack, ShazamError> {
        validate_max_skew(max_skew)?;
        let recognizer = self.recognizer.clone();
        let signature = tokio::task::spawn_blocking(move || {
            recognizer
                .recognize_bytes_with_params(bytes, options.as_ref())
                .map_err(|e| ShazamError::Signature(e.to_string()))
        })
        .await
        .map_err(|_| ShazamError::Signature("Shazam fingerprint worker stopped".into()))??;

        let answer = self.send_recognize_request_v2(&signature, proxy).await?;
        Ok(match max_skew {
            Some(limit) => answer.reject_skewed(limit).0,
            None => answer,
        })
    }

    /// Sends a precomputed [`Signature`] to Shazam's recognition endpoint.
    pub async fn send_recognize_request_v2(
        &self,
        sig: &Signature,
        proxy: Option<&str>,
    ) -> Result<ResponseTrack, ShazamError> {
        let url = self
            .endpoints
            .search_from_file
            .replace("{language}", &self.language)
            .replace("{device}", self.recognition_device.as_str())
            .replace("{endpoint_country}", &self.endpoint_country)
            .replace("{uuid_1}", &Uuid::new_v4().to_string().to_uppercase())
            .replace("{uuid_2}", &Uuid::new_v4().to_string().to_uppercase());
        let body = Self::data_search(sig);
        let payload = self
            .http
            .request_json("POST", &url, &self.headers(), Some(&body), proxy)
            .await?;
        ResponseTrack::parse_with_options(&payload, &self.endpoints, self.strict_sections)
    }

    /// Runs multi-window / sliding-window Shazam recognition with silence filtering,
    /// skew rejection, consensus aggregation, and per-window diagnostics.
    pub async fn recognize_multi_window_path(
        &self,
        path: impl AsRef<Path>,
        duration_hint_ms: Option<u64>,
        options: Option<SearchParams>,
        max_skew: Option<f64>,
        max_windows: usize,
        proxy: Option<&str>,
    ) -> Result<MultiWindowRecognition, ShazamError> {
        validate_max_skew(max_skew)?;
        let secs = options
            .map(|o| o.segment_duration_seconds)
            .unwrap_or_else(|| self.recognizer.segment_duration_seconds());
        let mut warnings = self.warnings.clone();
        if let Some(w) = window_warning(secs) {
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }

        let path_buf = path.as_ref().to_path_buf();
        let recognizer = self.recognizer.clone();
        let max_w = max_windows.clamp(1, 6);
        let windows = tokio::task::spawn_blocking(move || {
            recognizer
                .recognize_windows_path_with_hint(&path_buf, duration_hint_ms, options.as_ref(), max_w)
                .map_err(|e| ShazamError::Signature(e.to_string()))
        })
        .await
        .map_err(|_| ShazamError::Signature("Shazam fingerprint worker stopped".into()))??;

        self.execute_multi_window(windows, duration_hint_ms, max_skew, warnings, proxy)
            .await
    }

    /// Runs multi-window recognition over in-memory audio bytes.
    pub async fn recognize_multi_window_bytes(
        &self,
        bytes: Vec<u8>,
        options: Option<SearchParams>,
        max_skew: Option<f64>,
        max_windows: usize,
        proxy: Option<&str>,
    ) -> Result<MultiWindowRecognition, ShazamError> {
        validate_max_skew(max_skew)?;
        let secs = options
            .map(|o| o.segment_duration_seconds)
            .unwrap_or_else(|| self.recognizer.segment_duration_seconds());
        let mut warnings = self.warnings.clone();
        if let Some(w) = window_warning(secs) {
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }

        let recognizer = self.recognizer.clone();
        let max_w = max_windows.clamp(1, 6);
        let windows = tokio::task::spawn_blocking(move || {
            recognizer
                .recognize_windows_bytes(bytes, options.as_ref(), max_w)
                .map_err(|e| ShazamError::Signature(e.to_string()))
        })
        .await
        .map_err(|_| ShazamError::Signature("Shazam fingerprint worker stopped".into()))??;

        self.execute_multi_window(windows, None, max_skew, warnings, proxy)
            .await
    }

    async fn execute_multi_window(
        &self,
        windows: Vec<WindowSignature>,
        duration_hint_ms: Option<u64>,
        max_skew: Option<f64>,
        warnings: Vec<String>,
        proxy: Option<&str>,
    ) -> Result<MultiWindowRecognition, ShazamError> {
        let mut report = MultiWindowRecognition {
            warnings,
            ..Default::default()
        };

        if windows.is_empty() {
            return Ok(report);
        }

        let total_ms = duration_hint_ms.unwrap_or_else(|| u64::from(windows[0].total_duration_ms));
        let is_long_audio = total_ms >= 600_000;
        let all_silent = windows.iter().all(|w| w.rms < SILENCE_RMS_THRESHOLD);
        if all_silent {
            report.all_silent = true;
            for w in &windows {
                report.windows.push(WindowAttempt {
                    window_index: w.window_index,
                    offset_ms: w.offset_ms,
                    signature_ms: w.signature.samples_ms,
                    rms: w.rms,
                    status: "skipped_silence".into(),
                    rejected_reason: "窗口能量过低（静音）".into(),
                    ..Default::default()
                });
            }
            return Ok(report);
        }

        struct AcceptedHit {
            window_index: usize,
            offset_ms: u32,
            signature_ms: u32,
            skew: f64,
            response: ResponseTrack,
        }
        let mut accepted: Vec<AcceptedHit> = Vec::new();
        let mut probed_non_silent = 0usize;

        for w in &windows {
            if w.rms < SILENCE_RMS_THRESHOLD {
                report.windows.push(WindowAttempt {
                    window_index: w.window_index,
                    offset_ms: w.offset_ms,
                    signature_ms: w.signature.samples_ms,
                    rms: w.rms,
                    status: "skipped_silence".into(),
                    rejected_reason: "窗口能量过低（静音）".into(),
                    ..Default::default()
                });
                continue;
            }

            probed_non_silent += 1;
            match self.send_recognize_request_v2(&w.signature, proxy).await {
                Ok(raw_answer) => {
                    let raw_match_count = raw_answer.matches.len();
                    let raw_first = raw_answer.matches.first().cloned();
                    let raw_key = raw_answer.track.as_ref().map(|t| t.key);
                    let raw_title = raw_answer
                        .track
                        .as_ref()
                        .map(|t| t.title.clone())
                        .unwrap_or_default();
                    let raw_artist = raw_answer
                        .track
                        .as_ref()
                        .map(|t| t.subtitle.clone())
                        .unwrap_or_default();
                    let retry_ms = raw_answer.retry_ms;

                    let (filtered, skew_rejected) = match max_skew {
                        Some(limit) => raw_answer.reject_skewed(limit),
                        None => (raw_answer, false),
                    };

                    if skew_rejected {
                        let skew = raw_first.as_ref().map_or(0.0, |m| m.max_abs_skew());
                        report.windows.push(WindowAttempt {
                            window_index: w.window_index,
                            offset_ms: w.offset_ms,
                            signature_ms: w.signature.samples_ms,
                            rms: w.rms,
                            status: "skew_rejected".into(),
                            track_key: raw_key,
                            title: raw_title,
                            artist: raw_artist,
                            match_count: raw_match_count,
                            time_skew: raw_first.as_ref().map_or(0.0, |m| m.time_skew),
                            frequency_skew: raw_first.as_ref().map_or(0.0, |m| m.frequency_skew),
                            retry_ms,
                            rejected_reason: format!(
                                "偏斜 {skew:.5} 超过阈值 {:.5}",
                                max_skew.unwrap_or(0.0)
                            ),
                            error: String::new(),
                        });
                        continue;
                    }

                    if let (Some(first), Some(track)) =
                        (filtered.matches.first(), filtered.track.as_ref())
                    {
                        let skew = first.max_abs_skew();
                        let matched_key = track.key;
                        report.windows.push(WindowAttempt {
                            window_index: w.window_index,
                            offset_ms: w.offset_ms,
                            signature_ms: w.signature.samples_ms,
                            rms: w.rms,
                            status: "matched".into(),
                            track_key: Some(matched_key),
                            title: track.title.clone(),
                            artist: track.subtitle.clone(),
                            match_count: filtered.matches.len(),
                            time_skew: first.time_skew,
                            frequency_skew: first.frequency_skew,
                            retry_ms,
                            rejected_reason: String::new(),
                            error: String::new(),
                        });
                        accepted.push(AcceptedHit {
                            window_index: w.window_index,
                            offset_ms: w.offset_ms,
                            signature_ms: w.signature.samples_ms,
                            skew,
                            response: filtered,
                        });

                        // Early-stop heuristic:
                        // - Normal tracks (< 10 min): if window 0 matches cleanly with very low skew,
                        //   stop immediately to minimize latency & avoid unnecessary API calls.
                        // - If two windows already agree on the exact same track key, stop immediately.
                        // - Long mixes (>= 10 min): probe at least 2 windows so multi-track mixes
                        //   can be distinguished from a single long composition.
                        let high_conf_single = !is_long_audio
                            && probed_non_silent == 1
                            && skew <= max_skew.unwrap_or(EARLY_STOP_SKEW).min(EARLY_STOP_SKEW);
                        let agreed_two = accepted.len() >= 2
                            && accepted
                                .iter()
                                .filter(|h| {
                                    h.response.track.as_ref().map(|t| t.key)
                                        == Some(matched_key)
                                })
                                .count()
                                >= 2;
                        let mix_proven = is_long_audio
                            && accepted
                                .iter()
                                .filter_map(|h| h.response.track.as_ref().map(|t| t.key))
                                .collect::<HashSet<_>>()
                                .len()
                                >= 2;

                        if high_conf_single || agreed_two || mix_proven {
                            break;
                        }
                    } else {
                        report.windows.push(WindowAttempt {
                            window_index: w.window_index,
                            offset_ms: w.offset_ms,
                            signature_ms: w.signature.samples_ms,
                            rms: w.rms,
                            status: "no_match".into(),
                            retry_ms,
                            ..Default::default()
                        });
                    }
                }
                Err(err) => {
                    let kind = err.kind().to_string();
                    let msg = err.to_string();
                    report.windows.push(WindowAttempt {
                        window_index: w.window_index,
                        offset_ms: w.offset_ms,
                        signature_ms: w.signature.samples_ms,
                        rms: w.rms,
                        status: if matches!(err, ShazamError::RateLimited { .. }) {
                            "rate_limited".into()
                        } else {
                            "error".into()
                        },
                        error: msg.clone(),
                        ..Default::default()
                    });
                    report.last_error = Some(msg);
                    report.last_error_kind = Some(kind);
                    // On rate limit, stop probing additional windows immediately to avoid worsening throttling.
                    if matches!(err, ShazamError::RateLimited { .. }) {
                        break;
                    }
                }
            }
        }

        // Aggregate accepted hits by track_key: highest vote count wins, ties broken by lowest max skew.
        let mut counts: HashMap<u64, usize> = HashMap::new();
        let mut distinct: Vec<u64> = Vec::new();
        for hit in &accepted {
            if let Some(key) = hit.response.track.as_ref().map(|t| t.key) {
                *counts.entry(key).or_default() += 1;
                if !distinct.contains(&key) {
                    distinct.push(key);
                }
            }
        }
        report.distinct_track_keys = distinct;

        if let Some(best) = accepted.into_iter().min_by(|a, b| {
            let ka = a.response.track.as_ref().map(|t| t.key).unwrap_or(0);
            let kb = b.response.track.as_ref().map(|t| t.key).unwrap_or(0);
            let ca = counts.get(&ka).copied().unwrap_or(0);
            let cb = counts.get(&kb).copied().unwrap_or(0);
            cb.cmp(&ca)
                .then_with(|| a.skew.total_cmp(&b.skew))
                .then_with(|| a.window_index.cmp(&b.window_index))
        }) {
            let key = best.response.track.as_ref().map(|t| t.key).unwrap_or(0);
            report.consensus_votes = counts.get(&key).copied().unwrap_or(1);
            report.best_window_index = Some(best.window_index);
            report.best_offset_ms = best.offset_ms;
            report.best_signature_ms = best.signature_ms;
            report.best_response = Some(best.response);
        }

        Ok(report)
    }

    /// Fetches complete track details for `track_id` (always via `iphone` route, matching upstream).
    pub async fn track_about(
        &self,
        track_id: u64,
        proxy: Option<&str>,
    ) -> Result<TrackInfo, ShazamError> {
        let url = self
            .endpoints
            .about_track
            .replace("{language}", &self.language)
            .replace("{endpoint_country}", &self.endpoint_country)
            .replace("{track_id}", &track_id.to_string());
        let payload = self
            .http
            .request_json("GET", &url, &self.headers(), None, proxy)
            .await?;
        TrackInfo::parse_with_options(&payload, &self.endpoints, self.strict_sections)
    }

    /// Maps Apple Music track IDs to Shazam track keys via `/services/sd/s/a2st/{country}/{language}/{apple_ids}`.
    pub async fn track_keys_from_apple_ids(
        &self,
        apple_ids: &[u64],
        proxy: Option<&str>,
    ) -> Result<HashMap<String, String>, ShazamError> {
        if apple_ids.is_empty() {
            return Err(ShazamError::BadAppleIds("No Apple ids given".into()));
        }
        let joined = apple_ids
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(",");
        let url = self
            .endpoints
            .apple_ids_to_track_keys
            .replace("{country}", &self.endpoint_country)
            .replace("{language}", &self.language)
            .replace("{apple_ids}", &joined);
        let payload = self
            .http
            .request_text(&url, APPLE_TO_SHAZAM_CONTENT_TYPE, &self.headers(), &[], proxy)
            .await?;
        parse_apple_to_shazam_keys(&payload)
    }

    /// Searches Apple's iTunes index, resolves each Apple track ID individually to preserve Apple's
    /// ordering (preventing Shazam batch canonicalization from scrambling IDs), deduplicates shared
    /// Shazam track keys, and fetches full `TrackInfo` for each unique track.
    pub async fn search_tracks_via_itunes(
        &self,
        query: &str,
        limit: u32,
        proxy: Option<&str>,
    ) -> Result<Vec<TrackInfo>, ShazamError> {
        if !(1..=ITUNES_SEARCH_MAX_LIMIT).contains(&limit) {
            return Err(ShazamError::InvalidArgument(format!(
                "`limit` must be from 1 to {ITUNES_SEARCH_MAX_LIMIT}, got {limit}"
            )));
        }

        let params = vec![
            ("term", query.to_string()),
            ("entity", "song".to_string()),
            ("limit", limit.to_string()),
            ("country", self.endpoint_country.clone()),
        ];
        let empty_headers = HeaderList::new();
        let payload = self
            .http
            .request_text(
                &self.endpoints.itunes_search,
                ITUNES_SEARCH_CONTENT_TYPE,
                &empty_headers,
                &params,
                proxy,
            )
            .await?;
        let apple_ids = parse_itunes_track_ids(&payload)?;
        if apple_ids.is_empty() {
            return Ok(Vec::new());
        }

        // One Apple ID per mapping call (concurrent, fail-fast) to match upstream `api.py`:
        // batching canonicalizes keys to IDs Shazam stores rather than the IDs requested.
        let mappings = try_join_all(
            apple_ids
                .iter()
                .map(|&apple_id| async move {
                    let map = self.track_keys_from_apple_ids(&[apple_id], proxy).await?;
                    Ok::<_, ShazamError>((apple_id, map))
                }),
        )
        .await?;

        let mut seen = HashSet::new();
        let mut unique_keys = Vec::new();
        for (apple_id, mapping) in mappings {
            if let Some(key_str) = mapping.get(&apple_id.to_string()) {
                let parsed_key = key_str.parse::<u64>().map_err(|_| {
                    ShazamError::BadParseData(format!("Invalid Shazam track key {key_str:?}"))
                })?;
                if seen.insert(parsed_key) {
                    unique_keys.push(parsed_key);
                }
            }
        }

        try_join_all(
            unique_keys
                .into_iter()
                .map(|track_key| self.track_about(track_key, proxy)),
        )
        .await
    }

    /// Fetches the YouTube video metadata Shazam associates with `link` (`track.youtube_link`).
    /// Validates that `link` belongs to an official Shazam HTTPS origin (or the configured endpoint origin).
    pub async fn get_youtube_data(
        &self,
        link: &str,
        proxy: Option<&str>,
    ) -> Result<YoutubeData, ShazamError> {
        self.validate_youtube_metadata_url(link)?;
        let payload = self
            .http
            .request_json("GET", link, &self.headers(), None, proxy)
            .await?;
        YoutubeData::from_value(&payload)
    }

    fn validate_youtube_metadata_url(&self, link: &str) -> Result<(), ShazamError> {
        let parsed = reqwest::Url::parse(link)
            .map_err(|e| ShazamError::InvalidArgument(format!("Invalid Shazam YouTube URL: {e}")))?;
        let host = parsed
            .host_str()
            .unwrap_or("")
            .trim_end_matches('.')
            .to_ascii_lowercase();
        let is_official_shazam = parsed.scheme() == "https"
            && (host == "shazam.com" || host.ends_with(".shazam.com"));
        let matches_configured_origin = reqwest::Url::parse(&self.endpoints.locations)
            .ok()
            .is_some_and(|ep| {
                ep.scheme() == parsed.scheme()
                    && ep.host_str() == parsed.host_str()
                    && ep.port_or_known_default() == parsed.port_or_known_default()
            });
        if !is_official_shazam && !matches_configured_origin {
            return Err(ShazamError::InvalidArgument(format!(
                "Refusing untrusted YouTube metadata URL host: {host}"
            )));
        }
        Ok(())
    }

    /// Top 200 Shazam tracks worldwide.
    pub async fn top_world_tracks(
        &self,
        limit: Option<usize>,
        offset: usize,
        proxy: Option<&str>,
    ) -> Result<Vec<ChartTrack>, ShazamError> {
        self.fetch_chart(&self.endpoints.top_world_tracks, limit, offset, proxy)
            .await
    }

    /// Top 200 Shazam tracks in a country (ISO alpha-2 code resolved via `GeoService`).
    pub async fn top_country_tracks(
        &self,
        country_code: &str,
        limit: Option<usize>,
        offset: usize,
        proxy: Option<&str>,
    ) -> Result<Vec<ChartTrack>, ShazamError> {
        let slug = self
            .geo
            .country_url_name(country_code, &self.headers(), proxy)
            .await?;
        let url = self
            .endpoints
            .top_country_tracks
            .replace("{country}", &slug);
        self.fetch_chart(&url, limit, offset, proxy).await
    }

    /// Top 50 Shazam tracks in a city (`country_code` + `city_name` resolved via `GeoService`).
    pub async fn top_city_tracks(
        &self,
        country_code: &str,
        city_name: &str,
        limit: Option<usize>,
        offset: usize,
        proxy: Option<&str>,
    ) -> Result<Vec<ChartTrack>, ShazamError> {
        let headers = self.headers();
        let city_slug = self
            .geo
            .city_url_name(country_code, city_name, &headers, proxy)
            .await?;
        let country_slug = self
            .geo
            .country_url_name(country_code, &headers, proxy)
            .await?;
        let url = self
            .endpoints
            .top_city_tracks
            .replace("{country}", &country_slug)
            .replace("{city}", &city_slug);
        self.fetch_chart(&url, limit, offset, proxy).await
    }

    /// Top worldwide tracks in one genre.
    pub async fn top_world_genre_tracks(
        &self,
        genre: GenreMusic,
        limit: Option<usize>,
        offset: usize,
        proxy: Option<&str>,
    ) -> Result<Vec<ChartTrack>, ShazamError> {
        let url = self
            .endpoints
            .top_world_genre_tracks
            .replace("{genre}", genre.as_str());
        self.fetch_chart(&url, limit, offset, proxy).await
    }

    /// Top country tracks in one genre.
    pub async fn top_country_genre_tracks(
        &self,
        country_code: &str,
        genre: GenreMusic,
        limit: Option<usize>,
        offset: usize,
        proxy: Option<&str>,
    ) -> Result<Vec<ChartTrack>, ShazamError> {
        let slug = self
            .geo
            .country_url_name(country_code, &self.headers(), proxy)
            .await?;
        let url = self
            .endpoints
            .top_country_genre_tracks
            .replace("{country}", &slug)
            .replace("{genre}", genre.as_str());
        self.fetch_chart(&url, limit, offset, proxy).await
    }

    async fn fetch_chart(
        &self,
        url: &str,
        limit: Option<usize>,
        offset: usize,
        proxy: Option<&str>,
    ) -> Result<Vec<ChartTrack>, ShazamError> {
        let payload = self
            .http
            .request_text(url, CHART_CONTENT_TYPE, &self.headers(), &[], proxy)
            .await?;
        let tracks = parse_chart_csv(&payload)?;
        let iter = tracks.into_iter().skip(offset);
        Ok(match limit {
            Some(n) => iter.take(n).collect(),
            None => iter.collect(),
        })
    }
}

fn validate_max_skew(max_skew: Option<f64>) -> Result<(), ShazamError> {
    if let Some(v) = max_skew {
        if v.is_nan() || v <= 0.0 {
            return Err(ShazamError::InvalidArgument(format!(
                "max_skew={v}: must be above 0, or None to keep every answer"
            )));
        }
    }
    Ok(())
}

pub fn window_warning(seconds: u32) -> Option<String> {
    if seconds >= NO_MATCH_WINDOW_SECONDS {
        Some(format!(
            "segment_duration_seconds={seconds}: Shazam returns no matches for a window of {NO_MATCH_WINDOW_SECONDS} s or more, use {WINDOW_SECONDS}"
        ))
    } else if seconds != WINDOW_SECONDS {
        Some(format!(
            "segment_duration_seconds={seconds}: Shazam clients send a {WINDOW_SECONDS} s window, keep it unless you measured another"
        ))
    } else {
        None
    }
}
