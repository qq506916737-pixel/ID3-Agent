use serde_json::{json, Value};
use shazamio_rust::{
    parse_apple_to_shazam_keys, parse_chart_csv, parse_itunes_track_ids, Device, Endpoints,
    GenreMusic, Recognizer, RetryOptions, SearchParams, Serialize, Shazam, ShazamConfig,
};
use std::env;
use std::io::Read;
use std::path::PathBuf;

fn dump_track(t: &shazamio_rust::TrackInfo) -> Value {
    json!({
        "key": t.key,
        "title": t.title,
        "subtitle": t.subtitle,
        "artist_id": t.artist_id,
        "shazam_url": t.shazam_url,
        "photo_url": t.photo_url,
        "spotify_uri_query": t.spotify_uri_query,
        "apple_music_url": t.apple_music_url,
        "ringtone": t.ringtone,
        "spotify_uri": t.spotify_uri,
        "youtube_link": t.youtube_link,
        "providers": t.providers.iter().map(|p| json!({
            "caption": p.caption,
            "type": p.provider_type,
            "actions": p.actions.iter().map(|a| json!({
                "name": a.name,
                "type": a.action_type,
                "uri": a.uri,
            })).collect::<Vec<_>>()
        })).collect::<Vec<_>>(),
        "section_types": t.sections.iter().map(|s| match s {
            shazamio_rust::TrackSection::Song(_) => "SongSection",
            shazamio_rust::TrackSection::Video(_) => "VideoSection",
            shazamio_rust::TrackSection::Lyrics(_) => "LyricsSection",
            shazamio_rust::TrackSection::Related(_) => "RelatedSection",
            shazamio_rust::TrackSection::Artist(_) => "ArtistSection",
        }).collect::<Vec<_>>(),
        "album": t.album(),
        "label": t.label(),
        "released": t.released(),
        "genre": t.primary_genre(),
        "isrc": t.isrc(),
    })
}

fn dump_response(r: &shazamio_rust::ResponseTrack) -> Value {
    json!({
        "tag_id": r.tag_id,
        "retry_ms": r.retry_ms,
        "location": r.location.as_ref().map(|l| json!({"accuracy": l.accuracy})),
        "matches": r.matches.iter().map(|m| json!({
            "id": m.id,
            "offset": m.offset,
            "time_skew": m.time_skew,
            "frequency_skew": m.frequency_skew,
            "channel": m.channel,
        })).collect::<Vec<_>>(),
        "timestamp": r.timestamp,
        "timezone": r.timezone,
        "track": r.track.as_ref().map(dump_track),
    })
}

fn dump_youtube(y: &shazamio_rust::YoutubeData) -> Value {
    json!({
        "caption": y.caption,
        "image": {
            "dimensions": {
                "width": y.image.dimensions.width,
                "height": y.image.dimensions.height,
            },
            "url": y.image.url,
        },
        "actions": y.actions.iter().map(|a| json!({
            "name": a.name,
            "type": a.action_type,
            "uri": a.uri,
        })).collect::<Vec<_>>(),
        "uri": y.uri,
    })
}

