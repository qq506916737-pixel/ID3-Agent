use crate::providers::Network;
use regex::Regex;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::LazyLock,
    time::Duration,
};

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";
const MAX_WEB_CACHE_ENTRIES: usize = 128;

/// One structured search clue fetched from a free, keyless public web or music search channel.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PublicSearchHit {
    /// Channel label: `"Bing"`, `"DuckDuckGo"`, `"Wikipedia"`, `"Kugou"`, `"QQMusic"`, `"NetEase"`, `"LRCLIB"`.
    pub source: String,
    /// Broad bucket: `"web"`, `"wiki"`, or `"music"`.
    pub kind: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub snippet: String,
    pub url: String,
    pub duration_ms: u64,
}

#[derive(Default)]
pub(crate) struct PublicWebCache {
    entries: HashMap<String, Vec<PublicSearchHit>>,
    order: VecDeque<String>,
}

impl PublicWebCache {
    pub(crate) fn get(&self, key: &str) -> Option<Vec<PublicSearchHit>> {
        self.entries.get(key).cloned()
    }

    pub(crate) fn insert(&mut self, key: String, hits: Vec<PublicSearchHit>) {
        if !self.entries.contains_key(&key) {
            while self.entries.len() >= MAX_WEB_CACHE_ENTRIES {
                if let Some(oldest) = self.order.pop_front() {
                    self.entries.remove(&oldest);
                } else {
                    break;
                }
            }
            self.order.push_back(key.clone());
        }
        self.entries.insert(key, hits);
    }
}

fn has_cjk(s: &str) -> bool {
    s.chars().any(|c| {
        matches!(
            c as u32,
            0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF
        )
    })
}

fn has_japanese_kana(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c as u32, 0x3040..=0x30FF))
}

fn decode_html_entities(raw: &str) -> String {
    static NUM_ENTITY_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"&#(?:x([0-9a-fA-F]{1,6})|([0-9]{1,7}));").unwrap());

    let named = raw
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&middot;", "·")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–");

    NUM_ENTITY_RE
        .replace_all(&named, |caps: &regex::Captures| {
            let cp = caps
                .get(1)
                .and_then(|h| u32::from_str_radix(h.as_str(), 16).ok())
                .or_else(|| caps.get(2).and_then(|d| d.as_str().parse::<u32>().ok()));
            cp.and_then(char::from_u32)
                .map(|c| c.to_string())
                .unwrap_or_else(|| caps[0].to_string())
        })
        .into_owned()
}

fn strip_html(raw: &str) -> String {
    static TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?is)<[^>]+>").unwrap());
    static WS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let no_tags = TAG_RE.replace_all(raw, " ");
    let decoded = decode_html_entities(&no_tags);
    WS_RE.replace_all(decoded.trim(), " ").into_owned()
}

fn clip(s: &str, max_chars: usize) -> String {
    s.trim().chars().take(max_chars).collect()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn unwrap_ddg_url(raw: &str) -> String {
    let decoded_href = decode_html_entities(raw.trim());
    if let Some(pos) = decoded_href.find("uddg=") {
        let rest = &decoded_href[pos + 5..];
        let enc = rest.split('&').next().unwrap_or("");
        let target = percent_decode(enc);
        if target.starts_with("http://") || target.starts_with("https://") {
            return clip(&target, 420);
        }
    }
    if decoded_href.starts_with("//") {
        return clip(&format!("https:{decoded_href}"), 420);
    }
    if decoded_href.starts_with("http://") || decoded_href.starts_with("https://") {
        return clip(&decoded_href, 420);
    }
    String::new()
}

async fn read_bounded_utf8(mut resp: reqwest::Response, max_bytes: usize) -> Option<String> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            let remain = max_bytes.saturating_sub(buf.len());
            buf.extend_from_slice(&chunk[..remain]);
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

/// Parses Bing public SERP HTML (`li.b_algo` blocks) into structured search hits.
pub fn parse_bing_html(html: &str, max_hits: usize) -> Vec<PublicSearchHit> {
    static ALGO_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?is)<li\s+class="b_algo"[^>]*>(.*?)</li>"#).unwrap());
    static H2_LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<h2[^>]*>.*?<a[^>]*href="([^"]+)"[^>]*>(.*?)</a>.*?</h2>"#).unwrap()
    });
    static P_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"(?is)<p[^>]*>(.*?)</p>"#).unwrap());

    let mut out = Vec::new();
    for cap in ALGO_RE.captures_iter(html) {
        if out.len() >= max_hits {
            break;
        }
        let block = &cap[1];
        let Some(link_cap) = H2_LINK_RE.captures(block) else {
            continue;
        };
        let url = decode_html_entities(link_cap[1].trim());
        let title = clip(&strip_html(&link_cap[2]), 140);
        if title.is_empty() || (!url.starts_with("http://") && !url.starts_with("https://")) {
            continue;
        }
        let snippet = P_RE
            .captures_iter(block)
            .map(|p| strip_html(&p[1]))
            .find(|s| s.chars().count() >= 8)
            .map(|s| clip(&s, 180))
            .unwrap_or_default();
        out.push(PublicSearchHit {
            source: "Bing".into(),
            kind: "web".into(),
            title,
            snippet,
            url: clip(&url, 420),
            ..Default::default()
        });
    }
    out
}

