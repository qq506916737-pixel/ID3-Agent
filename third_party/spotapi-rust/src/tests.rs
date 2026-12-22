//! Comprehensive offline unit + mock HTTP server tests, plus an ignored live Spotify smoke test.

use crate::cache::ResponseCache;
use crate::catalogue::Catalogue;
use crate::embeds::get_embed_with_client;
use crate::http::{HttpClient, HttpClientConfig};
use crate::id3_combo::{classify_credits, score_search_track, Id3LookupQuery};
use crate::models::catalogue::{Credit, CreditGroup, Track, TrackCredits};
use crate::models::discovery::{Canvas, CoverColors};
use crate::models::embeds::Embed;
use crate::models::extras::BlendInvitation;
use crate::models::lyrics::Lyrics;
use crate::operations::{Operations, SearchKind};
use crate::protocol::bundles::{
    combine_chunks, extract_app_server_config, extract_bundle_links, extract_hashes,
    extract_mappings,
};
use crate::protocol::collection::collection_changes;
use crate::protocol::protobuf::{encode_field_bytes, encode_field_str, encode_field_varint, ProtoMessage};
use crate::protocol::totp::{decode_secret, extract_secrets, hmac_sha1, sha1, TotpGenerator};
use crate::query::{fallback_query_hash, QueryClient};
use crate::resources::{parse_spotify_image, parse_spotify_resource, ResourceKind};
use crate::session::{AuthSession, ServerConfig, SessionEndpoints};
use base64::{engine::general_purpose::STANDARD as BASE64_STD, Engine};
use serde_json::json;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[test]
fn sha1_hmac_and_rfc6238_totp_vectors() {
    // FIPS 180-4 SHA-1("abc") = a9993e364706816aba3e25717850c26c9cd0d89d
    let d = sha1(b"abc");
    let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");

    // RFC 2202 HMAC-SHA1 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
    let mac = hmac_sha1(b"Jefe", b"what do ya want for nothing?");
    let mac_hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(mac_hex, "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79");

    // RFC 6238 Appendix B SHA-1 TOTP test vector: secret = "12345678901234567890"
    let gen = TotpGenerator::from_key_bytes(1, b"12345678901234567890".to_vec());
    // At T=59s (step 1), 8-digit code is 94287082 -> 6-digit is 287082
    assert_eq!(gen.generate_at(59), "287082");
    // At T=1111111109s, 8-digit code is 07081804 -> 6-digit is 081804
    assert_eq!(gen.generate_at(1_111_111_109), "081804");
}

#[test]
fn totp_bundle_secret_extraction_and_xor_decoding() {
    // Matches Python: "".join(str(ord(c) ^ (i % 33 + 9)) for i, c in enumerate("AB"))
    // i=0: 65 ^ 9 = 72; i=1: 66 ^ 10 = 72 -> "7272"
    assert_eq!(decode_secret("AB"), b"7272");

    let fake_js = r#"
        const s1 = {secret: "OLDSECRET", version: 59};
        const s2 = {secret: 'NEWSECRET', version: 61};
    "#;
    let map = extract_secrets(fake_js);
    assert_eq!(map.get(&59).map(String::as_str), Some("OLDSECRET"));
    assert_eq!(map.get(&61).map(String::as_str), Some("NEWSECRET"));
    let gen = TotpGenerator::from_bundle_secrets(&map).unwrap();
    assert_eq!(gen.version, 61);
}

#[test]
fn resource_and_image_normalization() {
    let r1 = parse_spotify_resource("https://open.spotify.com/intl-zh/track/4cOdK2wGLETKBW3PvgPWqT?si=abc", None).unwrap();
    assert_eq!(r1.kind, ResourceKind::Track);
    assert_eq!(r1.id, "4cOdK2wGLETKBW3PvgPWqT");
    assert_eq!(r1.uri, "spotify:track:4cOdK2wGLETKBW3PvgPWqT");

    let r2 = parse_spotify_resource("spotify:user:spotify:playlist:37i9dQZEVXbMDoHDwVN2tF", Some(ResourceKind::Playlist)).unwrap();
    assert_eq!(r2.kind, ResourceKind::Playlist);
    assert_eq!(r2.id, "37i9dQZEVXbMDoHDwVN2tF");

    let r3 = parse_spotify_resource("0VjIjW4GlUZAMYd2vXMi3b", Some(ResourceKind::Track)).unwrap();
    assert_eq!(r3.uri, "spotify:track:0VjIjW4GlUZAMYd2vXMi3b");

    assert!(parse_spotify_resource("0VjIjW4GlUZAMYd2vXMi3b", None).is_err());

    let img = parse_spotify_image("https://i.scdn.co/image/ab67616d0000b2738863bc11d2aa12b54f5aeb36").unwrap();
    assert_eq!(img, "spotify:image:ab67616d0000b2738863bc11d2aa12b54f5aeb36");

    let inv = BlendInvitation::parse("https://open.spotify.com/blend/taste-match/abc123_XYZ").unwrap();
    assert_eq!(inv.id, "abc123_XYZ");
}

