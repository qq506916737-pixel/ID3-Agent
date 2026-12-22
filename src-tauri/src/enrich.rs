use crate::{
    audio::{self, Song, Tags},
    matching::{self, Candidate, Resolution},
    providers::{self, items, request, request_artwork_bytes, text, Network, Settings},
    semantic, spotify,
};
use base64::{engine::general_purpose::STANDARD as BASE64_STD, Engine};
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value as V;
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    sync::{LazyLock, Mutex},
};

/// Returns true if `text` contains at least one LRC timestamp tag like `[00:12.34]` or `[02:45]`.
pub fn is_synced_lrc(text: &str) -> bool {
    static LRC_TS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[\d{2}:\d{2}(?:\.\d{1,3})?\]").unwrap());
    LRC_TS.is_match(text)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldCandidate {
    pub value: String,
    pub source: String,
    pub tier: String,
    pub weight: u8,
    pub note: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct FieldDecision {
    pub field: String,
    pub label: String,
    pub frame_id: String,
    pub value: String,
    pub previous_value: String,
    pub source: String,
    pub tier: String,
    pub weight: u8,
    pub action: String,
    pub candidates: Vec<FieldCandidate>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PivotTrace {
    pub isrc_queried: String,
    pub mb_recording_id: String,
    pub mb_release_id: String,
    pub mb_release_group_id: String,
    pub mb_artist_id: String,
    pub localized_artist: String,
    pub deezer_track_id: String,
    pub deezer_title: String,
    pub deezer_album: String,
    pub deezer_cover_url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spotify: Option<spotify::SpotifyTrace>,
    pub e1_locked: bool,
    pub cover_source: String,
    pub cover_url: String,
    pub cover_bytes: usize,
    pub lyrics_source: String,
    pub lyrics_synced: bool,
    pub lyrics_lines: usize,
    pub cluster_album: String,
    pub cluster_siblings: usize,
    pub distance_score: f64,
    pub margin_score: f64,
}

pub struct FullResolution {
    pub resolution: Resolution,
    pub cover_bytes: Option<Vec<u8>>,
    pub fields_updated: usize,
}

#[derive(Default)]
struct FolderInfo {
    sibling_count: usize,
    consensus_album: Option<String>,
    consensus_artist: Option<String>,
}

/// Shared batch-level directory/album cluster context (Picard Cluster / SongKong Albunack style).
#[derive(Default)]
pub struct FolderClusters {
    folders: HashMap<String, FolderInfo>,
    live_votes: Mutex<HashMap<String, HashMap<String, usize>>>,
}

fn folder_key(song_path: &str) -> String {
    Path::new(song_path)
        .parent()
        .map(|p| p.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

impl FolderClusters {
    pub fn from_songs(songs: &[Song]) -> Self {
        let mut by_dir: HashMap<String, Vec<&Song>> = HashMap::new();
        for s in songs {
            let k = folder_key(&s.path);
            if !k.is_empty() {
                by_dir.entry(k).or_default().push(s);
            }
        }
        let mut folders = HashMap::new();
        for (dir, list) in by_dir {
            let sibling_count = list.len();
            let mut album_counts: BTreeMap<String, (usize, String)> = BTreeMap::new();
            let mut artist_counts: BTreeMap<String, (usize, String)> = BTreeMap::new();
            let mut album_tagged = 0usize;
            let mut artist_tagged = 0usize;
            for s in &list {
                let alb = s.tags.album.trim();
                if !alb.is_empty() {
                    let nk = matching::norm(alb);
                    if !nk.is_empty() {
                        album_tagged += 1;
                        let e = album_counts.entry(nk).or_insert((0, alb.to_string()));
                        e.0 += 1;
                    }
                }
                let art = if !s.tags.album_artist.trim().is_empty() {
                    s.tags.album_artist.trim()
                } else {
                    s.tags.artist.trim()
                };
                if !art.is_empty() {
                    let nk = matching::norm(art);
                    if !nk.is_empty() {
                        artist_tagged += 1;
                        let e = artist_counts.entry(nk).or_insert((0, art.to_string()));
                        e.0 += 1;
                    }
                }
            }
            let consensus_album = if sibling_count >= 2 && album_tagged >= 2 {
                album_counts
                    .into_values()
                    .max_by_key(|(cnt, _)| *cnt)
                    .filter(|(cnt, _)| *cnt * 10 >= album_tagged * 6)
                    .map(|(_, name)| name)
            } else {
                None
            };
            let consensus_artist = if sibling_count >= 2 && artist_tagged >= 2 {
                artist_counts
                    .into_values()
                    .max_by_key(|(cnt, _)| *cnt)
                    .filter(|(cnt, _)| *cnt * 10 >= artist_tagged * 6)
                    .map(|(_, name)| name)
            } else {
                None
            };
            folders.insert(
                dir,
                FolderInfo {
                    sibling_count,
                    consensus_album,
                    consensus_artist,
                },
            );
        }
        Self {
            folders,
            live_votes: Mutex::new(HashMap::new()),
        }
    }

    fn summary(&self, song: &Song) -> (usize, Option<String>, Option<String>) {
        let k = folder_key(&song.path);
        match self.folders.get(&k) {
            Some(info) => (
                info.sibling_count,
                info.consensus_album.clone(),
                info.consensus_artist.clone(),
            ),
            None => (1, None, None),
        }
    }

    fn release_votes(&self, song: &Song, rel_key: &str) -> usize {
        if rel_key.is_empty() {
            return 0;
        }
        let k = folder_key(&song.path);
        self.live_votes
            .lock()
            .unwrap()
            .get(&k)
            .and_then(|m| m.get(rel_key).copied())
            .unwrap_or(0)
    }

    fn record_vote(&self, song: &Song, rel_key: &str) {
        if rel_key.is_empty() {
            return;
        }
        let k = folder_key(&song.path);
        if k.is_empty() {
            return;
        }
        let mut guard = self.live_votes.lock().unwrap();
        *guard
            .entry(k)
            .or_default()
            .entry(rel_key.to_string())
            .or_insert(0) += 1;
    }
}

pub fn normalize_isrc(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if cleaned.len() == 12
        && cleaned[0..2].chars().all(|c| c.is_ascii_alphabetic())
        && cleaned[5..12].chars().all(|c| c.is_ascii_digit())
    {
        cleaned
    } else {
        String::new()
    }
}

pub fn is_mb_uuid(s: &str) -> bool {
    let t = s.trim();
    t.len() == 36
        && t.chars().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{4E00}'..='\u{9FFF}').contains(&c) || ('\u{3400}'..='\u{4DBF}').contains(&c)
    })
}

/// Selects official localized artist display name from MusicBrainz `artist-credit` + `aliases`
/// according to user's configured country (`HK`/`TW` Traditional, `CN`/`SG` Simplified, `JP` Japanese, `US`/`GB` English/Primary).
pub fn pick_localized_mb_artist(artist_credit: &[V], country: &str) -> String {
    if artist_credit.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for item in artist_credit {
        let credit_name = text(&item["name"]);
        let join = item["joinphrase"].as_str().unwrap_or("");
        let artist_obj = &item["artist"];
        let primary_name = text(&artist_obj["name"]);
        let aliases = items(&artist_obj["aliases"]);

        let chosen = select_single_artist_alias(
            if !credit_name.is_empty() {
                &credit_name
            } else {
                &primary_name
            },
            &primary_name,
            aliases,
            country,
        );
        out.push_str(&chosen);
        out.push_str(join);
    }
    out.trim().to_string()
}

fn select_single_artist_alias(
    credit_name: &str,
    primary_name: &str,
    aliases: &[V],
    country: &str,
) -> String {
    let want_zh_hant = matches!(country, "HK" | "TW");
    let want_zh_hans = matches!(country, "CN" | "SG");
    let want_ja = country == "JP";

    if want_zh_hant || want_zh_hans {
        if has_cjk(primary_name) {
            return if want_zh_hans {
                simplecc::dicts::T2S.replace_all(primary_name)
            } else {
                primary_name.to_string()
            };
        }
        let mut best: Option<(i32, String)> = None;
        for al in aliases {
            if al["ended"] == true {
                continue;
            }
            let name = text(&al["name"]);
            if name.is_empty() {
                continue;
            }
            let locale = text(&al["locale"]).to_lowercase();
            let is_primary = al["primary"] == true;
            let mut sc = 0i32;
            if want_zh_hant {
                if locale.starts_with("zh_hk") || locale.starts_with("zh_tw") || locale.contains("hant") {
                    sc += 50;
                } else if locale.starts_with("zh") || locale.starts_with("yue") {
                    sc += 35;
                } else if has_cjk(&name) {
                    sc += 20;
                }
            } else if locale.starts_with("zh_cn")
                || locale.starts_with("zh_sg")
                || locale.contains("hans")
            {
                sc += 50;
            } else if locale.starts_with("zh") {
                sc += 35;
            } else if has_cjk(&name) {
                sc += 20;
            }
            if sc == 0 {
                continue;
            }
            if is_primary {
                sc += 10;
            }
            if text(&al["type"]).contains("Artist name") {
                sc += 5;
            }
            if best.as_ref().is_none_or(|(b, _)| sc > *b) {
                let localized = if want_zh_hans && locale != "zh_cn" && !locale.contains("hans") {
                    simplecc::dicts::T2S.replace_all(&name)
                } else {
                    name
                };
                best = Some((sc, localized));
            }
        }
        if let Some((_, found)) = best {
            return found;
        }
    } else if want_ja {
        for al in aliases {
            let locale = text(&al["locale"]).to_lowercase();
            let name = text(&al["name"]);
            if !name.is_empty() && locale.starts_with("ja") && al["primary"] == true {
                return name;
            }
        }
    }
    credit_name.to_string()
}

struct MbHydration {
    recording_id: String,
    artist_id: String,
    localized_artist: String,
    isrcs: Vec<String>,
    composers: Vec<String>,
    lyricists: Vec<String>,
    remixers: Vec<String>,
    releases: Vec<Candidate>,
}

fn extract_mb_recording_hydration(doc: &V, country: &str) -> MbHydration {
    let rec_id = text(&doc["id"]);
    let ac = items(&doc["artist-credit"]);
    let localized_artist = pick_localized_mb_artist(ac, country);
    let artist_id = ac
        .first()
        .map(|a| text(&a["artist"]["id"]))
        .unwrap_or_default();
    let isrcs: Vec<String> = items(&doc["isrcs"])
        .iter()
        .map(|v| normalize_isrc(&text(v)))
        .filter(|s| !s.is_empty())
        .collect();

    let mut composers = Vec::new();
    let mut lyricists = Vec::new();
    let mut remixers = Vec::new();
    let push_unique = |vec: &mut Vec<String>, name: String| {
        let t = name.trim().to_string();
        if !t.is_empty() && !vec.iter().any(|x| matching::norm(x) == matching::norm(&t)) {
            vec.push(t);
        }
    };

    for rel in items(&doc["relations"]) {
        let rtype = text(&rel["type"]).to_lowercase();
        let target_type = text(&rel["target-type"]).to_lowercase();
        if target_type == "artist" {
            let aname = select_single_artist_alias(
                &text(&rel["artist"]["name"]),
                &text(&rel["artist"]["name"]),
                items(&rel["artist"]["aliases"]),
                country,
            );
            if rtype == "composer" || rtype == "writer" {
                push_unique(&mut composers, aname);
            } else if rtype == "lyricist" || rtype == "librettist" {
                push_unique(&mut lyricists, aname);
            } else if rtype == "remixer" || rtype == "mix" {
                push_unique(&mut remixers, aname);
            }
        } else if target_type == "work" {
            for wrel in items(&rel["work"]["relations"]) {
                let wtype = text(&wrel["type"]).to_lowercase();
                if text(&wrel["target-type"]).eq_ignore_ascii_case("artist") {
                    let aname = select_single_artist_alias(
                        &text(&wrel["artist"]["name"]),
                        &text(&wrel["artist"]["name"]),
                        items(&wrel["artist"]["aliases"]),
                        country,
                    );
                    if wtype == "composer" || wtype == "writer" {
                        push_unique(&mut composers, aname);
                    } else if wtype == "lyricist" || wtype == "librettist" {
                        push_unique(&mut lyricists, aname);
                    } else if wtype == "remixer" {
                        push_unique(&mut remixers, aname);
                    }
                }
            }
        }
    }

    // Parse release candidates from this hydrated recording
    let wrapped = serde_json::json!({ "recordings": [doc.clone()] });
    let mut releases = providers::mb_rows(&wrapped);
    let comp_str = composers.join(" / ");
    let lyr_str = lyricists.join(" / ");
    let rmx_str = remixers.join(" / ");
    let first_isrc = isrcs.first().cloned().unwrap_or_default();
    for c in &mut releases {
        c.rank = 150;
        if !localized_artist.is_empty() {
            c.tags.artist = localized_artist.clone();
        }
        if c.tags.composer.is_empty() && !comp_str.is_empty() {
            c.tags.composer = comp_str.clone();
        }
        if c.tags.lyricist.is_empty() && !lyr_str.is_empty() {
            c.tags.lyricist = lyr_str.clone();
        }
        if c.tags.remixer.is_empty() && !rmx_str.is_empty() {
            c.tags.remixer = rmx_str.clone();
        }
        if c.tags.isrc.is_empty() && !first_isrc.is_empty() {
            c.tags.isrc = first_isrc.clone();
        }
    }

    MbHydration {
        recording_id: rec_id,
        artist_id,
        localized_artist,
        isrcs,
        composers,
        lyricists,
        remixers,
        releases,
    }
}

struct DeezerHit {
    track_id: String,
    candidate: Candidate,
}

async fn query_deezer_isrc(
    net: &Network,
    client: &Client,
    isrc: &str,
) -> Option<DeezerHit> {
    if isrc.is_empty() {
        return None;
    }
    let url = format!("https://api.deezer.com/track/isrc:{isrc}");
    let doc = request(client.get(&url), &net.deezer, 300, true).await.ok()?;
    if doc.get("error").is_some() {
        return None;
    }
    let track_id = text(&doc["id"]);
    let title = text(&doc["title"]);
    let artist = text(&doc["artist"]["name"]);
    if track_id.is_empty() || title.is_empty() {
        return None;
    }
    let dur_ms = doc["duration"].as_u64().unwrap_or(0) * 1000;
    let album = text(&doc["album"]["title"]);
    let album_id = text(&doc["album"]["id"]);
    let cover_url = {
        let xl = text(&doc["album"]["cover_xl"]);
        if !xl.is_empty() {
            xl
        } else {
            text(&doc["album"]["cover_big"])
        }
    };
    let track_pos = doc["track_position"]
        .as_u64()
        .filter(|&n| n > 0)
        .map(|n| n.to_string())
        .unwrap_or_default();
    let disc_pos = doc["disk_number"]
        .as_u64()
        .filter(|&n| n > 0)
        .map(|n| n.to_string())
        .unwrap_or_default();
    let date = text(&doc["release_date"]);
    let bpm = doc["bpm"]
        .as_f64()
        .filter(|b| (30.0..=260.0).contains(b))
        .map(|b| format!("{}", b.round() as u32))
        .unwrap_or_default();

    let cand = Candidate {
        source: "Deezer (ISRC)".into(),
        url: text(&doc["link"]),
        ms: dur_ms,
        album_id,
        recording: format!("deezer:{track_id}"),
        artwork_url: cover_url,
        acoustic: true,
        rank: 165,
        reason: format!("ISRC {isrc} 精确回查命中"),
        tags: Tags {
            title,
            artist,
            album,
            track: track_pos,
            disc: disc_pos,
            date,
            bpm,
            isrc: isrc.to_string(),
            media_format: "Digital Media".into(),
            ..Default::default()
        },
    };
    Some(DeezerHit {
        track_id,
        candidate: cand,
    })
}

async fn query_mb_pivot(
    net: &Network,
    client: &Client,
    song: &Song,
    country: &str,
    isrc: &str,
    initial_mbid: &str,
) -> Option<MbHydration> {
    let mut rec_id = if is_mb_uuid(initial_mbid) {
        initial_mbid.to_string()
    } else {
        String::new()
    };

    if rec_id.is_empty() && !isrc.is_empty() {
        let url = format!("https://musicbrainz.org/ws/2/isrc/{isrc}");
        let req = client
            .get(&url)
            .query(&[("fmt", "json"), ("inc", "artists+releases+isrcs")]);
        if let Ok(doc) = request(req, &net.mb, 1100, true).await {
            let rows = providers::mb_rows(&doc);
            if let Some(best) = rows
                .iter()
                .filter(|c| {
                    is_mb_uuid(&c.recording)
                        && (c.ms == 0
                            || song.duration == 0
                            || c.ms.abs_diff(song.duration) <= 5000
                            || song.duration < 45_000)
                })
                .min_by_key(|c| {
                    if c.ms > 0 && song.duration > 0 {
                        c.ms.abs_diff(song.duration)
                    } else {
                        2500
                    }
                })
            {
                rec_id = best.recording.clone();
            }
        }
    }

    if rec_id.is_empty() {
        return None;
    }

    let url = format!("https://musicbrainz.org/ws/2/recording/{rec_id}");
    let req = client.get(&url).query(&[
        ("fmt", "json"),
        (
            "inc",
            "artists+aliases+releases+release-groups+media+isrcs+artist-rels+work-rels+work-level-rels",
        ),
    ]);
    let doc = request(req, &net.mb, 1100, true).await.ok()?;
    Some(extract_mb_recording_hydration(&doc, country))
}

async fn hydrate_mb_release_labels(
    net: &Network,
    client: &Client,
    mb_release_id: &str,
) -> Option<(String, String, String)> {
    if !is_mb_uuid(mb_release_id) {
        return None;
    }
    let url = format!("https://musicbrainz.org/ws/2/release/{mb_release_id}");
    let req = client
        .get(&url)
        .query(&[("fmt", "json"), ("inc", "labels")]);
    let doc = request(req, &net.mb, 1100, true).await.ok()?;
    let barcode = text(&doc["barcode"]);
    let (publisher, cat_no) = items(&doc["label-info"])
        .first()
        .map(|first_li| {
            (
                text(&first_li["label"]["name"]),
                text(&first_li["catalog-number"]),
            )
        })
        .unwrap_or_default();
    if publisher.is_empty() && cat_no.is_empty() && barcode.is_empty() {
        return None;
    }
    Some((publisher, cat_no, barcode))
}

/// Unified weighted release distance scorer (beets + Picard preferred-releases & margin model).
/// Lower distance `0.0..1.0` means closer match.
#[allow(clippy::too_many_arguments)]
pub fn compute_release_distance(
    song: &Song,
    cand: &Candidate,
    locked_title: &str,
    locked_artist: &str,
    locked_mbid: &str,
    locked_isrc: &str,
    country: &str,
    folder_consensus_album: Option<&str>,
    folder_sibling_count: usize,
    folder_votes: usize,
) -> f64 {
    let mut num = 0.0f64;
    let mut den = 0.0f64;

    // 1. ID alignment (weight 5.0)
    let id_dist = if (!locked_mbid.is_empty() && cand.recording == locked_mbid)
        || (!locked_isrc.is_empty() && normalize_isrc(&cand.tags.isrc) == locked_isrc)
    {
        0.0
    } else if cand.acoustic {
        0.10
    } else {
        0.32
    };
    num += 5.0 * id_dist;
    den += 5.0;

    // 2. Track title similarity (weight 3.0)
    let bt_cand = matching::base(&cand.tags.title);
    let bt_lock = matching::base(locked_title);
    let title_dist = if bt_cand.is_empty() || bt_lock.is_empty() {
        0.5
    } else if bt_cand == bt_lock {
        0.0
    } else {
        1.0 - strsim::normalized_levenshtein(&bt_cand, &bt_lock)
    };
    num += 3.0 * title_dist;
    den += 3.0;

    // 3. Artist compatibility (weight 3.0)
    let artist_dist = if matching::artists_compatible(&cand.tags.artist, locked_artist) {
        0.0
    } else if matching::is_cross_script_pair(&cand.tags.artist, locked_artist) {
        0.22
    } else {
        0.85
    };
    num += 3.0 * artist_dist;
    den += 3.0;

    // 4. Track duration penalty (weight 2.0)
    let dur_dist = if cand.ms == 0 || song.duration == 0 {
        0.45
    } else {
        (cand.ms.abs_diff(song.duration) as f64 / 3500.0).min(1.0)
    };
    num += 2.0 * dur_dist;
    den += 2.0;

    // 5. Album hint & folder consensus fit (weight 2.5)
    let hint_album = if !song.tags.album.trim().is_empty() {
        Some(song.tags.album.trim())
    } else {
        folder_consensus_album
    };
    let album_dist = if cand.tags.album.trim().is_empty() {
        0.75
    } else if let Some(h) = hint_album {
        if matching::album_fit(h, &cand.tags.album) {
            0.0
        } else {
            0.78
        }
    } else {
        0.20
    };
    num += 2.5 * album_dist;
    den += 2.5;

    // 6. Preferred release type (Picard preferred releases, weight 1.2)
    let expected = matching::expected_versions(song);
    let rtype = cand.tags.release_type.to_lowercase();
    let alb_lower = cand.tags.album.to_lowercase();
    let is_comp = cand.tags.compilation == "1"
        || rtype.contains("compilation")
        || alb_lower.contains("greatest hits")
        || alb_lower.contains("精选")
        || alb_lower.contains("精選");
    let is_live = matching::album_live(&cand.tags.album);
    let type_dist = if is_live && !expected.contains("live") {
        0.80
    } else if is_comp
        && !song
            .tags
            .album
            .to_lowercase()
            .contains("精")
    {
        0.48
    } else if rtype == "album" {
        0.0
    } else if rtype == "ep" {
        0.12
    } else if rtype == "single" {
        0.24
    } else {
        0.18
    };
    num += 1.2 * type_dist;
    den += 1.2;

    // 7. Release country preference (weight 0.8)
    let rc = cand.tags.release_country.to_uppercase();
    let country_dist = if rc.is_empty() {
        0.22
    } else if rc == country || rc == "XW" {
        0.0
    } else if matches!(country, "HK" | "TW" | "CN" | "SG")
        && matches!(rc.as_str(), "HK" | "TW" | "CN" | "SG")
    {
        0.12
    } else {
        0.32
    };
    num += 0.8 * country_dist;
    den += 0.8;

    // 8. Folder / album cluster cohesion & track completeness (weight 1.5)
    let total_tracks = cand
        .tags
        .track
        .split_once('/')
        .and_then(|(_, tot)| tot.parse::<usize>().ok())
        .unwrap_or(0);
    let has_valid_track = audio::valid_track(&cand.tags.track);
    let cluster_dist = if folder_votes > 0 {
        0.0
    } else if folder_sibling_count >= 3 && total_tracks == folder_sibling_count {
        0.04
    } else if has_valid_track {
        0.18
    } else {
        0.55
    };
    num += 1.5 * cluster_dist;
    den += 1.5;

    (num / den).clamp(0.0, 1.0)
}

struct LyricsHit {
    text: String,
    source: String,
    synced: bool,
    weight: u8,
}

#[allow(clippy::too_many_arguments)]
async fn fetch_best_lyrics(
    net: &Network,
    client: &Client,
    song: &Song,
    title: &str,
    artist: &str,
    album: &str,
    shazam_lyrics: &str,
    spotify_lyrics: Option<(&str, bool)>,
) -> Option<LyricsHit> {
    let local_lyrics = song.tags.lyrics.trim();
    let local_is_synced = is_synced_lrc(local_lyrics);

    let dur_sec = (song.duration + 500) / 1000;
    let clean_title = matching::plain(title);
    if !clean_title.is_empty() && !artist.is_empty() && (15..=1200).contains(&dur_sec) {
        // 1. Direct LRCLIB /api/get
        let mut q = vec![
            ("track_name", clean_title.as_str()),
            ("artist_name", artist),
        ];
        let dur_str = dur_sec.to_string();
        q.push(("duration", dur_str.as_str()));
        if !album.is_empty() {
            q.push(("album_name", album));
        }
        let req = client.get("https://lrclib.net/api/get").query(&q);
        if let Ok(doc) = request(req, &net.lrclib, 300, false).await {
            if let Some(hit) = parse_lrclib_item(&doc, song.duration) {
                if hit.synced || !local_is_synced {
                    return Some(hit);
                }
            }
        }
        // 2. Fallback LRCLIB /api/search by track_name + artist_name with strict ±2.5s duration check
        let sreq = client.get("https://lrclib.net/api/search").query(&[
            ("track_name", clean_title.as_str()),
            ("artist_name", artist),
        ]);
        if let Ok(arr) = request(sreq, &net.lrclib, 300, false).await {
            if let Some(list) = arr.as_array() {
                let mut best: Option<LyricsHit> = None;
                for item in list.iter().take(10) {
                    let t_ok = matching::titles_compatible(&text(&item["trackName"]), &clean_title);
                    if !t_ok {
                        continue;
                    }
                    if let Some(hit) = parse_lrclib_item(item, song.duration) {
                        if best.as_ref().is_none_or(|b| hit.weight > b.weight) {
                            best = Some(hit);
                        }
                    }
                }
                if let Some(hit) = best {
                    if hit.synced || !local_is_synced {
                        return Some(hit);
                    }
                }
            }
        }
    }

    if let Some((sp_text, sp_synced)) = spotify_lyrics {
        let trimmed = sp_text.trim();
        if !trimmed.is_empty() && (sp_synced || !local_is_synced) {
            return Some(LyricsHit {
                text: trimmed.to_string(),
                source: if sp_synced {
                    "SpotAPI-Rust (同步 LRC)".into()
                } else {
                    "SpotAPI-Rust (纯文本)".into()
                },
                synced: sp_synced,
                weight: if sp_synced { 90 } else { 80 },
            });
        }
    }

    if !local_is_synced && !shazam_lyrics.trim().is_empty() {
        return Some(LyricsHit {
            text: shazam_lyrics.trim().to_string(),
            source: "ShazamIO-Rust".into(),
            synced: false,
            weight: 78,
        });
    }

    if !local_lyrics.is_empty() {
        return Some(LyricsHit {
            text: local_lyrics.to_string(),
            source: "原文件内嵌歌词".into(),
            synced: local_is_synced,
            weight: if local_is_synced { 84 } else { 55 },
        });
    }
    None
}

fn parse_lrclib_item(doc: &V, song_dur_ms: u64) -> Option<LyricsHit> {
    let item_dur_ms = (doc["duration"].as_f64()? * 1000.0).round() as u64;
    if song_dur_ms > 0 && item_dur_ms > 0 && item_dur_ms.abs_diff(song_dur_ms) > 2500 {
        return None;
    }
    let synced = doc["syncedLyrics"]
        .as_str()
        .map(str::trim)
        .unwrap_or("");
    if !synced.is_empty() {
        return Some(LyricsHit {
            text: synced.to_string(),
            source: "LRCLIB (同步 LRC)".into(),
            synced: true,
            weight: 91,
        });
    }
    let plain = doc["plainLyrics"].as_str().map(str::trim).unwrap_or("");
    if !plain.is_empty() {
        return Some(LyricsHit {
            text: plain.to_string(),
            source: "LRCLIB (纯文本)".into(),
            synced: false,
            weight: 81,
        });
    }
    None
}

struct CoverHit {
    bytes: Option<Vec<u8>>,
    source: String,
    url: String,
    weight: u8,
    summary: String,
    data_url: String,
}

async fn fetch_best_cover(
    net: &Network,
    client: &Client,
    song: &Song,
    candidates: Vec<(String, String, u8)>,
) -> Option<CoverHit> {
    let local_weight = if song.cover.present {
        if song.cover.width >= 500 && song.cover.height >= 500 {
            72u8
        } else {
            55u8
        }
    } else {
        0u8
    };

    let mut ordered = candidates;
    ordered.sort_by_key(|(_, _, w)| std::cmp::Reverse(*w));
    let mut tried = Vec::new();

    for (source, url, weight) in ordered {
        if url.is_empty() || weight <= local_weight || tried.contains(&url) {
            continue;
        }
        tried.push(url.clone());
        if let Ok(bytes) = request_artwork_bytes(client, &net.caa, 250, &url).await {
            let (w, h) = audio::image_dimensions(&bytes);
            let mime = if bytes.starts_with(b"\x89PNG") {
                "image/png"
            } else {
                "image/jpeg"
            };
            let dim = if w > 0 && h > 0 {
                format!("{w}×{h}")
            } else {
                "图像".into()
            };
            let summary = format!("{dim} · {mime} · {:.1} KB", bytes.len() as f64 / 1024.0);
            let data_url = format!("data:{mime};base64,{}", BASE64_STD.encode(&bytes));
            return Some(CoverHit {
                bytes: Some(bytes),
                source,
                url,
                weight,
                summary,
                data_url,
            });
        }
    }

    if song.cover.present {
        let dim = if song.cover.width > 0 && song.cover.height > 0 {
            format!("{}×{}", song.cover.width, song.cover.height)
        } else {
            "图像".into()
        };
        return Some(CoverHit {
            bytes: None,
            source: "保留原文件封面".into(),
            url: String::new(),
            weight: local_weight,
            summary: format!(
                "{dim} · {} · {:.1} KB",
                song.cover.mime,
                song.cover.bytes as f64 / 1024.0
            ),
            data_url: song.cover.data_url.clone(),
        });
    }
    None
}

fn tier_for_weight(w: u8) -> &'static str {
    if w >= 92 {
        "E1"
    } else if w >= 80 {
        "E2"
    } else if w >= 66 {
        "E3"
    } else if w >= 40 {
        "E4"
    } else {
        "E5"
    }
}

struct WeightedPool(HashMap<&'static str, Vec<FieldCandidate>>);

impl WeightedPool {
    fn new() -> Self {
        Self(HashMap::new())
    }

    fn push(&mut self, field: &'static str, value: &str, source: &str, weight: u8, note: &str) {
        let v = value.trim();
        if v.is_empty() || weight < 40 {
            return;
        }
        if field == "track" && !audio::valid_track(v) {
            return;
        }
        let list = self.0.entry(field).or_default();
        if let Some(existing) = list
            .iter_mut()
            .find(|c| c.value == v && c.source == source)
        {
            if weight > existing.weight {
                existing.weight = weight;
                existing.tier = tier_for_weight(weight).into();
            }
            return;
        }
        list.push(FieldCandidate {
            value: v.to_string(),
            source: source.to_string(),
            tier: tier_for_weight(weight).into(),
            weight,
            note: note.to_string(),
        });
    }

    fn decide(&self, field: &'static str, label: &str, frame_id: &str, prev: &str) -> FieldDecision {
        let mut cands = self.0.get(field).cloned().unwrap_or_default();
        cands.sort_by(|a, b| {
            b.weight
                .cmp(&a.weight)
                .then_with(|| b.value.len().cmp(&a.value.len()))
        });
        let prev_clean = prev.trim().to_string();
        if let Some(win) = cands.first() {
            let action = if prev_clean.is_empty() {
                "added"
            } else if win.value == prev_clean {
                if win.tier == "E4" {
                    "kept_local"
                } else {
                    "unchanged"
                }
            } else {
                "updated"
            }
            .to_string();
            FieldDecision {
                field: field.into(),
                label: label.into(),
                frame_id: frame_id.into(),
                value: win.value.clone(),
                previous_value: prev_clean,
                source: win.source.clone(),
                tier: win.tier.clone(),
                weight: win.weight,
                action,
                candidates: cands,
            }
        } else {
            FieldDecision {
                field: field.into(),
                label: label.into(),
                frame_id: frame_id.into(),
                value: String::new(),
                previous_value: prev_clean,
                source: String::new(),
                tier: String::new(),
                weight: 0,
                action: "empty".into(),
                candidates: Vec::new(),
            }
        }
    }
}

pub const FIELD_SPECS: &[(&str, &str, &str)] = &[
    ("title", "歌曲名", "TIT2"),
    ("subtitle", "副标题 / 版本", "TIT3"),
    ("artist", "艺人", "TPE1"),
    ("album", "专辑", "TALB"),
    ("album_artist", "专辑艺人", "TPE2"),
    ("track", "曲号", "TRCK"),
    ("disc", "碟号", "TPOS"),
    ("date", "发行日期", "TDRC"),
    ("original_date", "原始发行日期", "TDOR"),
    ("genre", "流派", "TCON"),
    ("isrc", "ISRC 录音码", "TSRC"),
    ("composer", "作曲", "TCOM"),
    ("lyricist", "作词", "TEXT"),
    ("publisher", "唱片公司 / 厂牌", "TPUB"),
    ("copyright", "版权信息", "TCOP"),
    ("release_country", "发行国家/地区", "TXXX:ReleaseCountry"),
    ("release_type", "发行类型", "TXXX:AlbumType"),
    ("media_format", "媒介格式", "TMED"),
    ("barcode", "条形码 (Barcode)", "TXXX:BARCODE"),
    ("catalog_number", "目录编号", "TXXX:CATALOGNUMBER"),
    ("compilation", "合辑标记", "TCMP"),
    ("bpm", "速度 (BPM)", "TBPM"),
    ("initial_key", "调性", "TKEY"),
    ("language", "语言", "TLAN"),
    ("conductor", "指挥", "TPE3"),
    ("remixer", "混音", "TPE4"),
    ("encoded_by", "编码信息", "TENC"),
    ("comment", "备注", "COMM"),
    ("mb_recording_id", "MusicBrainz Recording ID", "UFID / TXXX"),
    ("mb_release_id", "MusicBrainz Album ID", "TXXX:MBAlbumId"),
    ("mb_release_group_id", "MusicBrainz Release Group ID", "TXXX:MBReleaseGroupId"),
    ("mb_artist_id", "MusicBrainz Artist ID", "TXXX:MBArtistId"),
    ("acoustid_id", "AcoustID 指纹标识", "TXXX:AcoustidId"),
    ("shazam_key", "Shazam Track Key", "TXXX:SHAZAM_TRACK_KEY"),
    ("lyrics", "内嵌歌词", "USLT"),
];

pub fn tag_field_ref<'a>(t: &'a Tags, key: &str) -> &'a str {
    match key {
        "title" => &t.title,
        "subtitle" => &t.subtitle,
        "artist" => &t.artist,
        "album" => &t.album,
        "album_artist" => &t.album_artist,
        "track" => &t.track,
        "disc" => &t.disc,
        "date" => &t.date,
        "original_date" => &t.original_date,
        "genre" => &t.genre,
        "isrc" => &t.isrc,
        "composer" => &t.composer,
        "lyricist" => &t.lyricist,
        "publisher" => &t.publisher,
        "copyright" => &t.copyright,
        "release_country" => &t.release_country,
        "release_type" => &t.release_type,
        "media_format" => &t.media_format,
        "barcode" => &t.barcode,
        "catalog_number" => &t.catalog_number,
        "compilation" => &t.compilation,
        "bpm" => &t.bpm,
        "initial_key" => &t.initial_key,
        "language" => &t.language,
        "conductor" => &t.conductor,
        "remixer" => &t.remixer,
        "encoded_by" => &t.encoded_by,
        "comment" => &t.comment,
        "mb_recording_id" => &t.mb_recording_id,
        "mb_release_id" => &t.mb_release_id,
        "mb_release_group_id" => &t.mb_release_group_id,
        "mb_artist_id" => &t.mb_artist_id,
        "acoustid_id" => &t.acoustid_id,
        "shazam_key" => &t.shazam_key,
        "lyrics" => &t.lyrics,
        _ => "",
    }
}

fn set_tag_field(t: &mut Tags, key: &str, val: String) {
    match key {
        "title" => t.title = val,
        "subtitle" => t.subtitle = val,
        "artist" => t.artist = val,
        "album" => t.album = val,
        "album_artist" => t.album_artist = val,
        "track" => t.track = val,
        "disc" => t.disc = val,
        "date" => t.date = val,
        "original_date" => t.original_date = val,
        "genre" => t.genre = val,
        "isrc" => t.isrc = val,
        "composer" => t.composer = val,
        "lyricist" => t.lyricist = val,
        "publisher" => t.publisher = val,
        "copyright" => t.copyright = val,
        "release_country" => t.release_country = val,
        "release_type" => t.release_type = val,
        "media_format" => t.media_format = val,
        "barcode" => t.barcode = val,
        "catalog_number" => t.catalog_number = val,
        "compilation" => t.compilation = val,
        "bpm" => t.bpm = val,
        "initial_key" => t.initial_key = val,
        "language" => t.language = val,
        "conductor" => t.conductor = val,
        "remixer" => t.remixer = val,
        "encoded_by" => t.encoded_by = val,
        "comment" => t.comment = val,
        "mb_recording_id" => t.mb_recording_id = val,
        "mb_release_id" => t.mb_release_id = val,
        "mb_release_group_id" => t.mb_release_group_id = val,
        "mb_artist_id" => t.mb_artist_id = val,
        "acoustid_id" => t.acoustid_id = val,
        "shazam_key" => t.shazam_key = val,
        "lyrics" => t.lyrics = val,
        _ => {}
    }
}

/// Runs L2 (ID Pivot), L3 (Album Cluster & Weighted Distance), L4 (Cover & Lyrics),
/// and L5 (Field-by-Field Highest-Weight Decision) on top of L1 dual-path adjudication.
pub async fn enrich_and_decide(
    net: &Network,
    client: &Client,
    cfg: &Settings,
    song: &Song,
    mut res: Resolution,
    clusters: Option<&FolderClusters>,
) -> FullResolution {
    let mut pivot = PivotTrace::default();
    let (siblings, folder_album, _folder_artist) = clusters
        .map(|c| c.summary(song))
        .unwrap_or((1, None, None));
    pivot.cluster_siblings = siblings;
    pivot.cluster_album = folder_album.clone().unwrap_or_default();

    let mut wpool = WeightedPool::new();

    // Baseline E4: Seed all valid local tags at weight 48 so valid existing frames are preserved
    // whenever no higher-weighted online authority overrides them.
    for &(key, _, _) in FIELD_SPECS {
        let local_val = tag_field_ref(&song.tags, key);
        if !local_val.trim().is_empty() {
            let local_w = if key == "lyrics" && is_synced_lrc(local_val) {
                84
            } else {
                48
            };
            wpool.push(key, local_val, "本地原 ID3 标签", local_w, "原文件既有字段");
        }
    }

    let usable = matches!(res.status.as_str(), "matched" | "partial")
        && !res.tags.title.trim().is_empty();

    if !usable {
        // Unresolved / failed: keep local tags as highest weight, zero destructive overwrites.
        let mut decisions = Vec::with_capacity(FIELD_SPECS.len() + 1);
        let mut final_tags = Tags::default();
        for &(key, label, frame_id) in FIELD_SPECS {
            let d = wpool.decide(key, label, frame_id, tag_field_ref(&song.tags, key));
            set_tag_field(&mut final_tags, key, d.value.clone());
            decisions.push(d);
        }
        if song.cover.present {
            decisions.push(FieldDecision {
                field: "cover".into(),
                label: "内嵌封面图片".into(),
                frame_id: "APIC".into(),
                value: format!(
                    "{} · {:.1} KB",
                    song.cover.mime,
                    song.cover.bytes as f64 / 1024.0
                ),
                previous_value: format!(
                    "{} · {:.1} KB",
                    song.cover.mime,
                    song.cover.bytes as f64 / 1024.0
                ),
                source: "本地原 ID3 标签".into(),
                tier: "E4".into(),
                weight: 55,
                action: "kept_local".into(),
                candidates: vec![],
            });
        }
        res.pivot = Some(pivot);
        res.field_decisions = decisions;
        return FullResolution {
            resolution: res,
            cover_bytes: None,
            fields_updated: 0,
        };
    }

    // Stage 3A: When Stage 2 emitted a Golden Anchor whose multi-platform catalog lookup was
    // deferred (e.g. decoupled Shazam discovery, Path C YouTube+LLM win, or cross-language merge),
    // query iTunes + MusicBrainz using the clean Golden Anchor (with automatic runner-up fallback).
    let expected_ver_pre = matching::expected_versions(song);
    let pre_dur_tol = if expected_ver_pre.contains("live") {
        5000
    } else {
        3500
    };
    if let Some(anchor_snapshot) = res
        .golden_anchor
        .clone()
        .filter(|a| a.needs_catalog_hydration)
    {
        let mut stage3_pool = Vec::new();
        let mut stage3_notes = Vec::new();
        let clean_q = format!(
            "{} {}",
            anchor_snapshot.primary.artist, anchor_snapshot.primary.title
        )
        .trim()
        .to_string();
        let ct = providers::escaped(&matching::plain(&anchor_snapshot.primary.title));
        let ca = providers::escaped(&anchor_snapshot.primary.artist);
        let mbq = if !ct.is_empty() && !ca.is_empty() {
            format!("recording:\"{ct}\" AND artist:\"{ca}\"")
        } else {
            providers::escaped(&clean_q)
        };
        if !clean_q.is_empty() {
            net.lookup(client, cfg, &clean_q, &mbq, &mut stage3_pool, &mut stage3_notes)
                .await;
        }
        let mut verified_hits = score_stage3_candidates(
            song,
            stage3_pool,
            &anchor_snapshot.primary.title,
            &anchor_snapshot.primary.artist,
            pre_dur_tol,
        );

        // Runner-up fallback: if primary Golden Anchor yielded zero duration-valid catalog hits
        // and Stage 2 recorded a plausible runner-up anchor, verify the runner-up against platforms.
        if verified_hits.is_empty() {
            if let Some(alt) = &anchor_snapshot.runner_up {
                let alt_q = format!("{} {}", alt.artist, alt.title).trim().to_string();
                let at = providers::escaped(&matching::plain(&alt.title));
                let aa = providers::escaped(&alt.artist);
                let alt_mbq = if !at.is_empty() && !aa.is_empty() {
                    format!("recording:\"{at}\" AND artist:\"{aa}\"")
                } else {
                    providers::escaped(&alt_q)
                };
                if !alt_q.is_empty() {
                    let mut alt_pool = Vec::new();
                    let mut alt_notes = Vec::new();
                    net.lookup(client, cfg, &alt_q, &alt_mbq, &mut alt_pool, &mut alt_notes)
                        .await;
                    let alt_verified = score_stage3_candidates(
                        song,
                        alt_pool,
                        &alt.title,
                        &alt.artist,
                        pre_dur_tol,
                    );
                    if !alt_verified.is_empty() {
                        verified_hits = alt_verified;
                        stage3_notes.extend(alt_notes);
                        res.tags.title = alt.title.clone();
                        if !alt.artist.is_empty() {
                            res.tags.artist = alt.artist.clone();
                        }
                        if !alt.remixer.is_empty() {
                            res.tags.remixer = alt.remixer.clone();
                        }
                        if !alt.isrc.is_empty() {
                            res.tags.isrc = alt.isrc.clone();
                        }
                        if let Some(ga) = res.golden_anchor.as_mut() {
                            ga.primary = alt.clone();
                            ga.platform_fallback_used = true;
                        }
                        res.notes.push(format!(
                            "黄金锚点 · 主锚点在音乐平台无时长匹配，自动回退备选锚点「{} - {}」核验通过",
                            alt.title, alt.artist
                        ));
                    }
                }
            }
        }

        for n in stage3_notes {
            if !res.notes.contains(&n) {
                res.notes.push(n);
            }
        }
        for c in verified_hits {
            if !res
                .evidence
                .iter()
                .any(|e| e.url == c.url && e.tags.title == c.tags.title && e.tags.album == c.tags.album)
            {
                res.evidence.push(c);
            }
        }

        // Anti-hallucination guard for pure LLM semantic win: if Path C was the ONLY source and
        // had no YouTube Topic duration match AND Stage 3 music platforms found zero duration-valid
        // candidates, refuse to overwrite the MP3 with an unverified LLM guess.
        let semantic_only = res
            .adjudication
            .as_ref()
            .is_some_and(|a| a.winner == "semantic_yt_llm");
        let has_yt_topic_dur = res.semantic.as_ref().is_some_and(|sem| {
            sem.youtube_hits.iter().any(|y| {
                y.is_topic
                    && (song.duration == 0
                        || y.duration_ms == 0
                        || y.duration_ms.abs_diff(song.duration) <= 3_500)
            })
        });
        let has_platform_verified = res.evidence.iter().any(|c| {
            c.rank > 0
                && matches!(c.source.as_str(), "iTunes" | "MusicBrainz" | "Spotify")
                && matching::titles_compatible(&c.tags.title, &res.tags.title)
                && (c.ms == 0
                    || song.duration == 0
                    || c.ms.abs_diff(song.duration) <= pre_dur_tol
                    || song.duration < 45_000)
        });
        if semantic_only && !has_yt_topic_dur && !has_platform_verified {
            res.status = "unresolved".into();
            res.reason = "语义清洗锚点在各音乐平台均未通过时长核验，按保守策略保留原文件".into();
            res.notes.push(format!("黄金锚点 · {}", res.reason));
            let mut decisions = Vec::with_capacity(FIELD_SPECS.len() + 1);
            for &(key, label, frame_id) in FIELD_SPECS {
                decisions.push(wpool.decide(key, label, frame_id, tag_field_ref(&song.tags, key)));
            }
            res.pivot = Some(pivot);
            res.field_decisions = decisions;
            return FullResolution {
                resolution: res,
                cover_bytes: None,
                fields_updated: 0,
            };
        }
    }

    // Only trust Shazam metadata if adjudication accepted Shazam (or it agrees with the winning work).
    let shazam_accepted = res.shazam.as_ref().is_some_and(|sh| {
        if sh.status != "matched" {
            return false;
        }
        match res.adjudication.as_ref().map(|a| a.winner.as_str()) {
            Some("consensus" | "shazam_rust") => true,
            Some("primary" | "semantic_yt_llm") => {
                let sh_tags = Tags {
                    title: sh.title.clone(),
                    artist: sh.artist.clone(),
                    ..Tags::default()
                };
                matching::same_work(&sh_tags, &res.tags)
            }
            _ => false,
        }
    });

    // Only trust Path C YouTube Topic / semantic credits when Path C was accepted or agrees with winning work.
    let semantic_accepted = res.semantic.as_ref().is_some_and(|sem| {
        if sem.status != "matched" {
            return false;
        }
        match res.adjudication.as_ref().map(|a| a.winner.as_str()) {
            Some("consensus" | "semantic_yt_llm") => true,
            Some("primary" | "shazam_rust") => {
                let sem_tags = Tags {
                    title: sem.cleaned_title.clone(),
                    artist: sem.cleaned_artist.clone(),
                    ..Tags::default()
                };
                matching::same_work(&sem_tags, &res.tags)
            }
            _ => false,
        }
    });

    // Extract active ISRC, Spotify Track ID & MB Recording UUID from Stage 2 Golden Anchor
    let shazam_isrc = if shazam_accepted {
        res.shazam.as_ref().map_or("", |s| s.isrc.as_str())
    } else {
        ""
    };
    let anchor_isrc = res
        .golden_anchor
        .as_ref()
        .map_or("", |a| a.primary.isrc.as_str());
    let mut active_isrc = [
        anchor_isrc,
        res.tags.isrc.as_str(),
        shazam_isrc,
        song.tags.isrc.as_str(),
    ]
    .into_iter()
    .map(normalize_isrc)
    .find(|s| !s.is_empty())
    .unwrap_or_default();

    let active_mbid = if is_mb_uuid(&res.tags.mb_recording_id) {
        res.tags.mb_recording_id.clone()
    } else if let Some(ga_mbid) = res
        .golden_anchor
        .as_ref()
        .map(|a| a.primary.mb_recording_id.as_str())
        .filter(|id| is_mb_uuid(id))
    {
        ga_mbid.to_string()
    } else {
        res.evidence
            .iter()
            .filter(|c| c.rank > 0 && is_mb_uuid(&c.recording) && matching::same_work(&c.tags, &res.tags))
            .map(|c| c.recording.clone())
            .next()
            .unwrap_or_default()
    };

    let spotify_track_id = res
        .golden_anchor
        .as_ref()
        .map(|a| a.primary.spotify_track_id.clone())
        .filter(|id| !id.is_empty())
        .or_else(|| {
            if shazam_accepted {
                res.shazam
                    .as_ref()
                    .and_then(|s| spotify::extract_spotify_track_id(&s.spotify_uri))
            } else {
                None
            }
        })
        .unwrap_or_default();

    let spotify_req = spotify::SpotifyLookupRequest {
        track_id: spotify_track_id,
        isrc: active_isrc.clone(),
        title: res.tags.title.clone(),
        artist: res.tags.artist.clone(),
        duration_ms: song.duration,
        country: cfg.country.clone(),
    };

    pivot.isrc_queried = active_isrc.clone();

    // Stage 3B (L2): Run SpotAPI-Rust combo lookup + Deezer ISRC + MusicBrainz Recording Pivot in parallel
    let ((spotify_trace, spotify_hit), mut deezer_hit, mut mb_hydration) = tokio::join!(
        spotify::query_spotify_pivot(net, client, cfg, &spotify_req),
        query_deezer_isrc(net, client, &active_isrc),
        query_mb_pivot(net, client, song, &cfg.country, &active_isrc, &active_mbid)
    );

    if !spotify_trace.message.is_empty() && spotify_trace.status != "disabled" {
        res.notes.push(format!("Spotify · {}", spotify_trace.message));
    }
    pivot.spotify = Some(spotify_trace);

    // ISRC cross-platform feedback: if Stage 1 lacked an ISRC, and Spotify or MusicBrainz newly
    // supplied a valid ISRC, immediately query the missing peer (Deezer / MB) to complete E1 lock.
    let discovered_isrc = if active_isrc.is_empty() {
        spotify_hit
            .as_ref()
            .map(|s| normalize_isrc(&s.isrc))
            .filter(|s| !s.is_empty())
            .or_else(|| {
                mb_hydration
                    .as_ref()
                    .and_then(|m| m.isrcs.first().cloned())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_default()
    } else {
        String::new()
    };
    if !discovered_isrc.is_empty() {
        active_isrc = discovered_isrc.clone();
        pivot.isrc_queried = active_isrc.clone();
        if deezer_hit.is_none() {
            deezer_hit = query_deezer_isrc(net, client, &active_isrc).await;
        }
        if mb_hydration.is_none() {
            mb_hydration =
                query_mb_pivot(net, client, song, &cfg.country, &active_isrc, &active_mbid).await;
        }
    }

    // Only carry accepted (rank > 0) evidence from L1 / Stage 3A into L3 release scoring.
    let mut all_candidates: Vec<Candidate> = res
        .evidence
        .iter()
        .filter(|c| c.rank > 0)
        .cloned()
        .collect();
    let mut isrc_sources = 0usize;
    if shazam_accepted
        && res
            .shazam
            .as_ref()
            .is_some_and(|s| normalize_isrc(&s.isrc) == active_isrc && !active_isrc.is_empty())
    {
        isrc_sources += 1;
    }

    let mut spotify_cover_url = String::new();
    let mut spotify_verified = false;
    if let Some(sp) = &spotify_hit {
        let dur_ok = sp.candidate.ms == 0
            || song.duration == 0
            || sp.candidate.ms.abs_diff(song.duration) <= 5000
            || song.duration < 45_000;
        if dur_ok && matching::titles_compatible(&sp.candidate.tags.title, &res.tags.title) {
            spotify_verified = true;
            if !active_isrc.is_empty() && normalize_isrc(&sp.isrc) == active_isrc {
                isrc_sources += 1;
            }
            spotify_cover_url = sp.cover_url.clone();
            res.notes.push(format!(
                "Spotify · SpotAPI-Rust 命中 {} - {}（{}）",
                sp.candidate.tags.title, sp.candidate.tags.artist, sp.track_id
            ));
            if !res.evidence.iter().any(|e| e.url == sp.candidate.url) {
                res.evidence.push(sp.candidate.clone());
            }
            all_candidates.push(sp.candidate.clone());
        }
    }

    if let Some(dz) = &deezer_hit {
        let dur_ok = dz.candidate.ms == 0
            || song.duration == 0
            || dz.candidate.ms.abs_diff(song.duration) <= 5000
            || song.duration < 45_000;
        if dur_ok && matching::titles_compatible(&dz.candidate.tags.title, &res.tags.title) {
            isrc_sources += 1;
            pivot.deezer_track_id = dz.track_id.clone();
            pivot.deezer_title = dz.candidate.tags.title.clone();
            pivot.deezer_album = dz.candidate.tags.album.clone();
            pivot.deezer_cover_url = dz.candidate.artwork_url.clone();
            res.notes.push(format!(
                "ID 枢纽 · Deezer ISRC ({active_isrc}) 互证通过 · {} - {}",
                dz.candidate.tags.title, dz.candidate.tags.artist
            ));
            all_candidates.push(dz.candidate.clone());
        }
    }

    if let Some(mbh) = &mb_hydration {
        pivot.mb_recording_id = mbh.recording_id.clone();
        pivot.mb_artist_id = mbh.artist_id.clone();
        pivot.localized_artist = mbh.localized_artist.clone();
        if !active_isrc.is_empty() && mbh.isrcs.contains(&active_isrc) {
            isrc_sources += 1;
        }
        res.notes.push(format!(
            "ID 枢纽 · MusicBrainz Recording ({}) 深度补全 · {} 个发行候选",
            mbh.recording_id,
            mbh.releases.len()
        ));
        all_candidates.extend(mbh.releases.clone());
    }

    let consensus_paths = res
        .adjudication
        .as_ref()
        .is_some_and(|a| a.winner == "consensus");
    let acoustid_accepted = res.fingerprint.as_ref().is_some_and(|f| {
        f.status == "candidates" && f.top_score.is_some_and(|s| s >= 0.9)
    }) && res
        .adjudication
        .as_ref()
        .is_none_or(|a| a.winner != "shazam_rust");
    pivot.e1_locked = isrc_sources >= 2
        || (consensus_paths && (!pivot.mb_recording_id.is_empty() || !active_isrc.is_empty()));

    let base_rec_weight: u8 = if pivot.e1_locked {
        95
    } else if consensus_paths {
        90
    } else if shazam_accepted || acoustid_accepted {
        86
    } else {
        76
    };

    // Push recording-level fields into WeightedPool
    let adj_src = match res
        .adjudication
        .as_ref()
        .map(|a| a.winner.as_str())
        .unwrap_or("primary")
    {
        "consensus" => "多路径一致 + Agent 裁决",
        "shazam_rust" => "Rust ShazamIO 声纹核验",
        "semantic_yt_llm" => "YouTube + LLM 语义清洗",
        _ => "主音乐识别路径",
    };

    wpool.push("title", &res.tags.title, adj_src, base_rec_weight, "核心曲名裁决");

    // Seed L1-adjudicated fields at fallback weights so verified L1 metadata is preserved
    // if L3 finds no release candidate under the distance threshold.
    for key in [
        "subtitle",
        "isrc",
        "composer",
        "lyricist",
        "bpm",
        "initial_key",
        "language",
        "conductor",
        "remixer",
        "mb_recording_id",
        "mb_artist_id",
    ] {
        let v = tag_field_ref(&res.tags, key);
        if !v.trim().is_empty() {
            wpool.push(key, v, adj_src, 78, "L1 裁决录音字段");
        }
    }
    for key in [
        "album",
        "album_artist",
        "track",
        "disc",
        "date",
        "original_date",
        "genre",
        "publisher",
        "copyright",
        "release_country",
        "release_type",
        "media_format",
        "barcode",
        "catalog_number",
        "compilation",
        "mb_release_id",
        "mb_release_group_id",
    ] {
        let v = tag_field_ref(&res.tags, key);
        if !v.trim().is_empty() {
            wpool.push(key, v, adj_src, 68, "L1 裁决发行字段");
        }
    }

    // Artist priority: MB Official Regional Alias > Regional iTunes / Adjudicated Local-Script > Shazam Romanized
    if !pivot.localized_artist.is_empty() {
        let alias_w = if has_cjk(&pivot.localized_artist)
            && matches!(cfg.country.as_str(), "HK" | "TW" | "CN" | "SG")
        {
            base_rec_weight.saturating_add(3).min(99)
        } else {
            base_rec_weight
        };
        wpool.push(
            "artist",
            &pivot.localized_artist,
            "MusicBrainz 官方地区别名",
            alias_w,
            "地区语言规范艺人署名",
        );
    }
    if !res.tags.artist.is_empty() {
        let is_romanized_for_cjk_region = matches!(cfg.country.as_str(), "HK" | "TW" | "CN")
            && !has_cjk(&res.tags.artist)
            && (has_cjk(&res.tags.title) || has_cjk(&song.tags.artist));
        let art_w = if is_romanized_for_cjk_region {
            72
        } else {
            base_rec_weight
        };
        wpool.push("artist", &res.tags.artist, adj_src, art_w, "识别路径艺人署名");
    }
    if shazam_accepted {
        if let Some(sh) = &res.shazam {
            let sh_art_w = if matches!(cfg.country.as_str(), "HK" | "TW" | "CN")
                && !has_cjk(&sh.artist)
                && has_cjk(&sh.title)
            {
                70
            } else {
                82
            };
            wpool.push("artist", &sh.artist, "ShazamIO-Rust", sh_art_w, "Shazam 艺人名");
            if !sh.isrc.is_empty() {
                let iw = if pivot.e1_locked { 97 } else { 90 };
                wpool.push("isrc", &normalize_isrc(&sh.isrc), "ShazamIO-Rust", iw, "声纹关联 ISRC");
            }
            if !sh.genre.is_empty() {
                wpool.push("genre", &sh.genre, "ShazamIO-Rust", 82, "Shazam 曲风");
            }
            if !sh.track_key.is_empty() {
                wpool.push("shazam_key", &sh.track_key, "ShazamIO-Rust", 92, "Shazam 唯一曲目编号");
            }
            if !sh.label.is_empty() {
                wpool.push("publisher", &sh.label, "ShazamIO-Rust", 76, "Shazam 唱片厂牌");
            }
        }
    }

    if let Some(mbh) = &mb_hydration {
        if !mbh.recording_id.is_empty() {
            wpool.push(
                "mb_recording_id",
                &mbh.recording_id,
                "MusicBrainz",
                if pivot.e1_locked { 98 } else { 90 },
                "MusicBrainz 录音 UUID",
            );
        }
        if !mbh.artist_id.is_empty() {
            wpool.push(
                "mb_artist_id",
                &mbh.artist_id,
                "MusicBrainz",
                if pivot.e1_locked { 96 } else { 89 },
                "MusicBrainz 艺人 UUID",
            );
        }
        if let Some(first_isrc) = mbh.isrcs.first() {
            wpool.push(
                "isrc",
                first_isrc,
                "MusicBrainz",
                if pivot.e1_locked { 98 } else { 91 },
                "MusicBrainz 登记 ISRC",
            );
        }
        let comp = mbh.composers.join(" / ");
        if !comp.is_empty() {
            wpool.push("composer", &comp, "MusicBrainz Work 关系", 92, "作品级作曲署名");
        }
        let lyr = mbh.lyricists.join(" / ");
        if !lyr.is_empty() {
            wpool.push("lyricist", &lyr, "MusicBrainz Work 关系", 92, "作品级作词署名");
        }
        let rmx = mbh.remixers.join(" / ");
        if !rmx.is_empty() {
            wpool.push("remixer", &rmx, "MusicBrainz Recording 关系", 92, "录音级混音署名");
        }
    }

    if spotify_verified {
        if let Some(sp) = &spotify_hit {
            if !sp.isrc.is_empty() {
                let sw = if pivot.e1_locked { 97 } else { 94 };
                wpool.push(
                    "isrc",
                    &normalize_isrc(&sp.isrc),
                    "SpotAPI-Rust",
                    sw,
                    "Spotify 曲目 ISRC",
                );
            }
            if !sp.label.is_empty() {
                wpool.push(
                    "publisher",
                    &sp.label,
                    "SpotAPI-Rust (Album)",
                    86,
                    "Spotify 专辑唱片厂牌",
                );
            }
            if !sp.copyright.is_empty() {
                wpool.push(
                    "copyright",
                    &sp.copyright,
                    "SpotAPI-Rust (Album)",
                    84,
                    "Spotify 专辑版权声明",
                );
            }
            if !sp.composer.is_empty() {
                wpool.push(
                    "composer",
                    &sp.composer,
                    "SpotAPI-Rust (Track Credits)",
                    88,
                    "Spotify 曲目演职作曲",
                );
            }
            if !sp.lyricist.is_empty() {
                wpool.push(
                    "lyricist",
                    &sp.lyricist,
                    "SpotAPI-Rust (Track Credits)",
                    88,
                    "Spotify 曲目演职作词",
                );
            }
            if !sp.remixer.is_empty() {
                wpool.push(
                    "remixer",
                    &sp.remixer,
                    "SpotAPI-Rust (Track Credits)",
                    88,
                    "Spotify 曲目演职混音",
                );
            }
            if !sp.candidate.tags.album_artist.is_empty() {
                wpool.push(
                    "album_artist",
                    &sp.candidate.tags.album_artist,
                    "SpotAPI-Rust (Album)",
                    82,
                    "Spotify 专辑艺人",
                );
            }
            if let Some(g) = sp.genres.first().filter(|g| !g.trim().is_empty()) {
                wpool.push("genre", g, "SpotAPI-Rust (Artist)", 74, "Spotify 艺人曲风");
            }
        }
    }

    if semantic_accepted {
        if let Some(sem) = &res.semantic {
            if !sem.topic_label.is_empty() {
                wpool.push("publisher", &sem.topic_label, "YouTube Topic", 75, "官方分发厂牌声明");
            }
            if !sem.topic_composer.is_empty() {
                wpool.push("composer", &sem.topic_composer, "YouTube Topic", 76, "Topic 描述作曲信息");
            }
            if !sem.topic_lyricist.is_empty() {
                wpool.push("lyricist", &sem.topic_lyricist, "YouTube Topic", 76, "Topic 描述作词信息");
            }
            if !sem.topic_album.is_empty() {
                wpool.push("album", &sem.topic_album, "YouTube Topic", 66, "Topic 专辑线索");
            }
            if !sem.cleaned_remixer.is_empty() {
                wpool.push("remixer", &sem.cleaned_remixer, "语义清洗 / YouTube", 78, "混音署名提取");
            }
        }
    }
    if let Some(title_rmx) = semantic::extract_remixer_from_title(&res.tags.title) {
        wpool.push("remixer", &title_rmx, "曲名混音括号解析", 74, "标准曲名混音标注");
    }

    // Only write AcoustID Track ID if it came from a verified high-score match agreeing with the winning work.
    let verified_acoustid = if !res.tags.acoustid_id.trim().is_empty() {
        Some(res.tags.acoustid_id.as_str())
    } else if acoustid_accepted {
        res.evidence
            .iter()
            .filter(|c| {
                c.rank > 0
                    && c.source == "AcoustID"
                    && !c.tags.acoustid_id.is_empty()
                    && matching::same_work(&c.tags, &res.tags)
            })
            .max_by_key(|c| c.rank)
            .map(|c| c.tags.acoustid_id.as_str())
    } else {
        None
    };
    if let Some(acid) = verified_acoustid {
        wpool.push("acoustid_id", acid, "AcoustID", 91, "Chromaprint 声纹 ID");
    }

    if let Some(dz) = &deezer_hit {
        if !pivot.deezer_track_id.is_empty() && !dz.candidate.tags.bpm.is_empty() {
            wpool.push("bpm", &dz.candidate.tags.bpm, "Deezer (ISRC)", 83, "ISRC 曲目 BPM");
        }
    }

    // L3: Release-level distance scoring + folder cluster cohesion + margin verification
    let expected_ver = matching::expected_versions(song);
    let max_dur_tol = if expected_ver.contains("live") { 5000 } else { 3500 };
    let target_artist = if !pivot.localized_artist.is_empty() {
        pivot.localized_artist.as_str()
    } else {
        res.tags.artist.as_str()
    };

    let mut accepted_artists: Vec<&str> = Vec::new();
    for a in [pivot.localized_artist.as_str(), res.tags.artist.as_str()] {
        if !a.trim().is_empty() {
            accepted_artists.push(a);
        }
    }
    if shazam_accepted {
        if let Some(sh) = &res.shazam {
            if !sh.artist.trim().is_empty() {
                accepted_artists.push(sh.artist.as_str());
            }
        }
    }
    if let Some(adj) = &res.adjudication {
        if matches!(adj.winner.as_str(), "consensus" | "primary") {
            if let Some(ps) = adj.schemes.iter().find(|s| s.path_id == "primary") {
                if !ps.tags.artist.trim().is_empty() {
                    accepted_artists.push(ps.tags.artist.as_str());
                }
            }
        }
    }
    let artist_matches_winner = |c: &Candidate| -> bool {
        if !pivot.mb_recording_id.is_empty() && c.recording == pivot.mb_recording_id {
            return true;
        }
        if !active_isrc.is_empty() && normalize_isrc(&c.tags.isrc) == active_isrc {
            return true;
        }
        if accepted_artists.is_empty() {
            return true;
        }
        accepted_artists
            .iter()
            .any(|a| matching::artists_compatible(&c.tags.artist, a))
    };

    let mut scored_releases: Vec<(f64, Candidate)> = all_candidates
        .iter()
        .filter(|c| !c.tags.album.trim().is_empty())
        .filter(|c| matching::titles_compatible(&c.tags.title, &res.tags.title))
        .filter(|c| artist_matches_winner(c))
        .filter(|c| {
            c.ms == 0
                || song.duration == 0
                || c.ms.abs_diff(song.duration) <= max_dur_tol
                || song.duration < 45_000
        })
        .filter(|c| !matching::versions_mismatch(&expected_ver, &matching::found_versions(&c.tags)))
        .map(|c| {
            let rel_key = if !c.album_id.is_empty() {
                format!("{}:{}", c.source, c.album_id)
            } else {
                String::new()
            };
            let votes = clusters
                .map(|cl| cl.release_votes(song, &rel_key))
                .unwrap_or(0);
            let d = compute_release_distance(
                song,
                c,
                &res.tags.title,
                target_artist,
                &pivot.mb_recording_id,
                &active_isrc,
                &cfg.country,
                folder_album.as_deref(),
                siblings,
                votes,
            );
            (d, c.clone())
        })
        .collect();

    scored_releases.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

    let mut chosen_itunes_artwork = String::new();
    if let Some((best_d, best_rel)) = scored_releases.first().cloned() {
        pivot.distance_score = (best_d * 10000.0).round() / 10000.0;
        let second_distinct_d = scored_releases
            .iter()
            .skip(1)
            .find(|(_, c)| {
                !matching::album_fit(&c.tags.album, &best_rel.tags.album)
                    || (audio::valid_track(&c.tags.track)
                        && audio::valid_track(&best_rel.tags.track)
                        && c.tags.track.split('/').next() != best_rel.tags.track.split('/').next())
            })
            .map(|(d, _)| *d)
            .unwrap_or(1.0);
        let margin = (second_distinct_d - best_d).max(0.0);
        pivot.margin_score = (margin * 10000.0).round() / 10000.0;

        if best_d <= 0.34 {
            let mut rel_tags = best_rel.tags.clone();
            // Optional MB release label hydration if winning release is MusicBrainz and lacks publisher
            if best_rel.source == "MusicBrainz"
                && !rel_tags.mb_release_id.is_empty()
                && rel_tags.publisher.is_empty()
            {
                if let Some((pub_name, cat_no, bc)) =
                    hydrate_mb_release_labels(net, client, &rel_tags.mb_release_id).await
                {
                    if !pub_name.is_empty() {
                        rel_tags.publisher = pub_name;
                    }
                    if rel_tags.catalog_number.is_empty() && !cat_no.is_empty() {
                        rel_tags.catalog_number = cat_no;
                    }
                    if rel_tags.barcode.is_empty() && !bc.is_empty() {
                        rel_tags.barcode = bc;
                    }
                }
            }

            pivot.mb_release_group_id = rel_tags.mb_release_group_id.clone();

            let rel_weight = ((1.0 - best_d) * 26.0 + 70.0).round().clamp(70.0, 96.0) as u8;
            let unambiguous_edition = margin >= 0.03 || !best_rel.album_id.is_empty() && second_distinct_d >= 0.99;

            if unambiguous_edition {
                pivot.mb_release_id = rel_tags.mb_release_id.clone();
                if let Some(cl) = clusters {
                    if !best_rel.album_id.is_empty() {
                        cl.record_vote(song, &format!("{}:{}", best_rel.source, best_rel.album_id));
                    }
                }
                let src_label = format!("{} (发行版锁定)", best_rel.source);
                let note = format!("加权距离 {:.3} · 分差 {:.3}", best_d, margin);
                for key in [
                    "album",
                    "album_artist",
                    "track",
                    "disc",
                    "original_date",
                    "publisher",
                    "copyright",
                    "release_country",
                    "release_type",
                    "media_format",
                    "barcode",
                    "catalog_number",
                    "compilation",
                    "mb_release_id",
                    "mb_release_group_id",
                ] {
                    wpool.push(key, tag_field_ref(&rel_tags, key), &src_label, rel_weight, &note);
                }
                if rel_tags.album_artist.is_empty() && !target_artist.is_empty() {
                    wpool.push(
                        "album_artist",
                        target_artist,
                        &src_label,
                        rel_weight.saturating_sub(3),
                        "单艺人发行默认专辑艺人",
                    );
                }
                // Guard iTunes storefront release date vs MB release date
                if !rel_tags.date.is_empty() {
                    let date_w = if best_rel.source == "MusicBrainz" {
                        rel_weight
                    } else {
                        rel_weight.saturating_sub(8)
                    };
                    wpool.push("date", &rel_tags.date, &src_label, date_w, &note);
                }
                if !rel_tags.genre.is_empty() {
                    wpool.push("genre", &rel_tags.genre, &best_rel.source, 85, "目录主曲风");
                }
                if res.status == "partial" && audio::valid_track(&rel_tags.track) {
                    res.status = "matched".into();
                }
            } else {
                // Ambiguous edition margin: only push album name / original_date / genre, withhold conflicting track numbers
                let src_label = format!("{} (多版共识)", best_rel.source);
                wpool.push("album", &rel_tags.album, &src_label, 74, "多版同名专辑");
                if !rel_tags.original_date.is_empty() {
                    wpool.push("original_date", &rel_tags.original_date, &src_label, 78, "首发日期");
                }
                if !rel_tags.genre.is_empty() {
                    wpool.push("genre", &rel_tags.genre, &best_rel.source, 83, "目录主曲风");
                }
            }

            if best_rel.source == "iTunes" && !best_rel.artwork_url.is_empty() {
                chosen_itunes_artwork = best_rel.artwork_url.clone();
            }
        }
    }

    // Also harvest genre, copyright & iTunes artwork from verified matching iTunes candidates
    for c in &all_candidates {
        let dur_ok = c.ms == 0
            || song.duration == 0
            || c.ms.abs_diff(song.duration) <= max_dur_tol
            || song.duration < 45_000;
        if c.source == "iTunes"
            && c.rank > 0
            && dur_ok
            && matching::titles_compatible(&c.tags.title, &res.tags.title)
            && artist_matches_winner(c)
            && !matching::versions_mismatch(&expected_ver, &matching::found_versions(&c.tags))
            && !c.tags.genre.is_empty()
        {
            wpool.push("genre", &c.tags.genre, "iTunes", 84, "iTunes 地区曲风");
            if chosen_itunes_artwork.is_empty() && !c.artwork_url.is_empty() {
                chosen_itunes_artwork = c.artwork_url.clone();
            }
            if !c.tags.copyright.is_empty() {
                wpool.push("copyright", &c.tags.copyright, "iTunes", 75, "商店版权记录");
            }
            break;
        }
    }

    // Preliminary title/artist/album for L4 cover & lyrics fetching
    let prelim_title = wpool
        .decide("title", "", "", "")
        .value;
    let prelim_artist = wpool
        .decide("artist", "", "", "")
        .value;
    let prelim_album = wpool
        .decide("album", "", "", "")
        .value;

    // Build cover candidate URLs ranked by weight
    let mut cover_urls: Vec<(String, String, u8)> = Vec::new();
    if !pivot.mb_release_id.is_empty() {
        cover_urls.push((
            "Cover Art Archive (Release)".into(),
            format!("https://coverartarchive.org/release/{}/front-500", pivot.mb_release_id),
            93,
        ));
    }
    if !chosen_itunes_artwork.is_empty() {
        cover_urls.push(("iTunes 高清封面 (600px)".into(), chosen_itunes_artwork, 90));
    }
    if !spotify_cover_url.is_empty() {
        cover_urls.push(("Spotify 高清封面 (640px)".into(), spotify_cover_url, 89));
    }
    if !pivot.mb_release_group_id.is_empty() {
        cover_urls.push((
            "Cover Art Archive (Release Group)".into(),
            format!(
                "https://coverartarchive.org/release-group/{}/front-500",
                pivot.mb_release_group_id
            ),
            88,
        ));
    }
    if !pivot.deezer_cover_url.is_empty() {
        cover_urls.push((
            "Deezer (ISRC 专辑封面)".into(),
            pivot.deezer_cover_url.clone(),
            86,
        ));
    }
    if shazam_accepted {
        if let Some(sh) = &res.shazam {
            if !sh.photo_url.is_empty() {
                cover_urls.push(("Shazam 曲目封面".into(), sh.photo_url.clone(), 76));
            }
        }
    }

    let shazam_lyrics = if shazam_accepted {
        res.shazam
            .as_ref()
            .map_or("", |s| s.lyrics_text.as_str())
    } else {
        ""
    };

    let spotify_lyrics = if spotify_verified {
        spotify_hit
            .as_ref()
            .and_then(|sp| sp.lyrics_lrc.as_deref().map(|t| (t, sp.lyrics_synced)))
    } else {
        None
    };

    // L4: Fetch Cover Art (APIC) and Synced Lyrics (USLT) concurrently.
    // Skip remote cover download when cover is locked or protected by Original Data Protection.
    let cover_locked = cfg.is_field_locked("cover");
    let cover_protected = cover_locked || (cfg.fill_missing_only && song.cover.present);
    let (cover_hit, lyrics_hit) = tokio::join!(
        async {
            if cfg.fetch_cover && !cover_protected {
                fetch_best_cover(net, client, song, cover_urls).await
            } else {
                None
            }
        },
        async {
            if cfg.fetch_lyrics {
                fetch_best_lyrics(
                    net,
                    client,
                    song,
                    &prelim_title,
                    &prelim_artist,
                    &prelim_album,
                    shazam_lyrics,
                    spotify_lyrics,
                )
                .await
            } else {
                None
            }
        }
    );

    if let Some(lh) = &lyrics_hit {
        pivot.lyrics_source = lh.source.clone();
        pivot.lyrics_synced = lh.synced;
        pivot.lyrics_lines = lh.text.lines().count();
        wpool.push(
            "lyrics",
            &lh.text,
            &lh.source,
            lh.weight,
            if lh.synced { "时间戳同步歌词" } else { "逐行歌词文本" },
        );
    }

    // L5: Finalize highest-weight decision for every structured ID3 field, enforcing
    // Original Data Protection (`fill_missing_only`) and ID3 Fields Lock (`locked_fields`).
    let mut decisions = Vec::with_capacity(FIELD_SPECS.len() + 1);
    let mut winning_tags = Tags::default();
    let mut fields_updated = 0usize;

    for &(key, label, frame_id) in FIELD_SPECS {
        let prev = tag_field_ref(&song.tags, key);
        let raw_dec = wpool.decide(key, label, frame_id, prev);
        let d = apply_field_protection(key, raw_dec, prev, cfg);
        if matches!(d.action.as_str(), "added" | "updated") {
            fields_updated += 1;
        }
        set_tag_field(&mut winning_tags, key, d.value.clone());
        decisions.push(d);
    }

    let mut out_cover_bytes: Option<Vec<u8>> = None;
    let prev_cover_desc = if song.cover.present {
        format!(
            "{} · {:.1} KB",
            song.cover.mime,
            song.cover.bytes as f64 / 1024.0
        )
    } else {
        String::new()
    };
    if cover_protected {
        if song.cover.present || cover_locked {
            let reason = if cover_locked {
                "封面字段已锁定（保持原值）"
            } else {
                "原始数据保护（保留原文件封面）"
            };
            pivot.cover_source = reason.into();
            pivot.cover_bytes = song.cover.bytes;
            res.cover_data_url = song.cover.data_url.clone();
            decisions.push(FieldDecision {
                field: "cover".into(),
                label: "内嵌封面图片".into(),
                frame_id: "APIC".into(),
                value: prev_cover_desc.clone(),
                previous_value: prev_cover_desc,
                source: reason.into(),
                tier: "E4".into(),
                weight: if song.cover.present { 50 } else { 0 },
                action: "kept_local".into(),
                candidates: vec![],
            });
        }
    } else if let Some(ch) = cover_hit {
        pivot.cover_source = ch.source.clone();
        pivot.cover_url = ch.url.clone();
        pivot.cover_bytes = ch
            .bytes
            .as_ref()
            .map_or(song.cover.bytes, |b| b.len());
        res.cover_data_url = ch.data_url.clone();
        let action = if ch.bytes.is_some() {
            fields_updated += 1;
            if song.cover.present {
                "updated"
            } else {
                "added"
            }
        } else {
            "kept_local"
        };
        decisions.push(FieldDecision {
            field: "cover".into(),
            label: "内嵌封面图片".into(),
            frame_id: "APIC".into(),
            value: ch.summary.clone(),
            previous_value: prev_cover_desc,
            source: ch.source.clone(),
            tier: tier_for_weight(ch.weight).into(),
            weight: ch.weight,
            action: action.into(),
            candidates: vec![FieldCandidate {
                value: ch.summary,
                source: ch.source,
                tier: tier_for_weight(ch.weight).into(),
                weight: ch.weight,
                note: ch.url,
            }],
        });
        out_cover_bytes = ch.bytes;
    }

    res.tags = winning_tags;
    res.pivot = Some(pivot);
    res.field_decisions = decisions;

    FullResolution {
        resolution: res,
        cover_bytes: out_cover_bytes,
        fields_updated,
    }
}

/// Applies Original Data Protection (`fill_missing_only`) and ID3 Fields Lock (`locked_fields`)
/// on top of a weighted field decision.
pub(crate) fn apply_field_protection(
    field_key: &str,
    mut d: FieldDecision,
    prev: &str,
    cfg: &Settings,
) -> FieldDecision {
    let prev_clean = prev.trim().to_string();
    if cfg.is_field_locked(field_key) {
        d.value = prev_clean.clone();
        d.previous_value = prev_clean;
        d.source = "字段已锁定（保持原值）".into();
        d.tier = "E4".into();
        d.weight = if d.value.is_empty() { 0 } else { 50 };
        d.action = "kept_local".into();
        return d;
    }
    if cfg.fill_missing_only && !prev_clean.is_empty() {
        d.value = prev_clean.clone();
        d.previous_value = prev_clean;
        d.source = "原始数据保护（保留原值）".into();
        d.tier = "E4".into();
        d.weight = 50;
        d.action = "kept_local".into();
        return d;
    }
    d
}

fn score_stage3_candidates(
    song: &Song,
    raw_pool: Vec<Candidate>,
    anchor_title: &str,
    anchor_artist: &str,
    max_dur_tol: u64,
) -> Vec<Candidate> {
    let expected = matching::expected_versions(song);
    let mut verified = Vec::new();
    for mut c in raw_pool {
        let title_ok = matching::titles_compatible(&c.tags.title, anchor_title);
        let artist_ok = anchor_artist.trim().is_empty()
            || matching::artists_compatible(&c.tags.artist, anchor_artist)
            || matching::is_cross_script_pair(&c.tags.artist, anchor_artist);
        let dur_ok = c.ms == 0
            || song.duration == 0
            || c.ms.abs_diff(song.duration) <= max_dur_tol
            || song.duration < 45_000;
        let ver_ok = !matching::versions_mismatch(&expected, &matching::found_versions(&c.tags));
        if title_ok && artist_ok && dur_ok && ver_ok {
            let dur_bonus = if c.ms > 0 && song.duration > 0 {
                let diff = c.ms.abs_diff(song.duration);
                if diff <= 1200 {
                    25
                } else if diff <= 2500 {
                    15
                } else {
                    5
                }
            } else {
                0
            };
            c.rank = (140 + dur_bonus).max(c.rank);
            if c.reason.is_empty() {
                c.reason = "黄金锚点 Stage 3 精准查库命中".into();
            }
            verified.push(c);
        }
    }
    verified.sort_by_key(|c| std::cmp::Reverse(c.rank));
    verified
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn isrc_and_mb_uuid_validation() {
        assert_eq!(normalize_isrc("hk-um7-10-00261"), "HKUM71000261");
        assert_eq!(normalize_isrc("invalid"), "");
        assert!(is_mb_uuid("e958aac9-4f24-3077-96de-117ec44d4dbb"));
        assert!(!is_mb_uuid("shazam:51971125"));
    }

    #[test]
    fn localized_mb_artist_prefers_region_script() {
        let credit = vec![json!({
            "name": "Eason Chan",
            "joinphrase": "",
            "artist": {
                "id": "b7fb3c9a-1111-2222-3333-444455556666",
                "name": "Eason Chan",
                "aliases": [
                    {"name": "陳奕迅", "locale": "zh_HK", "primary": true, "type": "Artist name"},
                    {"name": "陈奕迅", "locale": "zh_CN", "primary": true, "type": "Artist name"}
                ]
            }
        })];
        assert_eq!(pick_localized_mb_artist(&credit, "HK"), "陳奕迅");
        assert_eq!(pick_localized_mb_artist(&credit, "TW"), "陳奕迅");
        assert_eq!(pick_localized_mb_artist(&credit, "CN"), "陈奕迅");
        assert_eq!(pick_localized_mb_artist(&credit, "GB"), "Eason Chan");
    }

    #[test]
    fn weighted_pool_picks_highest_weight_and_guards_invalid_track() {
        let mut pool = WeightedPool::new();
        pool.push("artist", "Eason Chan", "ShazamIO-Rust", 70, "Romanized");
        pool.push("artist", "陳奕迅", "MusicBrainz 官方地区别名", 96, "Localized");
        pool.push("track", "99/3", "本地原 ID3 标签", 48, "Invalid track");
        pool.push("track", "3/6", "MusicBrainz (发行版锁定)", 92, "Valid track");
        pool.push("comment", "My Favorite", "本地原 ID3 标签", 48, "Local");

        let d_artist = pool.decide("artist", "艺人", "TPE1", "Eason");
        assert_eq!(d_artist.value, "陳奕迅");
        assert_eq!(d_artist.tier, "E1");
        assert_eq!(d_artist.action, "updated");

        let d_track = pool.decide("track", "曲号", "TRCK", "99/3");
        assert_eq!(d_track.value, "3/6");
        assert_eq!(d_track.candidates.len(), 1); // invalid 99/3 rejected

        let d_comm = pool.decide("comment", "备注", "COMM", "My Favorite");
        assert_eq!(d_comm.value, "My Favorite");
        assert_eq!(d_comm.action, "kept_local");
    }
}