/// Parses DuckDuckGo HTML endpoint (`html.duckduckgo.com/html/`) results.
pub fn parse_ddg_html(html: &str, max_hits: usize) -> Vec<PublicSearchHit> {
    static LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<a[^>]*class="[^"]*result__a[^"]*"[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#)
            .unwrap()
    });
    static SNIP_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)class="[^"]*result__snippet[^"]*"[^>]*>(.*?)</(?:a|div|span)>"#)
            .unwrap()
    });

    let snippets: Vec<String> = SNIP_RE
        .captures_iter(html)
        .map(|c| clip(&strip_html(&c[1]), 180))
        .collect();

    let mut out = Vec::new();
    for (idx, cap) in LINK_RE.captures_iter(html).enumerate() {
        if out.len() >= max_hits {
            break;
        }
        let url = unwrap_ddg_url(&cap[1]);
        let title = clip(&strip_html(&cap[2]), 140);
        if title.is_empty() || url.is_empty() {
            continue;
        }
        let snippet = snippets.get(idx).cloned().unwrap_or_default();
        out.push(PublicSearchHit {
            source: "DuckDuckGo".into(),
            kind: "web".into(),
            title,
            snippet,
            url,
            ..Default::default()
        });
    }
    out
}

/// Parses DuckDuckGo Lite endpoint (`lite.duckduckgo.com/lite/`) fallback results.
pub fn parse_ddg_lite_html(html: &str, max_hits: usize) -> Vec<PublicSearchHit> {
    static LINK_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?is)<a[^>]*href=['"]([^'"]+)['"][^>]*class=['"]result-link['"][^>]*>(.*?)</a>|<a[^>]*class=['"]result-link['"][^>]*href=['"]([^'"]+)['"][^>]*>(.*?)</a>"#,
        )
        .unwrap()
    });
    static SNIP_RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?is)<td[^>]*class=['"]result-snippet['"][^>]*>(.*?)</td>"#).unwrap()
    });

    let snippets: Vec<String> = SNIP_RE
        .captures_iter(html)
        .map(|c| clip(&strip_html(&c[1]), 180))
        .collect();

    let mut out = Vec::new();
    for (idx, cap) in LINK_RE.captures_iter(html).enumerate() {
        if out.len() >= max_hits {
            break;
        }
        let raw_href = cap
            .get(1)
            .or_else(|| cap.get(3))
            .map(|m| m.as_str())
            .unwrap_or("");
        let raw_title = cap
            .get(2)
            .or_else(|| cap.get(4))
            .map(|m| m.as_str())
            .unwrap_or("");
        let url = unwrap_ddg_url(raw_href);
        let title = clip(&strip_html(raw_title), 140);
        if title.is_empty() || url.is_empty() {
            continue;
        }
        let snippet = snippets.get(idx).cloned().unwrap_or_default();
        out.push(PublicSearchHit {
            source: "DuckDuckGo".into(),
            kind: "web".into(),
            title,
            snippet,
            url,
            ..Default::default()
        });
    }
    out
}