#[test]
fn bundle_extraction_and_webpack_chunk_combining() {
    let cfg_json = r#"{"clientVersion":"1.2.62.10","buildVersion":"20260401","recaptchaWebPlayerFraudSiteKey":"rk","correlationId":"cid"}"#;
    let cfg_b64 = BASE64_STD.encode(cfg_json);
    let html = format!(
        r#"<html><head><script id="appServerConfig" type="text/plain">{cfg_b64}</script>
        <script src="https://open.spotifycdn.com/cdn/build/web-player/web-player.abcdef12.js"></script>
        <script src="https://open.spotifycdn.com/cdn/build/web-player/xpui-routes-search.12345678.js"></script>
        </head></html>"#
    );
    let raw = extract_app_server_config(&html).unwrap();
    let cfg = ServerConfig::from_base64_json(raw).unwrap();
    assert_eq!(cfg.client_version, "1.2.62.10");
    assert_eq!(cfg.build_version, "20260401");

    let links = extract_bundle_links(&html);
    assert_eq!(links.len(), 2);

    let js = r#"
        e("searchDesktop","query","db61238974d27839a136c9dc02bfdbe3fab7635f21cf85976ebff9a1ee281345");
        e("getAlbum","query","0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f");
        r.u=e=>""+({101:"xpui-routes-track",102:"xpui-routes-album",103:"xpui-routes-artist",104:"xpui-routes-search"}[e]||e)+"."+{101:"a1b2c3d4",102:"e5f6a7b8",103:"11223344",104:"55667788"}[e]+".js";
    "#;
    let ops = extract_hashes(js);
    assert_eq!(
        ops.get("searchDesktop").map(String::as_str),
        fallback_query_hash("searchDesktop")
    );
    let (names, hashes) = extract_mappings(js);
    let urls = combine_chunks(&names, &hashes);
    assert!(urls.contains(
        &"https://open.spotifycdn.com/cdn/build/web-player/xpui-routes-track.a1b2c3d4.js".to_string()
    ));
}

