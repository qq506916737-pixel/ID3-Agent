use crate::audio::{Song, Tags};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, sync::LazyLock};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Candidate {
    pub source: String,
    pub url: String,
    pub tags: Tags,
    pub ms: u64,
    pub album_id: String,
    pub recording: String,
    pub artwork_url: String,
    pub acoustic: bool,
    pub rank: i32,
    pub reason: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Resolution {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<crate::providers::PrintTrace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shazam: Option<crate::shazam::Trace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub research: Option<crate::research::Trace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub semantic: Option<crate::semantic::SemanticTrace>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub golden_anchor: Option<crate::adjudicate::GoldenAnchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adjudication: Option<crate::adjudicate::Adjudication>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<crate::enrich::PivotTrace>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub field_decisions: Vec<crate::enrich::FieldDecision>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write_receipt: Option<crate::audio::WriteReceipt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_tags: Option<Tags>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cover_data_url: String,
    pub status: String,
    pub tags: Tags,
    pub reason: String,
    pub evidence: Vec<Candidate>,
    pub notes: Vec<String>,
}
impl Resolution {
    pub fn empty(state: &str, why: &str) -> Self {
        Self {
            status: state.into(),
            reason: why.into(),
            ..Self::default()
        }
    }
}

static SPLIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[\[\]【】()（）_｜|—–·•~：:／/]+\s*|\s+-\s+|[-]+").unwrap()
});
static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:\d{1,3}|(?:128|192|256|320)\s*k(?:bps)?|[HLS]Q|FLAC|MP3|无损|無損|高音質|高音质|官方|official (?:audio|video)|MV|完整版|抖音热歌|开车听|车载音乐|睡前循环|深夜循环)$").unwrap()
});
static LANG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\s+|[(（\[])\s*(?:國|国|粵|粤|国语|國語|粵語|粤语|mandarin|cantonese)\s*[)）\]]?$",
    )
    .unwrap()
});
static VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:[(（\[]|\s+-?\s*)\s*(?:live\b|remix\b|现场|現場|伴奏|instrumental\b|remaster(?:ed)?\b|acoustic\b|demo\b|翻唱)[^()（）]*[)）\]]?$").unwrap()
});
pub fn norm(t: &str) -> String {
    simplecc::dicts::T2S
        .replace_all(t)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}