/// Parses MediaWiki (`zh`/`en`/`ja` Wikipedia) public JSON search responses.
pub fn parse_wikipedia_json(doc: &Value, lang: &str, max_hits: usize) -> Vec<PublicSearchHit> {
    let mut out = Vec::new();
    for item in doc["query"]["search"]
        .as_array()
        .into_iter()
        .flatten()
        .take(max_hits)
    {
        let title = clip(item["title"].as_str().unwrap_or(""), 120);
        if title.is_empty() {
            continue;
        }
        let snippet = clip(&strip_html(item["snippet"].as_str().unwrap_or("")), 180);
        let slug = title.replace(' ', "_");
        out.push(PublicSearchHit {
            source: format!("Wikipedia-{lang}"),
            kind: "wiki".into(),
            title,
            snippet,
            url: format!("https://{lang}.wikipedia.org/wiki/{slug}"),
            ..Default::default()
        });
    }
    out
}

/// Parses Kugou public v2 search JSON (`songsearch.kugou.com`).
pub fn parse_kugou_json(doc: &Value, max_hits: usize) -> Vec<PublicSearchHit> {
    let mut out = Vec::new();
    for item in doc["data"]["lists"]
        .as_array()
        .into_iter()
        .flatten()
        .take(max_hits)
    {
        let title = clip(&strip_html(item["SongName"].as_str().unwrap_or("")), 120);
        let artist = clip(
            &strip_html(item["SingerName"].as_str().unwrap_or("")),
            100,
        );
        if title.is_empty() {
            continue;
        }
        let album = clip(&strip_html(item["AlbumName"].as_str().unwrap_or("")), 100);
        let dur_s = item["Duration"].as_u64().unwrap_or(0);
        let hash = item["FileHash"].as_str().unwrap_or("").trim();
        let url = if !hash.is_empty() {
            format!("https://www.kugou.com/song/#hash={hash}")
        } else {
            String::new()
        };
        out.push(PublicSearchHit {
            source: "Kugou".into(),
            kind: "music".into(),
            title,
            artist,
            album,
            url,
            duration_ms: dur_s.saturating_mul(1000),
            ..Default::default()
        });
    }
    out
}

/// Parses QQ Music public smartbox JSON (`c.y.qq.com`).
pub fn parse_qqmusic_json(doc: &Value, max_hits: usize) -> Vec<PublicSearchHit> {
    let mut album_by_song: HashMap<String, String> = HashMap::new();
    for alb in doc["data"]["album"]["itemlist"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let name = clip(alb["name"].as_str().unwrap_or(""), 100);
        let singer = clip(alb["singer"].as_str().unwrap_or(""), 100);
        if !name.is_empty() && !singer.is_empty() {
            album_by_song.insert(singer.to_ascii_lowercase(), name);
        }
    }

    let mut out = Vec::new();
    for item in doc["data"]["song"]["itemlist"]
        .as_array()
        .into_iter()
        .flatten()
        .take(max_hits)
    {
        let title = clip(item["name"].as_str().unwrap_or(""), 120);
        let artist = clip(item["singer"].as_str().unwrap_or(""), 100);
        if title.is_empty() {
            continue;
        }
        let mid = item["mid"].as_str().unwrap_or("").trim();
        let url = if !mid.is_empty() {
            format!("https://y.qq.com/n/ryqq/songDetail/{mid}")
        } else {
            String::new()
        };
        let album = album_by_song
            .get(&artist.to_ascii_lowercase())
            .cloned()
            .unwrap_or_default();
        out.push(PublicSearchHit {
            source: "QQMusic".into(),
            kind: "music".into(),
            title,
            artist,
            album,
            url,
            ..Default::default()
        });
    }
    out
}

/// Parses NetEase Cloud Music public search JSON (`music.163.com/api/search/get/web`).
pub fn parse_netease_json(doc: &Value, max_hits: usize) -> Vec<PublicSearchHit> {
    let mut out = Vec::new();
    for item in doc["result"]["songs"]
        .as_array()
        .into_iter()
        .flatten()
        .take(max_hits)
    {
        let title = clip(item["name"].as_str().unwrap_or(""), 120);
        if title.is_empty() {
            continue;
        }
        let artist = item["artists"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|a| a["name"].as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" / ");
        let album = clip(item["album"]["name"].as_str().unwrap_or(""), 100);
        let duration_ms = item["duration"].as_u64().unwrap_or(0);
        let id = item["id"].as_u64().unwrap_or(0);
        let url = if id > 0 {
            format!("https://music.163.com/#/song?id={id}")
        } else {
            String::new()
        };
        out.push(PublicSearchHit {
            source: "NetEase".into(),
            kind: "music".into(),
            title,
            artist: clip(&artist, 100),
            album,
            url,
            duration_ms,
            ..Default::default()
        });
    }
    out
}

