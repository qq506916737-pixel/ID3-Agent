//! Spotify Web Player JS bundle link, webpack chunk, and persisted GraphQL hash extraction.

use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

static BUNDLE_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"https://open\.spotifycdn\.com/cdn/build/web-player/[A-Za-z0-9._-]+\.js"#).unwrap()
});

static HASH_PAIR_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""([A-Za-z0-9_]+)"\s*,\s*"(?:query|mutation)"\s*,\s*"([0-9a-f]{64})""#).unwrap()
});

static APP_SERVER_CONFIG_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?s)<script\s+id=["']appServerConfig["'][^>]*>([^<]+)</script>"#,
    )
    .unwrap()
});

static WEBPACK_U_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\.u\s*=\s*(?:[\w$]+\s*=>|function\s*\()"#).unwrap()
});

static INT_CHUNK_MAP_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"\{\d+:"[^"]+"(?:,\d+:"[^"]+")*\}"#).unwrap()
});

static INT_CHUNK_ENTRY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(\d+):"([^"]+)""#).unwrap()
});

static HEX_HASH_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^[0-9a-f]{8,}$"#).unwrap()
});

/// Extract base64-encoded `appServerConfig` script body from `open.spotify.com` HTML.
pub fn extract_app_server_config(html: &str) -> Option<&str> {
    APP_SERVER_CONFIG_RE
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().trim())
}

/// Extract unique Spotify CDN Web Player JS bundle URLs from HTML.
pub fn extract_bundle_links(html: &str) -> Vec<String> {
    let mut out = Vec::new();
    for m in BUNDLE_LINK_RE.find_iter(html) {
        let s = m.as_str().to_string();
        if !out.contains(&s) {
            out.push(s);
        }
    }
    out
}

/// Extract persisted GraphQL `{ operationName -> sha256Hash }` entries from a JS bundle.
pub fn extract_hashes(js: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for caps in HASH_PAIR_RE.captures_iter(js) {
        if let (Some(op), Some(hash)) = (caps.get(1), caps.get(2)) {
            out.insert(op.as_str().to_string(), hash.as_str().to_string());
        }
    }
    out
}

/// Extract `{ chunkId -> name }` and `{ chunkId -> hash }` maps embedded in webpack's `.u=` JS loader.
pub fn extract_mappings(js: &str) -> (HashMap<String, String>, HashMap<String, String>) {
    let start_offset = WEBPACK_U_RE.find(js).map(|m| m.end()).unwrap_or(0);
    let search_slice = &js[start_offset..];

    let mut maps: Vec<HashMap<String, String>> = Vec::new();
    let max_maps = if start_offset > 0 { 2 } else { 16 };
    for m in INT_CHUNK_MAP_RE.find_iter(search_slice).take(max_maps) {
        let mut map = HashMap::new();
        for caps in INT_CHUNK_ENTRY_RE.captures_iter(m.as_str()) {
            if let (Some(k), Some(v)) = (caps.get(1), caps.get(2)) {
                map.insert(k.as_str().to_string(), v.as_str().to_string());
            }
        }
        if !map.is_empty() {
            maps.push(map);
        }
    }

    if maps.len() < 2 {
        return (HashMap::new(), HashMap::new());
    }

    let hash_score = |m: &HashMap<String, String>| -> usize {
        m.values().filter(|v| HEX_HASH_RE.is_match(v)).count()
    };

    let (hash_idx, _) = maps
        .iter()
        .enumerate()
        .max_by_key(|(_, m)| hash_score(m))
        .unwrap();
    let hash_map = maps[hash_idx].clone();

    if hash_score(&hash_map) > 0 {
        let name_map = maps
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != hash_idx)
            .max_by_key(|(_, m)| m.keys().filter(|k| hash_map.contains_key(*k)).count())
            .map(|(_, m)| m.clone())
            .unwrap_or_default();
        return (name_map, hash_map);
    }

    let idx = if maps.len() >= 5 { 3 } else { maps.len() - 2 };
    (maps[idx + 1].clone(), maps[idx].clone())
}

/// Combine extracted webpack chunk names & hashes into full Spotify CDN JS URLs.
pub fn combine_chunks(
    names: &HashMap<String, String>,
    hashes: &HashMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for (id, name) in names {
        if let Some(hash) = hashes.get(id) {
            let url = format!("https://open.spotifycdn.com/cdn/build/web-player/{name}.{hash}.js");
            if !out.contains(&url) {
                out.push(url);
            }
        }
    }
    out
}