#[test]
fn protobuf_canvas_and_collection_and_lyrics_and_colors() {
    // Encode a Canvas protobuf matching Canvas::from_message field numbers
    let artist_msg = [
        encode_field_str(1, "spotify:artist:1Xyo4u8uXC1ZmMpatF05PJ"),
        encode_field_str(2, "The Weeknd"),
        encode_field_str(3, "https://i.scdn.co/image/artist"),
    ]
    .concat();
    let canvas_msg = [
        encode_field_str(1, "canvas-id-1"),
        encode_field_str(2, "https://canvaz.scdn.co/upload/video.mp4"),
        encode_field_str(5, "spotify:track:0VjIjW4GlUZAMYd2vXMi3b"),
        encode_field_bytes(6, &artist_msg),
        encode_field_str(11, "spotify:canvas:canvas-id-1"),
        encode_field_varint(99, 42),
    ]
    .concat();
    let envelope = encode_field_bytes(1, &canvas_msg);
    let decoded = ProtoMessage::decode(&envelope).unwrap();
    let canvases: Vec<Canvas> = decoded.messages(1).iter().map(Canvas::from_message).collect();
    assert_eq!(canvases.len(), 1);
    assert_eq!(canvases[0].id, "canvas-id-1");
    assert_eq!(canvases[0].artist_name.as_deref(), Some("The Weeknd"));
    assert_eq!(decoded.messages(1)[0].integer(99), Some(42));

    // Collection notification
    let pkt = json!({
        "uri": "hm://collection/collection/user123/json",
        "payloads": [r#"{"items":[{"type":"track","identifier":"abc123","removed":false},{"type":"track","identifier":"def456","removed":true}]}"#]
    });
    let changes = collection_changes(&pkt).unwrap();
    assert_eq!(
        changes,
        vec![
            ("spotify:track:abc123".to_string(), true),
            ("spotify:track:def456".to_string(), false)
        ]
    );

    // Lyrics lookup + LRC formatting
    let lyr = Lyrics::from_value(&json!({
        "lyrics": {
            "syncType": "LINE_SYNCED",
            "provider": "MusixMatch",
            "language": "en",
            "lines": [
                {"startTimeMs": "12500", "words": "I've been tryna call"},
                {"startTimeMs": "15200", "words": "I've been on my own for long enough"}
            ]
        }
    }))
    .unwrap();
    assert_eq!(lyr.at(13_000).len(), 1);
    assert_eq!(lyr.at(13_000)[0].words, "I've been tryna call");
    assert!(lyr.to_lrc().contains("[00:12.50] I've been tryna call"));

    // CoverColors
    let colors = CoverColors::from_value(&json!({
        "extractedColors": [{
            "colorRaw": {"hex": "#112233", "isFallback": false},
            "colorDark": {"hex": "#010203"},
            "colorLight": {"hex": "#AABBCC"}
        }]
    }))
    .unwrap();
    assert_eq!(colors.raw, "#112233");
    assert_eq!(colors.is_fallback, Some(false));
}

#[test]
fn embed_html_parsing_and_credit_classification() {
    let html = r#"<!doctype html><html><body><script id="__NEXT_DATA__" type="application/json">
    {"props":{"pageProps":{"state":{"data":{"entity":{
      "uri":"spotify:track:0VjIjW4GlUZAMYd2vXMi3b",
      "name":"Blinding Lights",
      "artists":[{"name":"The Weeknd"}],
      "duration":200040,
      "releaseDate":{"isoString":"2020-03-20T00:00:00Z"},
      "audioPreview":{"url":"https://p.scdn.co/mp3-preview/test"},
      "visualIdentity":{"image":[{"url":"https://i.scdn.co/image/cover640"}]}
    }}}}}}
    </script></body></html>"#;
    let res = parse_spotify_resource("spotify:track:0VjIjW4GlUZAMYd2vXMi3b", Some(ResourceKind::Track)).unwrap();
    let em = Embed::from_html(html, res).unwrap();
    assert_eq!(em.name, "Blinding Lights");
    assert_eq!(em.artists, vec!["The Weeknd"]);
    assert_eq!(em.duration_ms, Some(200_040));
    assert_eq!(em.release_date.as_deref(), Some("2020-03-20"));

    let credits = TrackCredits {
        uri: "spotify:track:test".into(),
        contributors: vec![
            Credit {
                name: "Christopher Chak".into(),
                role: Some("Composer".into()),
                uri: None,
                role_group: Some(CreditGroup { name: "Written by".into() }),
            },
            Credit {
                name: "Lin Xi".into(),
                role: Some("Lyricist".into()),
                uri: None,
                role_group: Some(CreditGroup { name: "Written by".into() }),
            },
            Credit {
                name: "Alvin Leong".into(),
                role: Some("Producer".into()),
                uri: None,
                role_group: None,
            },
            Credit {
                name: "DJ Tiesto".into(),
                role: Some("Remixer".into()),
                uri: None,
                role_group: None,
            },
        ],
    };
    let cls = classify_credits(&credits);
    assert!(cls.composers.contains(&"Christopher Chak".to_string()));
    assert!(cls.lyricists.contains(&"Lin Xi".to_string()));
    assert!(cls.producers.contains(&"Alvin Leong".to_string()));
    assert!(cls.remixers.contains(&"DJ Tiesto".to_string()));

    // Duration guard rejects wildly mismatched live/remix versions
    let good: Track = serde_json::from_value(json!({
        "id": "0VjIjW4GlUZAMYd2vXMi3b",
        "uri": "spotify:track:0VjIjW4GlUZAMYd2vXMi3b",
        "name": "Blinding Lights",
        "duration": {"totalMilliseconds": 200040},
        "artists": {"items": [{"uri": "spotify:artist:1", "profile": {"name": "The Weeknd"}}]}
    })).unwrap();
    let bad_dur: Track = serde_json::from_value(json!({
        "id": "1111111111111111111111",
        "uri": "spotify:track:1111111111111111111111",
        "name": "Blinding Lights (Live)",
        "duration": {"totalMilliseconds": 265000},
        "artists": {"items": [{"uri": "spotify:artist:1", "profile": {"name": "The Weeknd"}}]}
    })).unwrap();
    assert!(score_search_track(&good, "Blinding Lights", "The Weeknd", 200_000).unwrap() > 0.9);
    assert!(score_search_track(&bad_dur, "Blinding Lights", "The Weeknd", 200_000).is_none());
}

#[tokio::test]
async fn end_to_end_mock_auth_pathfinder_and_id3_combo() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");

    let cfg_json = r#"{"clientVersion":"1.2.62.99","buildVersion":"mockbuild1","recaptchaWebPlayerFraudSiteKey":"k","correlationId":"c"}"#;
    let cfg_b64 = BASE64_STD.encode(cfg_json);
    let home_html = format!(
        r#"<html><script id="appServerConfig" type="text/plain">{cfg_b64}</script></html>"#
    );

    let server = tokio::spawn(async move {
        for _ in 0..12 {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let home_clone = home_html.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 32768];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req_str = String::from_utf8_lossy(&buf[..n]).to_string();
                let first_line = req_str.lines().next().unwrap_or("");
                let path = first_line.split_whitespace().nth(1).unwrap_or("/");
                let body_part = req_str.split("\r\n\r\n").nth(1).unwrap_or("");

                let (status, content_type, body) = if path == "/" {
                    ("200 OK", "text/html; charset=utf-8", home_clone)
                } else if path.starts_with("/api/token") {
                    (
                        "200 OK",
                        "application/json",
                        json!({
                            "clientId": "mock-client-id",
                            "accessToken": "mock-access-token",
                            "accessTokenExpirationTimestampMs": 4_102_444_800_000i64,
                            "isAnonymous": true
                        })
                        .to_string(),
                    )
                } else if path == "/v1/clienttoken" {
                    (
                        "200 OK",
                        "application/json",
                        json!({"granted_token": {"token": "mock-client-token"}}).to_string(),
                    )
                } else if path == "/pathfinder/v2/query" {
                    let parsed: serde_json::Value =
                        serde_json::from_str(body_part).unwrap_or(json!({}));
                    let op = parsed
                        .get("operationName")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    let resp_json = match op {
                        "searchDesktop" => json!({
                            "data": {
                                "searchV2": {
                                    "tracksV2": {
                                        "items": [{
                                            "item": {
                                                "data": {
                                                    "id": "0VjIjW4GlUZAMYd2vXMi3b",
                                                    "uri": "spotify:track:0VjIjW4GlUZAMYd2vXMi3b",
                                                    "name": "Blinding Lights",
                                                    "duration": {"totalMilliseconds": 200040},
                                                    "artists": {"items": [{"uri": "spotify:artist:1Xyo4u8uXC1ZmMpatF05PJ", "profile": {"name": "The Weeknd"}}]},
                                                    "albumOfTrack": {
                                                        "id": "4yP0hdKOZPNshxUOjY0cZj",
                                                        "uri": "spotify:album:4yP0hdKOZPNshxUOjY0cZj",
                                                        "name": "After Hours",
                                                        "coverArt": {"sources": [{"url": "https://i.scdn.co/image/cover640", "width": 640, "height": 640}]}
                                                    }
                                                }
                                            }
                                        }]
                                    }
                                }
                            }
                        }),
                        "getTrack" => json!({
                            "data": {
                                "trackUnion": {
                                    "id": "0VjIjW4GlUZAMYd2vXMi3b",
                                    "uri": "spotify:track:0VjIjW4GlUZAMYd2vXMi3b",
                                    "name": "Blinding Lights",
                                    "playcount": "4500000000",
                                    "trackNumber": 9,
                                    "duration": {"totalMilliseconds": 200040},
                                    "contentRating": {"label": "NONE"},
                                    "firstArtist": {"items": [{"id": "1Xyo4u8uXC1ZmMpatF05PJ", "uri": "spotify:artist:1Xyo4u8uXC1ZmMpatF05PJ", "profile": {"name": "The Weeknd"}}]},
                                    "albumOfTrack": {
                                        "id": "4yP0hdKOZPNshxUOjY0cZj",
                                        "uri": "spotify:album:4yP0hdKOZPNshxUOjY0cZj",
                                        "name": "After Hours",
                                        "type": "ALBUM",
                                        "date": {"isoString": "2020-03-20T00:00:00Z", "precision": "DAY"}
                                    }
                                }
                            }
                        }),
                        "getAlbum" => json!({
                            "data": {
                                "albumUnion": {
                                    "uri": "spotify:album:4yP0hdKOZPNshxUOjY0cZj",
                                    "name": "After Hours",
                                    "type": "ALBUM",
                                    "label": "XO / Republic Records",
                                    "date": {"isoString": "2020-03-20T00:00:00Z", "precision": "DAY"},
                                    "copyright": {"items": [{"text": "2020 The Weeknd XO, Inc.", "type": "C"}]},
                                    "artists": {"items": [{"uri": "spotify:artist:1Xyo4u8uXC1ZmMpatF05PJ", "profile": {"name": "The Weeknd"}}]},
                                    "coverArt": {"sources": [
                                        {"url": "https://i.scdn.co/image/cover300", "width": 300, "height": 300},
                                        {"url": "https://i.scdn.co/image/cover640", "width": 640, "height": 640}
                                    ]},
                                    "discs": {"totalCount": 1, "items": [{"number": 1, "tracks": {"totalCount": 14}}]},
                                    "tracksV2": {
                                        "totalCount": 14,
                                        "items": [{
                                            "track": {
                                                "uri": "spotify:track:0VjIjW4GlUZAMYd2vXMi3b",
                                                "name": "Blinding Lights",
                                                "trackNumber": 9,
                                                "discNumber": 1,
                                                "duration": {"totalMilliseconds": 200040}
                                            }
                                        }]
                                    }
                                }
                            }
                        }),
                        "queryTrackCreditsGroupedModal" => json!({
                            "data": {
                                "trackUnion": {
                                    "creditsTrait": {
                                        "contributors": {
                                            "items": [
                                                {"name": "Max Martin", "role": "Composer", "roleGroup": {"name": "Written by"}},
                                                {"name": "Abel Tesfaye", "role": "Lyricist", "roleGroup": {"name": "Written by"}},
                                                {"name": "Oscar Holter", "role": "Producer", "roleGroup": {"name": "Produced by"}},
                                                {"name": "Chromatics", "role": "Remixer", "roleGroup": {"name": "Remixed by"}}
                                            ]
                                        }
                                    }
                                }
                            }
                        }),
                        _ => json!({"errors": [{"message": "Unknown mock op"}]}),
                    };
                    ("200 OK", "application/json", resp_json.to_string())
                } else {
                    ("404 Not Found", "text/plain", "not found".to_string())
                };

                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
            });
        }
    });

    let endpoints = SessionEndpoints {
        open_base: format!("{base}/"),
        web_token: format!("{base}/api/token"),
        client_token: format!("{base}/v1/clienttoken"),
        pathfinder: format!("{base}/pathfinder/v2/query"),
        allow_insecure_loopback: true,
    };

    let http = HttpClient::new(HttpClientConfig::default()).unwrap();
    let session = Arc::new(AuthSession::new_without_disk_cache(http, "en", endpoints).unwrap());
    // Seed credits hash for the mock server
    session.bundles().insert_hash(
        Operations::QueryTrackCreditsGroupedModal.as_str(),
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    );
    session.authorize().await.unwrap();

    let cache = Arc::new(ResponseCache::new(None, 300.0, 32, 262_144).unwrap());
    let qc = QueryClient::new(session.clone()).with_cache(cache, "test");
    let cat = Catalogue::from_queries(qc);

    let bundle = cat
        .fetch_id3_combo(&Id3LookupQuery {
            track_id: String::new(),
            isrc: String::new(),
            title: "Blinding Lights".into(),
            artist: "The Weeknd".into(),
            duration_ms: 200_000,
            fetch_lyrics: false,
        })
        .await
        .unwrap()
        .expect("should resolve mock bundle");

    assert_eq!(bundle.track_id, "0VjIjW4GlUZAMYd2vXMi3b");
    assert_eq!(bundle.title, "Blinding Lights");
    assert_eq!(bundle.artist, "The Weeknd");
    assert_eq!(bundle.album, "After Hours");
    assert_eq!(bundle.album_artist, "The Weeknd");
    assert_eq!(bundle.label, "XO / Republic Records");
    assert_eq!(bundle.copyright, "2020 The Weeknd XO, Inc.");
    assert_eq!(bundle.release_date, "2020-03-20");
    assert_eq!(bundle.year, "2020");
    assert_eq!(bundle.track_tag, "9/14");
    assert_eq!(bundle.disc_tag, "1/1");
    assert_eq!(bundle.cover_url, "https://i.scdn.co/image/cover640");
    assert_eq!(bundle.composer, "Max Martin");
    assert_eq!(bundle.lyricist, "Abel Tesfaye");
    assert_eq!(bundle.producer, "Oscar Holter");
    assert_eq!(bundle.remixer, "Chromatics");

    // Verify searchDesktop also works directly
    let search = cat
        .search("Blinding Lights", Some(&[SearchKind::Track]), None)
        .await
        .unwrap();
    assert_eq!(search.tracks.len(), 1);

    // Ensure embed helper works against custom base URL
    let embed_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let embed_addr = embed_listener.local_addr().unwrap();
    let embed_srv = tokio::spawn(async move {
        if let Ok((mut s, _)) = embed_listener.accept().await {
            let mut b = vec![0u8; 4096];
            let _ = s.read(&mut b).await;
            let html = r#"<html><script id="__NEXT_DATA__">{"props":{"pageProps":{"state":{"data":{"entity":{"uri":"spotify:track:0VjIjW4GlUZAMYd2vXMi3b","name":"Blinding Lights","artists":[{"name":"The Weeknd"}],"duration":200040}}}}}}</script></html>"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                html.len()
            );
            let _ = s.write_all(resp.as_bytes()).await;
        }
    });
    let em = get_embed_with_client(
        cat.queries().client(),
        "0VjIjW4GlUZAMYd2vXMi3b",
        Some(ResourceKind::Track),
        Some(&format!("http://{embed_addr}")),
    )
    .await
    .unwrap();
    assert_eq!(em.name, "Blinding Lights");

    embed_srv.abort();
    server.abort();
}