/// Parses LRCLIB public track catalog search JSON (`lrclib.net/api/search`).
pub fn parse_lrclib_json(
    doc: &Value,
    song_duration_ms: u64,
    max_hits: usize,
) -> Vec<PublicSearchHit> {
    let mut out = Vec::new();
    for item in doc.as_array().into_iter().flatten().take(20) {
        let title = clip(
            item["trackName"]
                .as_str()
                .or_else(|| item["name"].as_str())
                .unwrap_or(""),
            120,
        );
        let artist = clip(item["artistName"].as_str().unwrap_or(""), 100);
        if title.is_empty() {
            continue;
        }
        let album = clip(item["albumName"].as_str().unwrap_or(""), 100);
        let dur_ms = (item["duration"].as_f64().unwrap_or(0.0) * 1000.0).round() as u64;
        let id = item["id"].as_u64().unwrap_or(0);
        out.push(PublicSearchHit {
            source: "LRCLIB".into(),
            kind: "music".into(),
            title,
            artist,
            album,
            url: if id > 0 {
                format!("https://lrclib.net/api/get/{id}")
            } else {
                String::new()
            },
            duration_ms: dur_ms,
            ..Default::default()
        });
    }
    if song_duration_ms > 0 {
        out.sort_by_key(|h| {
            if h.duration_ms > 0 {
                h.duration_ms.abs_diff(song_duration_ms)
            } else {
                u64::MAX
            }
        });
    }
    out.truncate(max_hits);
    out
}

async fn search_bing(client: &Client, query: &str) -> Vec<PublicSearchHit> {
    let zh = has_cjk(query);
    let (base, setlang, accept_lang) = if zh {
        (
            "https://cn.bing.com/search",
            "zh-Hans",
            "zh-CN,zh;q=0.9,en;q=0.6",
        )
    } else {
        (
            "https://www.bing.com/search",
            "en",
            "en-US,en;q=0.9,zh-TW;q=0.6",
        )
    };
    let resp = match client
        .get(base)
        .query(&[("q", query), ("setlang", setlang)])
        .header("User-Agent", BROWSER_UA)
        .header("Accept-Language", accept_lang)
        .timeout(Duration::from_secs(5))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Some(html) = read_bounded_utf8(resp, 450_000).await else {
        return Vec::new();
    };
    parse_bing_html(&html, 4)
}

async fn search_duckduckgo(client: &Client, query: &str) -> Vec<PublicSearchHit> {
    let accept_lang = if has_cjk(query) {
        "zh-CN,zh;q=0.9,en;q=0.7"
    } else {
        "en-US,en;q=0.9"
    };
    if let Ok(resp) = client
        .get("https://html.duckduckgo.com/html/")
        .query(&[("q", query)])
        .header("User-Agent", BROWSER_UA)
        .header("Accept-Language", accept_lang)
        .timeout(Duration::from_secs(5))
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Some(html) = read_bounded_utf8(resp, 300_000).await {
                let hits = parse_ddg_html(&html, 4);
                if !hits.is_empty() {
                    return hits;
                }
            }
        }
    }

    // Automatic fallback to DuckDuckGo Lite endpoint if HTML endpoint returns challenge/empty.
    let resp = match client
        .get("https://lite.duckduckgo.com/lite/")
        .query(&[("q", query)])
        .header("User-Agent", BROWSER_UA)
        .header("Accept-Language", accept_lang)
        .timeout(Duration::from_secs(5))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Some(html) = read_bounded_utf8(resp, 250_000).await else {
        return Vec::new();
    };
    parse_ddg_lite_html(&html, 4)
}

