/// Configurable Shazam / iTunes API endpoints matching upstream `ShazamUrl`.
/// All templates default to live Shazam / iTunes hosts and can be pointed to a mock
/// server in unit/integration tests.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub search_from_file: String,
    pub about_track: String,
    pub youtube_video: String,
    pub locations: String,
    pub apple_ids_to_track_keys: String,
    pub itunes_search: String,
    pub top_world_tracks: String,
    pub top_world_genre_tracks: String,
    pub top_country_tracks: String,
    pub top_country_genre_tracks: String,
    pub top_city_tracks: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            search_from_file: "https://amp.shazam.com/discovery/v5/{language}/{endpoint_country}/{device}/-/tag/{uuid_1}/{uuid_2}?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&hubv5minorversion=v5.1&hidelb=true&video=v3".into(),
            about_track: "https://amp.shazam.com/discovery/v5/{language}/{endpoint_country}/iphone/-/track/{track_id}?shazamapiversion=v3&video=v3".into(),
            youtube_video: "https://cdn.shazam.com/video/v3/-/GB/iphone/{track_id}/youtube/video?q={query}".into(),
            locations: "https://www.shazam.com/services/charts/locations".into(),
            apple_ids_to_track_keys: "https://www.shazam.com/services/sd/s/a2st/{country}/{language}/{apple_ids}".into(),
            itunes_search: "https://itunes.apple.com/search".into(),
            top_world_tracks: "https://www.shazam.com/services/charts/csv/top-200/world/".into(),
            top_world_genre_tracks: "https://www.shazam.com/services/charts/csv/genre/world/{genre}/".into(),
            top_country_tracks: "https://www.shazam.com/services/charts/csv/top-200/{country}/".into(),
            top_country_genre_tracks: "https://www.shazam.com/services/charts/csv/genre/{country}/{genre}/".into(),
            top_city_tracks: "https://www.shazam.com/services/charts/csv/top-50/{country}/{city}/".into(),
        }
    }
}

impl Endpoints {
    /// Builds endpoints pointing every route at `base` (e.g. `http://127.0.0.1:12345`) for tests.
    pub fn with_base(base: &str) -> Self {
        let base = base.trim_end_matches('/');
        Self {
            search_from_file: format!("{base}/discovery/v5/{{language}}/{{endpoint_country}}/{{device}}/-/tag/{{uuid_1}}/{{uuid_2}}?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&hubv5minorversion=v5.1&hidelb=true&video=v3"),
            about_track: format!("{base}/discovery/v5/{{language}}/{{endpoint_country}}/iphone/-/track/{{track_id}}?shazamapiversion=v3&video=v3"),
            youtube_video: format!("{base}/video/v3/-/GB/iphone/{{track_id}}/youtube/video?q={{query}}"),
            locations: format!("{base}/services/charts/locations"),
            apple_ids_to_track_keys: format!("{base}/services/sd/s/a2st/{{country}}/{{language}}/{{apple_ids}}"),
            itunes_search: format!("{base}/itunes/search"),
            top_world_tracks: format!("{base}/services/charts/csv/top-200/world/"),
            top_world_genre_tracks: format!("{base}/services/charts/csv/genre/world/{{genre}}/"),
            top_country_tracks: format!("{base}/services/charts/csv/top-200/{{country}}/"),
            top_country_genre_tracks: format!("{base}/services/charts/csv/genre/{{country}}/{{genre}}/"),
            top_city_tracks: format!("{base}/services/charts/csv/top-50/{{country}}/{{city}}/"),
        }
    }

    pub fn format_youtube_video(&self, track_id: u64, subtitle: &str, title: &str) -> String {
        let raw_query = format!(r#"{subtitle} "{title}""#);
        let encoded = quote_plus(&raw_query);
        self.youtube_video
            .replace("{track_id}", &track_id.to_string())
            .replace("{query}", &encoded)
    }
}

/// Encodes a query parameter using Python `urllib.parse.quote_plus` semantics (spaces -> `+`).
pub fn quote_plus(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => {
                use std::fmt::Write;
                let _ = write!(out, "%{other:02X}");
            }
        }
    }
    out
}