/// Live end-to-end smoke test against real Spotify public Web Player + Pathfinder + Embeds (zero API key).
/// Run explicitly via: `cargo test --manifest-path third_party/spotapi-rust/Cargo.toml -- --ignored --nocapture`
#[tokio::test]
#[ignore]
async fn live_spotify_public_id3_combo_smoke() {
    let cat = Catalogue::anonymous(None, "zh-HK")
        .await
        .expect("anonymous Spotify WebPlayer TOTP + client-token handshake failed");

    let bundle = cat
        .fetch_id3_combo(&Id3LookupQuery {
            track_id: String::new(),
            isrc: String::new(),
            title: "Blinding Lights".into(),
            artist: "The Weeknd".into(),
            duration_ms: 200_040,
            fetch_lyrics: false,
        })
        .await
        .expect("live fetch_id3_combo errored")
        .expect("live fetch_id3_combo returned None");

    println!("LIVE SPOTAPI BUNDLE (EN): {bundle:#?}");
    assert!(!bundle.track_id.is_empty());
    assert!(!bundle.title.is_empty());
    assert!(!bundle.artist.is_empty());

    let cjk = cat
        .fetch_id3_combo(&Id3LookupQuery {
            track_id: String::new(),
            isrc: String::new(),
            title: "一絲不掛".into(),
            artist: "陳奕迅".into(),
            duration_ms: 242_000,
            fetch_lyrics: false,
        })
        .await
        .expect("live cjk fetch_id3_combo errored")
        .expect("live cjk fetch_id3_combo returned None");

    println!("LIVE SPOTAPI BUNDLE (ZH-HK): {cjk:#?}");
    assert!(!cjk.track_id.is_empty());
    assert!(!cjk.album.is_empty());
}