async fn search_wiki_lang(client: &Client, lang: &str, query: &str) -> Vec<PublicSearchHit> {
    let url = format!("https://{lang}.wikipedia.org/w/api.php");
    let resp = match client
        .get(&url)
        .query(&[
            ("action", "query"),
            ("list", "search"),
            ("format", "json"),
            ("utf8", "1"),
            ("srlimit", "3"),
            ("srsearch", query),
        ])
        .header("User-Agent", "ID3Genius/0.5 (public-music-lookup)")
        .timeout(Duration::from_secs(4))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Some(raw) = read_bounded_utf8(resp, 150_000).await else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    parse_wikipedia_json(&doc, lang, 3)
}

async fn search_wikipedia(client: &Client, query: &str) -> Vec<PublicSearchHit> {
    if has_japanese_kana(query) {
        let (mut ja, mut en) = tokio::join!(
            search_wiki_lang(client, "ja", query),
            search_wiki_lang(client, "en", query)
        );
        ja.truncate(2);
        en.truncate(2);
        ja.append(&mut en);
        ja
    } else if has_cjk(query) {
        let (mut zh, mut en) = tokio::join!(
            search_wiki_lang(client, "zh", query),
            search_wiki_lang(client, "en", query)
        );
        zh.truncate(2);
        en.truncate(2);
        zh.append(&mut en);
        zh
    } else {
        search_wiki_lang(client, "en", query).await
    }
}

async fn search_kugou(client: &Client, query: &str) -> Vec<PublicSearchHit> {
    let resp = match client
        .get("https://songsearch.kugou.com/song_search_v2")
        .query(&[
            ("keyword", query),
            ("page", "1"),
            ("pagesize", "4"),
            ("platform", "WebFilter"),
        ])
        .header("User-Agent", BROWSER_UA)
        .timeout(Duration::from_secs(4))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Some(raw) = read_bounded_utf8(resp, 200_000).await else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    parse_kugou_json(&doc, 4)
}

async fn search_qqmusic(client: &Client, query: &str) -> Vec<PublicSearchHit> {
    let resp = match client
        .get("https://c.y.qq.com/splcloud/fcgi-bin/smartbox_new.fcg")
        .query(&[("key", query), ("format", "json")])
        .header("User-Agent", BROWSER_UA)
        .header("Referer", "https://y.qq.com/")
        .timeout(Duration::from_secs(4))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Some(raw) = read_bounded_utf8(resp, 120_000).await else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    parse_qqmusic_json(&doc, 4)
}

async fn search_netease(client: &Client, query: &str) -> Vec<PublicSearchHit> {
    let resp = match client
        .get("https://music.163.com/api/search/get/web")
        .query(&[
            ("s", query),
            ("type", "1"),
            ("offset", "0"),
            ("total", "true"),
            ("limit", "4"),
        ])
        .header("User-Agent", BROWSER_UA)
        .header("Referer", "https://music.163.com/")
        .timeout(Duration::from_secs(4))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Some(raw) = read_bounded_utf8(resp, 180_000).await else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    parse_netease_json(&doc, 4)
}

async fn search_lrclib(client: &Client, query: &str, song_duration_ms: u64) -> Vec<PublicSearchHit> {
    let resp = match client
        .get("https://lrclib.net/api/search")
        .query(&[("q", query)])
        .header("User-Agent", "ID3Genius/0.5 (public-music-lookup)")
        .timeout(Duration::from_secs(4))
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r,
        _ => return Vec::new(),
    };
    let Some(raw) = read_bounded_utf8(resp, 300_000).await else {
        return Vec::new();
    };
    let Ok(doc) = serde_json::from_str::<Value>(&raw) else {
        return Vec::new();
    };
    parse_lrclib_json(&doc, song_duration_ms, 4)
}

