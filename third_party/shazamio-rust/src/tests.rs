use crate::*;
use serde_json::json;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};

fn probe_flac() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../shazamio-core-rust/tests/data/probe.flac")
}

struct MockResponse {
    status: u16,
    reason: &'static str,
    content_type: &'static str,
    headers: Vec<(String, String)>,
    body: String,
}

impl MockResponse {
    fn json(status: u16, body: serde_json::Value) -> Self {
        Self {
            status,
            reason: if status == 200 { "OK" } else { "ERR" },
            content_type: "application/json",
            headers: vec![],
            body: body.to_string(),
        }
    }

    fn text(status: u16, content_type: &'static str, body: impl Into<String>) -> Self {
        Self {
            status,
            reason: if status == 200 { "OK" } else { "ERR" },
            content_type,
            headers: vec![],
            body: body.into(),
        }
    }
}

fn spawn_mock_server<F>(max_requests: usize, handler: F) -> (String, Arc<Mutex<Vec<String>>>)
where
    F: Fn(&str, &str) -> MockResponse + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_clone = Arc::clone(&seen);
    let handler = Arc::new(handler);

    std::thread::spawn(move || {
        for _ in 0..max_requests {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
            let mut buf = vec![0u8; 65536];
            let mut data = Vec::new();
            let mut header_end = None;
            let mut content_len = 0usize;
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        data.extend_from_slice(&buf[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                let head = String::from_utf8_lossy(&data[..pos]);
                                for line in head.lines() {
                                    if let Some((k, v)) = line.split_once(':') {
                                        if k.trim().eq_ignore_ascii_case("content-length") {
                                            content_len = v.trim().parse().unwrap_or(0);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(end) = header_end {
                            if data.len() >= end + content_len {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            let req_str = String::from_utf8_lossy(&data).into_owned();
            let first_line = req_str.lines().next().unwrap_or("").to_string();
            let mut parts = first_line.split_whitespace();
            let method = parts.next().unwrap_or("GET").to_string();
            let path = parts.next().unwrap_or("/").to_string();
            seen_clone
                .lock()
                .unwrap()
                .push(format!("{method} {path}"));

            let resp = handler(&method, &path);
            let mut raw = format!(
                "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
                resp.status,
                resp.reason,
                resp.content_type,
                resp.body.len()
            );
            for (k, v) in resp.headers {
                raw.push_str(&format!("{k}: {v}\r\n"));
            }
            raw.push_str("\r\n");
            raw.push_str(&resp.body);
            let _ = stream.write_all(raw.as_bytes());
        }
    });

    (format!("http://{addr}"), seen)
}

fn mock_shazam(base: &str, device: Device, attempts: u32) -> Shazam {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(4))
        .build()
        .unwrap();
    let http = Arc::new(ShazamHttpClient::with_client(
        client,
        RetryOptions::fast_for_tests(attempts),
    ));
    Shazam::with_http_client(
        ShazamConfig {
            language: "en-US".into(),
            endpoint_country: "GB".into(),
            segment_duration_seconds: 4,
            recognition_device: device,
            strict_sections: true,
            retry: RetryOptions::fast_for_tests(attempts),
            endpoints: Endpoints::with_base(base),
            fixed_user_agent: Some(USER_AGENTS[0].into()),
        },
        http,
    )
    .unwrap()
}

#[test]
fn track_missing_paths_fall_back_to_defaults_and_preserve_extra() {
    let payload = json!({
        "key": "47440537",
        "title": "Arrival To Earth",
        "subtitle": "Steve Jablonsky",
        "images": {"coverarthq": "https://images.example/cover.jpg"},
        "hub": {"actions": [{"uri": "a", "id": "12345"}, {"uri": "ringtone://example"}]},
        "artists": [{"id": "42", "adamid": "21402948"}],
        "genres": {"primary": "Soundtrack"},
        "isrc": "USA2P0700146"
    });
    let track = Serialize::track(&payload).unwrap();
    assert_eq!(track.key, 47440537);
    assert_eq!(track.title, "Arrival To Earth");
    assert_eq!(track.subtitle, "Steve Jablonsky");
    assert_eq!(track.artist_id.as_deref(), Some("21402948"));
    assert_eq!(track.shazam_url, "https://www.shazam.com/track/47440537");
    assert_eq!(
        track.photo_url.as_deref(),
        Some("https://images.example/cover.jpg")
    );
    assert_eq!(track.apple_music_url, None);
    assert_eq!(track.ringtone.as_deref(), Some("ringtone://example"));
    assert_eq!(track.apple_track_id.as_deref(), Some("12345"));
    assert!(track.providers.is_empty());
    assert_eq!(track.spotify_uri, None);
    assert_eq!(track.spotify_uri_query, None);
    assert_eq!(
        track.youtube_link,
        "https://cdn.shazam.com/video/v3/-/GB/iphone/47440537/youtube/video?q=Steve+Jablonsky+%22Arrival+To+Earth%22"
    );
    assert_eq!(track.primary_genre(), Some("Soundtrack"));
    assert_eq!(track.isrc(), Some("USA2P0700146"));
}

#[test]
fn track_spotify_provider_and_apple_music_query_stripping() {
    let payload = json!({
        "key": "47440537",
        "title": "Arrival To Earth",
        "subtitle": "Steve Jablonsky",
        "hub": {
            "options": [{
                "actions": [{"uri": "https://music.apple.com/gb/album/arrival/123?i=456&uo=4"}]
            }],
            "providers": [
                {
                    "caption": "Open in Spotify",
                    "type": "SPOTIFY",
                    "actions": [{
                        "name": "hub:spotify:searchdeeplink",
                        "type": "uri",
                        "uri": "spotify:search:Arrival%20To%20Earth%20Steve%20Jablonsky"
                    }]
                },
                {
                    "caption": "Open in Deezer",
                    "type": "DEEZER",
                    "actions": [{
                        "name": "hub:deezer:searchdeeplink",
                        "type": "uri",
                        "uri": "deezer-query://www.deezer.com/play?query=x"
                    }]
                }
            ]
        }
    });
    let track = Serialize::track(&payload).unwrap();
    assert_eq!(
        track.apple_music_url.as_deref(),
        Some("https://music.apple.com/gb/album/arrival/123")
    );
    assert_eq!(
        track.spotify_uri.as_deref(),
        Some("spotify:search:Arrival%20To%20Earth%20Steve%20Jablonsky")
    );
    assert_eq!(
        track.spotify_uri_query.as_deref(),
        Some("Arrival%20To%20Earth%20Steve%20Jablonsky")
    );
    assert_eq!(track.providers.len(), 2);
}

#[test]
fn sections_discriminate_by_type_and_extract_metadata() {
    let payload = json!({
        "key": "1",
        "title": "t",
        "subtitle": "s",
        "sections": [
            {
                "type": "SONG",
                "metapages": [],
                "tabname": "Song",
                "metadata": [
                    {"title": "Album", "text": "Transformers"},
                    {"title": "Label", "text": "Warner"},
                    {"title": "Released", "text": "2007"}
                ]
            },
            {"type": "VIDEO", "tabname": "Video", "youtubeurl": "https://youtu.be/x"},
            {
                "type": "ARTIST",
                "id": "10194644",
                "name": "Steve Jablonsky",
                "verified": false,
                "url": "https://related-lookalike.example",
                "actions": [{"type": "artist", "id": "10194644"}],
                "tabname": "Artist",
                "toptracks": {"url": "https://tracks.example/top"}
            },
            {
                "type": "LYRICS",
                "tabname": "Lyrics",
                "text": ["Line 1", "Line 2"],
                "footer": "Writer(s): Test",
                "beacondata": {"lyricsid": "99", "providername": "musixmatch"}
            },
            {"type": "RELATED", "url": "https://related.example", "tabname": "Related"}
        ]
    });
    let track = Serialize::track(&payload).unwrap();
    assert_eq!(track.sections.len(), 5);
    assert!(matches!(track.sections[0], TrackSection::Song(_)));
    assert!(matches!(track.sections[1], TrackSection::Video(_)));
    assert!(matches!(track.sections[2], TrackSection::Artist(_)));
    assert!(matches!(track.sections[3], TrackSection::Lyrics(_)));
    assert!(matches!(track.sections[4], TrackSection::Related(_)));
    assert_eq!(track.youtube_link, "https://youtu.be/x");
    assert_eq!(track.album(), Some("Transformers"));
    assert_eq!(track.label(), Some("Warner"));
    assert_eq!(track.released(), Some("2007"));
    assert_eq!(track.lyrics_section().unwrap().text.len(), 2);
    assert_eq!(track.related_url(), Some("https://related.example"));
}

#[test]
fn strict_mode_rejects_unknown_section_while_lenient_mode_skips_it() {
    let payload = json!({
        "key": "1",
        "title": "t",
        "subtitle": "s",
        "sections": [{"type": "MUSIC_VIDEO", "tabname": "Video"}]
    });
    assert!(matches!(
        TrackInfo::parse_with_options(&payload, &Endpoints::default(), true),
        Err(ShazamError::BadParseData(_))
    ));
    let lenient = TrackInfo::parse_with_options(&payload, &Endpoints::default(), false).unwrap();
    assert!(lenient.sections.is_empty());
}

#[test]
fn no_match_carries_retry_hint_and_youtube_without_actions_has_no_uri() {
    let no_match = json!({
        "tagid": "11111111-1111-7111-8111-111111111111",
        "retryms": 7000,
        "matches": [],
        "extra_key": 1
    });
    let ans = Serialize::full_track(&no_match).unwrap();
    assert_eq!(ans.retry_ms, Some(7000));
    assert!(ans.matches.is_empty());
    assert!(ans.track.is_none());
    assert_eq!(ans.extra.get("extra_key"), Some(&json!(1)));

    let video = Serialize::youtube(&json!({
        "caption": "c",
        "image": {"dimensions": {"width": 1, "height": 1}, "url": "https://image.example"},
        "actions": []
    }))
    .unwrap();
    assert_eq!(video.uri, None);
}

#[test]
fn apple_mapping_and_itunes_parsing_rules() {
    assert_eq!(
        parse_apple_to_shazam_keys(r#"{"1125281672":"325127876"}"#).unwrap(),
        std::collections::HashMap::from([("1125281672".into(), "325127876".into())])
    );
    assert!(matches!(
        parse_apple_to_shazam_keys(r#"{"error":{"msg":"Could not fetch ids"}}"#),
        Err(ShazamError::BadAppleIds(_))
    ));
    assert!(matches!(
        parse_apple_to_shazam_keys("<!doctype html>\n"),
        Err(ShazamError::BadParseData(_))
    ));
    assert!(matches!(
        parse_apple_to_shazam_keys(r#"["325127876"]"#),
        Err(ShazamError::BadParseData(_))
    ));

    let itunes = r#"{"resultCount":2,"results":[{"trackId":697195462},{"trackId":697402071}]}"#;
    assert_eq!(parse_itunes_track_ids(itunes).unwrap(), vec![697195462, 697402071]);
    assert!(matches!(
        parse_itunes_track_ids("<!doctype html>\n"),
        Err(ShazamError::BadParseData(_))
    ));
}

#[test]
fn chart_csv_skips_bom_preamble_and_odd_rows() {
    let payload = "\u{feff}\n\"Monday, 14 September 2026 [performance over the past 7 days]\"\nRank,Artist,Title\n1,\"HUGEL, Imael Angel & Ultra Naté\",\"Movin' To The Sun\"\n2,\"Imael Angel\",\"BAD TIMES\"\n3,\"Bad\",\"Row\",\"Extra\"\n4,\"Short\"\n5,\"HUGEL\",\"Morenita\"\n";
    let tracks = parse_chart_csv(payload).unwrap();
    assert_eq!(tracks.len(), 3);
    assert_eq!(tracks[0].rank, 1);
    assert_eq!(tracks[0].title, "Movin' To The Sun");
    assert_eq!(tracks[2].rank, 5);
    assert!(matches!(
        parse_chart_csv("<!doctype html>\n"),
        Err(ShazamError::BadParseData(_))
    ));
}

#[test]
fn window_warnings_and_enums_validation() {
    assert!(window_warning(12).is_none());
    assert!(window_warning(10).unwrap().contains("12 s window"));
    assert!(window_warning(15).unwrap().contains("returns no matches"));
    assert_eq!("android".parse::<Device>().unwrap(), Device::Android);
    assert!("unsupported".parse::<Device>().is_err());
    assert_eq!("hip-hop-rap".parse::<GenreMusic>().unwrap(), GenreMusic::HipHopRap);
    assert_eq!(GenreMusic::ALL.len(), 17);
}

#[tokio::test]
async fn recognize_skew_filtering_device_routes_and_retry() {
    let tag_id = "0B9D4C34-6D3A-4F0B-9A4E-2B1C8E7F6A51";
    let call_count = Arc::new(AtomicUsize::new(0));
    let cc = Arc::clone(&call_count);

    let (base, seen) = spawn_mock_server(4, move |method, path| {
        let n = cc.fetch_add(1, Ordering::SeqCst);
        if path.contains("/-/tag/") {
            if n == 0 {
                // First call simulates transient 429 retry!
                return MockResponse::text(429, "text/plain", "slow down");
            }
            let skew = if n == 1 { 0.0005 } else { 0.004 };
            return MockResponse::json(
                200,
                json!({
                    "tagid": tag_id,
                    "matches": [{"id": "53982678", "offset": 12.0, "timeskew": skew, "frequencyskew": 0.0}],
                    "track": {"key": "53982678", "title": "I Will Survive", "subtitle": "Gloria Gaynor"}
                }),
            );
        }
        if method == "GET" && path.contains("/iphone/-/track/53982678") {
            return MockResponse::json(
                200,
                json!({"key": "53982678", "title": "I Will Survive", "subtitle": "Gloria Gaynor"}),
            );
        }
        MockResponse::text(404, "text/plain", "not found")
    });

    let shazam = mock_shazam(&base, Device::Android, 3);
    // Rejects invalid max_skew (0, negative, NaN) before sending any request
    assert!(matches!(
        shazam.recognize_path(probe_flac(), None, Some(0.0), None).await,
        Err(ShazamError::InvalidArgument(_))
    ));
    assert!(matches!(
        shazam.recognize_path(probe_flac(), None, Some(f64::NAN), None).await,
        Err(ShazamError::InvalidArgument(_))
    ));

    // Call 1: 429 then retry succeeds with skew 0.0005 <= 0.001
    let ok = shazam
        .recognize_path(probe_flac(), None, Some(0.001), None)
        .await
        .unwrap();
    assert_eq!(ok.track.as_ref().unwrap().key, 53982678);

    // Call 2: skew 0.004 > 0.001 rejected -> matches=[], track=None
    let rejected = shazam
        .recognize_path(probe_flac(), None, Some(0.001), None)
        .await
        .unwrap();
    assert!(rejected.matches.is_empty());
    assert!(rejected.track.is_none());

    // track_about stays on /iphone/ even when recognition_device is Android
    let about = shazam.track_about(53982678, None).await.unwrap();
    assert_eq!(about.title, "I Will Survive");

    let paths = seen.lock().unwrap();
    assert!(paths[0].contains("/android/-/tag/"));
    assert!(paths.last().unwrap().contains("/iphone/-/track/53982678"));
}

#[tokio::test]
async fn search_tracks_via_itunes_maps_individually_and_deduplicates_in_order() {
    let (base, seen) = spawn_mock_server(6, move |_method, path| {
        if path.starts_with("/itunes/search") {
            return MockResponse::text(
                200,
                "text/javascript; charset=utf-8",
                r#"{"resultCount":3,"results":[{"trackId":101},{"trackId":102},{"trackId":103}]}"#,
            );
        }
        if path.ends_with("/a2st/GB/en-US/101") {
            return MockResponse::text(200, "application/octet-stream", r#"{"101":"500"}"#);
        }
        if path.ends_with("/a2st/GB/en-US/102") {
            // Maps to SAME track key 500 -> should be deduplicated
            return MockResponse::text(200, "application/octet-stream", r#"{"102":"500"}"#);
        }
        if path.ends_with("/a2st/GB/en-US/103") {
            return MockResponse::text(200, "application/octet-stream", r#"{"103":"600"}"#);
        }
        if path.contains("/track/500") {
            return MockResponse::json(200, json!({"key": "500", "title": "First", "subtitle": "A"}));
        }
        if path.contains("/track/600") {
            return MockResponse::json(200, json!({"key": "600", "title": "Second", "subtitle": "B"}));
        }
        MockResponse::text(404, "text/plain", "missing")
    });

    let shazam = mock_shazam(&base, Device::Iphone, 1);
    assert!(matches!(
        shazam.search_tracks_via_itunes("test", 0, None).await,
        Err(ShazamError::InvalidArgument(_))
    ));
    assert!(matches!(
        shazam.search_tracks_via_itunes("test", 201, None).await,
        Err(ShazamError::InvalidArgument(_))
    ));
    assert!(matches!(
        shazam.track_keys_from_apple_ids(&[], None).await,
        Err(ShazamError::BadAppleIds(_))
    ));

    let tracks = shazam.search_tracks_via_itunes("daft punk", 3, None).await.unwrap();
    let keys: Vec<u64> = tracks.iter().map(|t| t.key).collect();
    assert_eq!(keys, vec![500, 600]);
    // Verify individual mapping requests (not batched comma list)
    let paths = seen.lock().unwrap();
    assert!(paths.iter().any(|p| p.ends_with("/a2st/GB/en-US/101")));
    assert!(paths.iter().any(|p| p.ends_with("/a2st/GB/en-US/102")));
    assert!(paths.iter().any(|p| p.ends_with("/a2st/GB/en-US/103")));
}

#[tokio::test]
async fn geo_service_charts_and_youtube_data() {
    let (base, _seen) = spawn_mock_server(4, move |_method, path| {
        if path == "/services/charts/locations" {
            return MockResponse::json(
                200,
                json!({
                    "countries": [
                        {"id": "BY", "urlName": "belarus", "cities": [{"name": "Moscow", "urlName": "moscow-by"}]},
                        {"id": "RU", "urlName": "russia", "cities": [
                            {"name": "Kazan", "urlName": "kazan"},
                            {"name": "Moscow", "urlName": "moscow"},
                            {"name": "Moscow", "urlName": "moscow-oblast"}
                        ]}
                    ]
                }),
            );
        }
        if path == "/services/charts/csv/top-50/russia/moscow/" {
            return MockResponse::text(
                200,
                "text/csv; charset=utf-8",
                "Rank,Artist,Title\n1,Artist1,Song1\n2,Artist2,Song2\n3,Artist3,Song3\n",
            );
        }
        if path.starts_with("/video/v3/") {
            return MockResponse::json(
                200,
                json!({
                    "caption": "Gloria Gaynor - I Will Survive",
                    "image": {"dimensions": {"width": 1280, "height": 720}, "url": "https://img.example/1.jpg"},
                    "actions": [{"name": "video:youtube", "type": "webview", "uri": "https://youtu.be/6dYWe1c3OyU?autoplay=1"}]
                }),
            );
        }
        MockResponse::text(404, "text/html", "<html>not found</html>")
    });

    let shazam = mock_shazam(&base, Device::Iphone, 1);
    let city_tracks = shazam
        .top_city_tracks("RU", "Moscow", Some(2), 1, None)
        .await
        .unwrap();
    assert_eq!(city_tracks.len(), 2);
    assert_eq!(city_tracks[0].rank, 2);
    assert_eq!(city_tracks[1].rank, 3);

    // Unknown city and country errors (served from cached locations without extra request)
    assert!(matches!(
        shazam.top_city_tracks("RU", "Minsk", None, 0, None).await,
        Err(ShazamError::BadCityName(_))
    ));
    assert!(matches!(
        shazam.top_country_tracks("ZZ", None, 0, None).await,
        Err(ShazamError::BadCountryName(_))
    ));

    let yt = shazam
        .get_youtube_data(&format!("{base}/video/v3/-/GB/iphone/1/youtube/video?q=test"), None)
        .await
        .unwrap();
    assert_eq!(yt.caption, "Gloria Gaynor - I Will Survive");
    assert_eq!(yt.uri.as_deref(), Some("https://youtu.be/6dYWe1c3OyU?autoplay=1"));
}

#[tokio::test]
async fn multi_window_aggregates_votes_and_recovers_after_first_window_miss() {
    let tag_id = "0B9D4C34-6D3A-4F0B-9A4E-2B1C8E7F6A51";
    let calls = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&calls);

    let (base, _seen) = spawn_mock_server(3, move |_method, _path| {
        let idx = c.fetch_add(1, Ordering::SeqCst);
        if idx == 0 {
            // Window 0 misses
            MockResponse::json(200, json!({"tagid": tag_id, "retryms": 7000, "matches": []}))
        } else {
            // Window 1 matches with low skew
            MockResponse::json(
                200,
                json!({
                    "tagid": tag_id,
                    "matches": [{"id": "999", "offset": 4.2, "timeskew": 0.0002, "frequencyskew": -0.0001}],
                    "track": {"key": "999", "title": "Recovered Song", "subtitle": "Artist X"}
                }),
            )
        }
    });

    let shazam = mock_shazam(&base, Device::Iphone, 1);
    let multi = shazam
        .recognize_multi_window_path(probe_flac(), None, Some(SearchParams::new(3).unwrap()), Some(0.005), 3, None)
        .await
        .unwrap();
    assert_eq!(multi.windows.len(), 3);
    assert_eq!(multi.windows[0].status, "no_match");
    assert_eq!(multi.windows[1].status, "matched");
    assert_eq!(multi.consensus_votes, 2);
    assert_eq!(multi.best_response.as_ref().unwrap().track.as_ref().unwrap().title, "Recovered Song");
}

#[tokio::test]
async fn http_error_classification_content_type_rate_limit_and_bytes_recognition() {
    let tag_id = "0B9D4C34-6D3A-4F0B-9A4E-2B1C8E7F6A51";
    let (base, _seen) = spawn_mock_server(4, move |_method, path| {
        if path.contains("/top-200/world/") {
            // Simulates Shazam edge returning 200 text/html SPA shell instead of text/csv
            return MockResponse::text(200, "text/html; charset=utf-8", "<html>SPA</html>");
        }
        if path.contains("/a2st/GB/en-US/0") {
            return MockResponse::text(
                200,
                "application/octet-stream",
                r#"{"error":{"msg":"Could not fetch ids"}}"#,
            );
        }
        if path.contains("/track/777") {
            return MockResponse::text(429, "text/plain", "");
        }
        if path.contains("/-/tag/") {
            return MockResponse::json(
                200,
                json!({
                    "tagid": tag_id,
                    "matches": [{"id": "888", "offset": 1.0, "timeskew": 0.0, "frequencyskew": 0.0}],
                    "track": {"key": "888", "title": "Bytes Track", "subtitle": "Bytes Artist"}
                }),
            );
        }
        MockResponse::text(404, "text/plain", "missing")
    });

    let shazam = mock_shazam(&base, Device::Iphone, 1);
    assert!(matches!(
        shazam.top_world_tracks(None, 0, None).await,
        Err(ShazamError::BadContentType { .. })
    ));
    assert!(matches!(
        shazam.track_keys_from_apple_ids(&[0], None).await,
        Err(ShazamError::BadAppleIds(_))
    ));
    assert!(matches!(
        shazam.track_about(777, None).await,
        Err(ShazamError::RateLimited { .. })
    ));
    let bytes = std::fs::read(probe_flac()).unwrap();
    let from_bytes = shazam.recognize_bytes(bytes, None, None, None).await.unwrap();
    assert_eq!(from_bytes.track.unwrap().title, "Bytes Track");
}

#[tokio::test]
async fn apple_mapping_accepts_omitted_content_type_header_like_aiohttp() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(3)));
        let mut buf = [0u8; 4096];
        let _ = stream.read(&mut buf);
        let body = r#"{"1125281672":"325127876"}"#;
        let raw = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(raw.as_bytes());
    });

    let shazam = mock_shazam(&format!("http://{addr}"), Device::Iphone, 1);
    let mapped = shazam
        .track_keys_from_apple_ids(&[1125281672], None)
        .await
        .unwrap();
    server.join().unwrap();
    assert_eq!(mapped.get("1125281672").map(String::as_str), Some("325127876"));
}

#[tokio::test]
async fn youtube_data_rejects_untrusted_host_and_retry_after_overflow_is_safe() {
    let (base, _seen) = spawn_mock_server(1, move |_method, _path| MockResponse {
        status: 429,
        reason: "Too Many Requests",
        content_type: "text/plain",
        headers: vec![("Retry-After".into(), "99999999999999999".into())],
        body: String::new(),
    });

    let shazam = mock_shazam(&base, Device::Iphone, 3);
    assert!(matches!(
        shazam.get_youtube_data("https://evil.example/video/v3/test", None).await,
        Err(ShazamError::InvalidArgument(_))
    ));
    assert!(matches!(
        shazam.track_about(123, None).await,
        Err(ShazamError::RateLimited {
            retry_after_secs: Some(99_999_999_999_999_999),
            ..
        })
    ));
}