fn default_shazam(country: &str) -> Shazam {
    Shazam::new(ShazamConfig {
        language: "en-US".into(),
        endpoint_country: country.into(),
        segment_duration_seconds: 12,
        recognition_device: Device::Iphone,
        strict_sections: true,
        retry: RetryOptions::default(),
        endpoints: Endpoints::default(),
        fixed_user_agent: None,
    })
    .unwrap()
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(String::as_str).unwrap_or("");
    let out: Value = match cmd {
        "parse-stdin" => {
            let kind = args.get(2).map(String::as_str).unwrap_or("");
            let mut input = String::new();
            std::io::stdin().read_to_string(&mut input).unwrap();
            match kind {
                "response" => {
                    let v: Value = serde_json::from_str(&input).unwrap();
                    match Serialize::full_track(&v) {
                        Ok(r) => json!({"ok": true, "data": dump_response(&r)}),
                        Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
                    }
                }
                "track" => {
                    let v: Value = serde_json::from_str(&input).unwrap();
                    match Serialize::track(&v) {
                        Ok(t) => json!({"ok": true, "data": dump_track(&t)}),
                        Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
                    }
                }
                "youtube" => {
                    let v: Value = serde_json::from_str(&input).unwrap();
                    match Serialize::youtube(&v) {
                        Ok(y) => json!({"ok": true, "data": dump_youtube(&y)}),
                        Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
                    }
                }
                "apple" => match parse_apple_to_shazam_keys(&input) {
                    Ok(m) => json!({"ok": true, "data": m}),
                    Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
                },
                "itunes" => match parse_itunes_track_ids(&input) {
                    Ok(ids) => json!({"ok": true, "data": ids}),
                    Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
                },
                "chart" => match parse_chart_csv(&input) {
                    Ok(rows) => json!({"ok": true, "data": rows}),
                    Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
                },
                _ => json!({"ok": false, "error": format!("unknown parse kind {kind}")}),
            }
        }
        "signature" => {
            let path = PathBuf::from(&args[2]);
            let secs: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(12);
            let rec = Recognizer::new(secs).unwrap();
            match rec.recognize_path_with_params(&path, Some(&SearchParams::new(secs).unwrap())) {
                Ok(sig) => json!({
                    "ok": true,
                    "samples_ms": sig.samples_ms,
                    "uri": sig.uri,
                    "timezone": sig.timezone,
                }),
                Err(e) => json!({
                    "ok": false,
                    "error": e.to_string(),
                }),
            }
        }
        "live-recognize" => {
            let path = PathBuf::from(&args[2]);
            let country = args.get(3).map(String::as_str).unwrap_or("GB");
            let max_skew: Option<f64> = args.get(4).and_then(|s| s.parse().ok());
            let sh = default_shazam(country);
            match sh.recognize_path(&path, None, max_skew, None).await {
                Ok(r) => json!({"ok": true, "data": dump_response(&r)}),
                Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
            }
        }
        "live-recognize-bytes" => {
            let path = PathBuf::from(&args[2]);
            let country = args.get(3).map(String::as_str).unwrap_or("GB");
            let bytes = std::fs::read(&path).unwrap();
            let sh = default_shazam(country);
            match sh.recognize_bytes(bytes, None, None, None).await {
                Ok(r) => json!({"ok": true, "data": dump_response(&r)}),
                Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
            }
        }
        "live-track-about" => {
            let id: u64 = args[2].parse().unwrap();
            let country = args.get(3).map(String::as_str).unwrap_or("GB");
            let sh = default_shazam(country);
            match sh.track_about(id, None).await {
                Ok(t) => json!({"ok": true, "data": dump_track(&t)}),
                Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
            }
        }
        "live-apple-ids" => {
            let ids: Vec<u64> = args[2]
                .split(',')
                .filter(|s| !s.is_empty())
                .map(|s| s.parse().unwrap())
                .collect();
            let country = args.get(3).map(String::as_str).unwrap_or("GB");
            let sh = default_shazam(country);
            match sh.track_keys_from_apple_ids(&ids, None).await {
                Ok(m) => json!({"ok": true, "data": m}),
                Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
            }
        }
        "live-itunes-search" => {
            let q = &args[2];
            let limit: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(5);
            let country = args.get(4).map(String::as_str).unwrap_or("GB");
            let sh = default_shazam(country);
            match sh.search_tracks_via_itunes(q, limit, None).await {
                Ok(tracks) => json!({
                    "ok": true,
                    "data": tracks.iter().map(dump_track).collect::<Vec<_>>()
                }),
                Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
            }
        }
        "live-youtube" => {
            let link = &args[2];
            let sh = default_shazam("GB");
            match sh.get_youtube_data(link, None).await {
                Ok(y) => json!({"ok": true, "data": dump_youtube(&y)}),
                Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
            }
        }
        "live-charts" => {
            let kind = args[2].as_str();
            let sh = default_shazam("GB");
            let res = match kind {
                "world" => sh.top_world_tracks(Some(5), 0, None).await,
                "country" => sh.top_country_tracks(&args[3], Some(5), 0, None).await,
                "city" => sh.top_city_tracks(&args[3], &args[4], Some(5), 0, None).await,
                "world-genre" => {
                    let g: GenreMusic = args[3].parse().unwrap();
                    sh.top_world_genre_tracks(g, Some(5), 0, None).await
                }
                "country-genre" => {
                    let g: GenreMusic = args[4].parse().unwrap();
                    sh.top_country_genre_tracks(&args[3], g, Some(5), 0, None).await
                }
                _ => panic!("unknown chart kind {kind}"),
            };
            match res {
                Ok(rows) => json!({"ok": true, "data": rows}),
                Err(e) => json!({"ok": false, "error_kind": e.kind(), "error": e.to_string()}),
            }
        }
        _ => json!({"ok": false, "error": format!("unknown cmd {cmd}")}),
    };
    println!("{}", serde_json::to_string(&out).unwrap());
}