/// Concurrently queries 7 free, keyless public web & music search channels using the user's local
/// egress IP (Bing, DuckDuckGo HTML/Lite, Wikipedia zh/en/ja, Kugou, QQ Music, NetEase, LRCLIB).
/// Results are deduplicated, duration-ranked for music hits, and cached in memory per session.
pub async fn search_public_sources(
    net: &Network,
    client: &Client,
    query: &str,
    song_duration_ms: u64,
) -> Vec<PublicSearchHit> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let cache_key = format!("{}|{}", crate::matching::norm(q), song_duration_ms / 1000);
    if let Ok(guard) = net.public_web_cache.lock() {
        if let Some(cached) = guard.get(&cache_key) {
            return cached;
        }
    }

    net.public_web.wait(300).await;

    let (bing, ddg, wiki, kugou, qq, netease, lrclib) = tokio::join!(
        search_bing(client, q),
        search_duckduckgo(client, q),
        search_wikipedia(client, q),
        search_kugou(client, q),
        search_qqmusic(client, q),
        search_netease(client, q),
        search_lrclib(client, q, song_duration_ms),
    );

    // 1. Collect music-specialized hits (ranked by duration proximity to the local audio file)
    let mut music_hits: Vec<PublicSearchHit> = Vec::new();
    music_hits.extend(kugou);
    music_hits.extend(qq);
    music_hits.extend(netease);
    music_hits.extend(lrclib);

    if song_duration_ms > 0 {
        music_hits.sort_by_key(|h| {
            let diff = if h.duration_ms > 0 {
                h.duration_ms.abs_diff(song_duration_ms)
            } else {
                25_000
            };
            let bucket: u8 = if h.duration_ms > 0 && diff <= 3_500 {
                0
            } else if h.duration_ms > 0 && diff <= 8_000 {
                1
            } else if h.duration_ms == 0 {
                2
            } else {
                3
            };
            (bucket, diff)
        });
    }

    let mut seen_music: HashSet<String> = HashSet::new();
    let mut selected_music: Vec<PublicSearchHit> = Vec::new();
    let mut per_source_music: HashMap<String, usize> = HashMap::new();
    for h in music_hits {
        let dedup = format!(
            "{}|{}|{}",
            crate::matching::norm(&h.title),
            crate::matching::norm(&h.artist),
            h.duration_ms / 2000
        );
        let cnt = per_source_music.entry(h.source.clone()).or_insert(0);
        if *cnt >= 3 || !seen_music.insert(dedup) {
            continue;
        }
        *cnt += 1;
        selected_music.push(h);
        if selected_music.len() >= 8 {
            break;
        }
    }

    // 2. Collect general web + encyclopedia hits (balanced across Bing, DuckDuckGo, Wikipedia)
    let mut web_hits: Vec<PublicSearchHit> = Vec::new();
    let mut seen_web: HashSet<String> = HashSet::new();
    for channel in [bing, ddg, wiki] {
        let mut taken = 0usize;
        for h in channel {
            let dedup = if !h.url.is_empty() {
                h.url.to_ascii_lowercase()
            } else {
                crate::matching::norm(&h.title)
            };
            if !seen_web.insert(dedup) {
                continue;
            }
            web_hits.push(h);
            taken += 1;
            if taken >= 3 || web_hits.len() >= 8 {
                break;
            }
        }
    }

    let mut combined = selected_music;
    combined.extend(web_hits);

    if let Ok(mut guard) = net.public_web_cache.lock() {
        guard.insert(cache_key, combined.clone());
    }
    combined
}

/// Formats a compact Chinese channel breakdown summary for diagnostics/notes.
pub fn format_source_summary(hits: &[PublicSearchHit]) -> String {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for h in hits {
        *counts.entry(h.source.as_str()).or_insert(0) += 1;
    }
    counts
        .into_iter()
        .map(|(k, v)| format!("{k} {v}"))
        .collect::<Vec<_>>()
        .join(" / ")
}

/// Converts public search hits into compact single-line summaries for the Path 1 LLM planner.
pub fn planner_lines(hits: &[PublicSearchHit], limit: usize) -> Vec<String> {
    hits.iter()
        .take(limit)
        .map(|h| {
            if h.kind == "music" {
                let dur = if h.duration_ms > 0 {
                    format!(" ({}s)", (h.duration_ms + 500) / 1000)
                } else {
                    String::new()
                };
                let alb = if !h.album.is_empty() {
                    format!(" [{}]", h.album)
                } else {
                    String::new()
                };
                format!("[{}] {} - {}{}{}", h.source, h.artist, h.title, alb, dur)
            } else if !h.snippet.is_empty() {
                format!(
                    "[{}] {} — {}",
                    h.source,
                    h.title,
                    clip(&h.snippet, 90)
                )
            } else {
                format!("[{}] {}", h.source, h.title)
            }
        })
        .collect()
}