pub fn plain(t: &str) -> String {
    let p = LANG.replace(t, "");
    VERSION.replace(&p, "").trim().to_string()
}
pub fn versions(t: &str) -> BTreeSet<&'static str> {
    let lower = t.to_lowercase();
    let words: Vec<_> = lower.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    let mut out = BTreeSet::new();
    for (kind, marks) in [
        (
            "live",
            &["live", "演唱會", "演唱会", "现场", "現場", "concert"][..],
        ),
        ("remix", &["remix", "混音版"]),
        (
            "instrumental",
            &["instrumental", "伴奏", "纯音乐", "純音樂"],
        ),
        ("demo", &["demo", "样带"]),
        ("acoustic", &["acoustic", "不插电", "不插電"]),
        ("cover", &["cover", "翻唱"]),
        ("remaster", &["remaster", "remastered", "重制版", "重製版"]),
    ] {
        if marks.iter().any(|m| {
            if m.is_ascii() {
                words.contains(m)
            } else {
                lower.contains(m)
            }
        }) {
            out.insert(kind);
        }
    }
    if LANG.is_match(t) {
        out.insert(
            if lower.contains(['粤', '粵']) || lower.contains("cantonese") {
                "yue"
            } else {
                "cmn"
            },
        );
    }
    out
}
pub fn album_live(a: &str) -> bool {
    ["concert", "演唱会", "演唱會", "live at ", "live in "]
        .iter()
        .any(|x| a.to_lowercase().contains(x))
}
pub fn hints(song: &Song) -> Vec<String> {
    let stem = song
        .name
        .rsplit_once('.')
        .map_or(song.name.as_str(), |p| p.0);
    let mut parts = vec![];
    let t = plain(&song.tags.title);
    let a = song.tags.artist.trim();
    if !t.is_empty() {
        parts.push(format!("{a} {t}").trim().to_string());
    }
    let raw = LANG.replace(stem, "");
    let tokens: Vec<_> = SPLIT
        .split(&raw)
        .map(str::trim)
        .filter(|x| {
            !x.is_empty()
                && !NOISE.is_match(x)
                && !["live", "remix", "现场版", "現場版", "国语", "國語"]
                    .contains(&x.to_lowercase().as_str())
        })
        .take(8)
        .collect();
    if !tokens.is_empty() {
        let mut p = tokens.join(" ");
        if !a.is_empty() && !norm(&p).contains(&norm(a)) {
            p = format!("{a} {p}");
        }
        parts.push(p);
        if tokens.len() >= 3 {
            parts.push(tokens[..2].join(" "));
            parts.push(tokens[tokens.len() - 2..].join(" "));
        }
    }
    let mut seen = BTreeSet::new();
    parts.retain(|s| !norm(s).is_empty() && seen.insert(norm(s)));
    parts
        .into_iter()
        .map(|s| s.chars().take(140).collect())
        .collect()
}
pub fn album_fit(a: &str, b: &str) -> bool {
    static COMP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\s*[(（]新[歌曲]\s*[+＋]\s*精[选選][)）]$").unwrap());
    let key = |s: &str| {
        norm(&COMP.replace(
            s.trim_end_matches(" - EP").trim_end_matches(" - Single"),
            "",
        ))
        .replace('³', "3")
    };
    !key(a).is_empty() && key(a) == key(b)
}
pub fn base(t: &str) -> String {
    norm(&plain(t))
}
pub fn expected_versions(song: &Song) -> BTreeSet<&'static str> {
    let mut expected = versions(&song.tags.title);
    let stem = song
        .name
        .rsplit_once('.')
        .map_or(song.name.as_str(), |x| x.0);
    expected.extend(versions(stem));
    if album_live(&song.tags.album) {
        expected.insert("live");
    }
    if versions(&song.tags.album).contains("remaster") {
        expected.insert("remaster");
    }
    expected
}
pub fn found_versions(t: &Tags) -> BTreeSet<&'static str> {
    let mut found = versions(&t.title);
    if versions(&t.album).contains("remaster") {
        found.insert("remaster");
    }
    if album_live(&t.album) {
        found.insert("live");
    }
    found
}
pub fn versions_mismatch(expected: &BTreeSet<&'static str>, found: &BTreeSet<&'static str>) -> bool {
    expected.iter().any(|k| match *k {
        "cmn" => found.contains("yue"),
        "yue" => found.contains("cmn"),
        _ => !found.contains(k),
    }) || found
        .iter()
        .any(|k| !matches!(*k, "cmn" | "yue") && !expected.contains(k))
}
pub fn artists_compatible(a: &str, b: &str) -> bool {
    let na = norm(a);
    let nb = norm(b);
    if na.is_empty() || nb.is_empty() {
        return false;
    }
    if na == nb || na.contains(&nb) || nb.contains(&na) {
        return true;
    }
    let split = |s: &str| -> Vec<String> {
        s.split([',', '&', '、', '/', '×', '+'])
            .flat_map(|part| part.split(" feat. "))
            .flat_map(|part| part.split(" ft. "))
            .map(norm)
            .filter(|p| p.chars().count() >= 2)
            .collect()
    };
    let pa = split(a);
    let pb = split(b);
    pa.iter()
        .any(|x| pb.iter().any(|y| x == y || (x.chars().count() >= 4 && (x.contains(y) || y.contains(x)))))
}
pub fn titles_compatible(a: &str, b: &str) -> bool {
    let strip_feat = |s: &str| -> String {
        static FEAT: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)\s*[\(\[]?\s*(?:feat\.?|ft\.?|featuring)\s+[^\)\]]+[\)\]]?").unwrap()
        });
        base(&FEAT.replace_all(s, ""))
    };
    let ta = strip_feat(a);
    let tb = strip_feat(b);
    if ta.is_empty() || tb.is_empty() {
        return false;
    }
    ta == tb
        || (ta.chars().count() >= 5 && tb.chars().count() >= 5
            && strsim::normalized_levenshtein(&ta, &tb) >= 0.88)
}
pub fn is_cross_script_pair(a: &str, b: &str) -> bool {
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let a_has_non_ascii = a.chars().any(|c| !c.is_ascii() && c.is_alphabetic());
    let b_has_non_ascii = b.chars().any(|c| !c.is_ascii() && c.is_alphabetic());
    a_has_non_ascii != b_has_non_ascii
}
pub fn same_work(a: &Tags, b: &Tags) -> bool {
    titles_compatible(&a.title, &b.title)
        && (artists_compatible(&a.artist, &b.artist)
            || is_cross_script_pair(&a.artist, &b.artist)
            || (a.artist.trim().is_empty() && b.artist.trim().is_empty()))
}
pub fn acoustic_local_conflict(song: &Song, candidate: &Tags) -> Option<&'static str> {
    let expected = expected_versions(song);
    let found = found_versions(candidate);
    if versions_mismatch(&expected, &found) {
        return Some("版本线索不一致");
    }
    let local_title = base(&song.tags.title);
    let cand_title = base(&candidate.title);
    if !local_title.is_empty()
        && !cand_title.is_empty()
        && !titles_compatible(&song.tags.title, &candidate.title)
        && !local_title.starts_with(&cand_title)
        && !cand_title.starts_with(&local_title)
    {
        return Some("指纹候选与本地标题冲突");
    }
    if !song.tags.artist.trim().is_empty()
        && !candidate.artist.trim().is_empty()
        && !artists_compatible(&song.tags.artist, &candidate.artist)
    {
        return Some("指纹候选与本地艺人冲突");
    }
    None
}
fn score(song: &Song, c: &mut Candidate) {
    let t = &c.tags;
    let name = norm(song.name.rsplit_once('.').map_or(&song.name, |p| p.0));
    let (title, artist) = (base(&t.title), norm(&t.artist));
    let local = base(&song.tags.title);
    let named = norm(&song.tags.artist);
    let mut expected = versions(&song.tags.title);
    let stem = song
        .name
        .rsplit_once('.')
        .map_or(song.name.as_str(), |x| x.0);
    expected.extend(versions(stem));
    if album_live(&song.tags.album) {
        expected.insert("live");
    }
    let mut found = versions(&t.title);
    for (album, markers) in [(&song.tags.album, &mut expected), (&t.album, &mut found)] {
        if versions(album).contains("remaster") {
            markers.insert("remaster");
        }
    }
    if album_live(&t.album) {
        found.insert("live");
    }
    let mismatch = expected.iter().any(|k| match *k {
        "cmn" => found.contains("yue"),
        "yue" => found.contains("cmn"),
        _ => !found.contains(k),
    }) || found
        .iter()
        .any(|k| !matches!(*k, "cmn" | "yue") && !expected.contains(k));
    let delta = c.ms.abs_diff(song.duration);
    let exact_artist = !named.is_empty() && named == artist;
    let artist_in_file = !artist.is_empty()
        && name.contains(&artist)
        && ![
            "词", "曲", "作词", "作曲", "上传", "原唱", "lyricsby", "composer",
        ]
        .iter()
        .any(|prefix| name.contains(&format!("{prefix}{artist}")));
    let identity = exact_artist || artist_in_file;
    let exact = !title.is_empty()
        && (title == local
            || name.contains(&title)
                && (title.chars().count() >= 2 || SPLIT.split(stem).any(|s| norm(s) == title)));
    let near = title.chars().count() >= 5 && strsim::normalized_levenshtein(&local, &title) >= 0.90;
    let album = album_fit(&song.tags.album, &t.album);
    let bad = if title.is_empty() || artist.is_empty() {
        "缺少标题或艺人"
    } else if c.ms == 0 || song.duration == 0 {
        "缺少时长"
    } else if delta
        > if expected.contains("live") {
            5000
        } else {
            3000
        }
    {
        "时长不符"
    } else if mismatch {
        "版本线索不一致"
    } else if c.acoustic && !local.is_empty() && !local.starts_with(&title) && !near {
        "指纹候选与标题冲突"
    } else if c.acoustic
        && !named.is_empty()
        && !exact_artist
        && !artist.contains(&named)
        && !named.contains(&artist)
    {
        "指纹候选与艺人冲突"
    } else if !c.acoustic && !named.is_empty() && !exact_artist {
        "艺人不一致"
    } else if !c.acoustic && !local.is_empty() && local != title && !near {
        "歌名冲突"
    } else if !c.acoustic && !(exact || near && identity) {
        "标题缺少依据"
    } else if !c.acoustic && !identity {
        "缺少艺人佐证"
    } else {
        ""
    };
    if !bad.is_empty() {
        c.rank = 0;
        c.reason = bad.into();
        return;
    }
    c.rank = if c.acoustic { 150 } else { 0 }
        + if exact { 42 } else { 29 }
        + if identity { 30 } else { 0 }
        + if album { 20 } else { 0 }
        + if delta <= 1200 { 8 } else { 4 };
    c.reason = format!(
        "{} · 时长差 {:.2} 秒{}",
        if c.acoustic {
            "指纹关联"
        } else {
            "歌名与艺人匹配"
        },
        delta as f64 / 1000.,
        if album { " · 专辑一致" } else { "" }
    );
}
fn same(a: &Candidate, b: &Candidate) -> bool {
    if matches!(a.source.as_str(), "Shazam" | "ShazamIO-Rust")
        || matches!(b.source.as_str(), "Shazam" | "ShazamIO-Rust")
    {
        return titles_compatible(&a.tags.title, &b.tags.title)
            && artists_compatible(&a.tags.artist, &b.tags.artist)
            && a.ms.abs_diff(b.ms) <= 18000;
    }
    if !a.recording.is_empty() && !b.recording.is_empty() {
        return a.recording == b.recording;
    }
    let markers = |x: &Candidate| {
        let mut v = versions(&x.tags.title);
        if album_live(&x.tags.album) {
            v.insert("live");
        }
        v
    };
    let mut av = markers(a);
    let mut bv = markers(b);
    if av.contains("cmn") && bv.contains("yue") || av.contains("yue") && bv.contains("cmn") {
        return false;
    }
    for l in ["cmn", "yue"] {
        av.remove(l);
        bv.remove(l);
    }
    base(&a.tags.title) == base(&b.tags.title)
        && norm(&a.tags.artist) == norm(&b.tags.artist)
        && a.ms.abs_diff(b.ms) <= 3000
        && av == bv
}
pub fn decide(song: &Song, mut pool: Vec<Candidate>) -> Resolution {
    for c in &mut pool {
        score(song, c);
    }
    // With a title alone require two catalogues and a close duration, even for a partial result.
    if song.tags.artist.is_empty() {
        let agreed: Vec<_> = pool
            .iter()
            .filter(|c| {
                c.reason == "缺少艺人佐证"
                    && c.ms.abs_diff(song.duration) <= 1200
                    && base(&c.tags.title).chars().count() >= 2
                    && pool.iter().any(|d| {
                        d.source != c.source
                            && d.reason == "缺少艺人佐证"
                            && same(c, d)
                            && d.ms.abs_diff(song.duration) <= 1200
                    })
            })
            .map(|c| c.url.clone())
            .collect();
        for c in &mut pool {
            if c.reason == "缺少艺人佐证"
                && c.ms.abs_diff(song.duration) <= 1200
                && agreed.contains(&c.url)
            {
                c.rank = 70;
                c.reason = "两个目录的歌名、艺人和时长一致".into();
            }
        }
    }
    // A fingerprint may identify a recording without identifying a release.
    let fp: Vec<_> = pool
        .iter()
        .filter(|c| c.acoustic && c.rank > 0)
        .cloned()
        .collect();
    for c in &mut pool {
        if !c.acoustic
            && c.ms > 0
            && c.ms.abs_diff(song.duration) <= 3000
            && fp.iter().any(|a| same(a, c))
        {
            c.rank = c.rank.max(95);
            c.reason = "与指纹候选的曲名、艺人及长度相符".into();
        }
    }
    pool.sort_by_key(|c| (std::cmp::Reverse(c.rank), c.ms.abs_diff(song.duration)));
    pool.dedup_by(|a, b| a.url == b.url && a.tags == b.tags && a.recording == b.recording);
    let mut res = Resolution::empty("unresolved", "没有同时满足录音条件的候选");
    if let Some(best) = pool.first().filter(|v| v.rank > 0) {
        let supported: Vec<_> = pool
            .iter()
            .filter(|v| v.rank > 0 && same(best, v))
            .collect();
        let tied = pool
            .iter()
            .any(|v| v.rank > 0 && best.rank - v.rank <= 12 && !same(best, v));
        if tied || fp.iter().any(|v| !same(best, v)) {
            if pool
                .iter()
                .filter(|v| v.rank > 0 && (best.rank - v.rank <= 12 || v.acoustic))
                .all(|v| {
                    norm(&v.tags.title) == norm(&best.tags.title)
                        && norm(&v.tags.artist) == norm(&best.tags.artist)
                })
            {
                res.status = "partial".into();
                res.tags.title = best.tags.title.clone();
                res.tags.artist = best.tags.artist.clone();
                res.reason = "多条录音的歌名和艺人一致，无法区分版本".into();
            } else {
                res.reason = "多条不同录音同样符合，保留原标签".into();
            }
        } else {
            res.tags.title = best.tags.title.clone();
            res.tags.artist = best.tags.artist.clone();
            res.status = "partial".into();
            res.reason = format!("{}。发行版本未唯一确定", best.reason);
            let releases: Vec<_> = supported
                .iter()
                .filter(|v| !v.album_id.is_empty() && album_fit(&song.tags.album, &v.tags.album))
                .copied()
                .collect();
            // Never mix a date from one edition with a track position from another.
            let complete: Vec<_> = releases
                .iter()
                .filter(|v| crate::audio::valid_track(&v.tags.track))
                .copied()
                .collect();
            if let Some(r) = complete.first() {
                let conflict = complete.iter().any(|v| {
                    v.tags.track != r.tags.track
                        || (!v.tags.disc.is_empty()
                            && !r.tags.disc.is_empty()
                            && v.tags.disc.split('/').next() != r.tags.disc.split('/').next())
                        || (!v.tags.date.is_empty()
                            && !r.tags.date.is_empty()
                            && v.tags.date != r.tags.date)
                        || (r.source == v.source && r.album_id != v.album_id)
                });
                if !conflict {
                    res.status = "matched".into();
                    res.tags = r.tags.clone();
                    // A store's song releaseDate can predate its album. Keep it as evidence.
                    if r.source == "iTunes"
                        && !complete
                            .iter()
                            .any(|x| x.source == "MusicBrainz" && x.tags.date == r.tags.date)
                    {
                        res.tags.date.clear();
                    }
                    res.reason = format!("{} · 曲序取自同一发行条目", r.reason);
                } else {
                    res.tags.album = r.tags.album.clone();
                    let consensus = |values: Vec<&str>| {
                        let first = values[0];
                        let part = first.split('/').next().unwrap_or("");
                        if values.iter().all(|x| *x == first) {
                            first.to_string()
                        } else if values.iter().all(|x| x.split('/').next() == Some(part)) {
                            part.to_string()
                        } else {
                            String::new()
                        }
                    };
                    res.tags.disc =
                        consensus(complete.iter().map(|v| v.tags.disc.as_str()).collect());
                    if !res.tags.disc.is_empty() {
                        res.tags.track =
                            consensus(complete.iter().map(|v| v.tags.track.as_str()).collect());
                    }
                    if complete.iter().any(|v| v.source == "MusicBrainz") {
                        res.tags.date = consensus(
                            complete
                                .iter()
                                .map(|v| v.tags.date.split('-').next().unwrap_or(""))
                                .collect(),
                        );
                    }
                    res.reason = "同名专辑包含多个发行条目，仅保留一致的字段".into();
                }
            } else if let Some(r) = releases.first() {
                res.tags.album = r.tags.album.clone();
            }
        }
    }
    let mut sources = BTreeSet::new();
    for c in &pool {
        if sources.insert(&c.source) {
            res.evidence.push(c.clone());
        }
    }
    for c in &pool {
        if res.evidence.len() >= 6 {
            break;
        }
        if !res
            .evidence
            .iter()
            .any(|e| e.url == c.url && e.tags == c.tags)
        {
            res.evidence.push(c.clone());
        }
    }
    res.evidence.sort_by_key(|v| std::cmp::Reverse(v.rank));
    res
}
