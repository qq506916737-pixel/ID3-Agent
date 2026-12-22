# shazamio-rust

Pure Rust port of [ShazamIO](https://github.com/shazamio/ShazamIO) built on top of `shazamio-core-rust` (MIT, zero Python / FFmpeg runtime dependency).

## Implemented Upstream Capabilities

- **Audio Fingerprinting & Multi-Window Recognition**: Single-window (`recognize_path`, `recognize_bytes`) and multi-window sliding recognition (`recognize_multi_window_path`, `recognize_multi_window_bytes`) with RMS silence detection, `max_skew` time/frequency skew rejection, window-length warnings (`>= 15s`), and multi-window vote consensus.
- **Strongly-Typed Models**: `ResponseTrack`, `TrackInfo`, discriminated `TrackSection` (`SONG`, `VIDEO`, `LYRICS`, `RELATED`, `ARTIST`), `HubProvider`, `YoutubeData`, `MatchModel`, `LocationModel`, `ChartTrack`, plus unmodeled field preservation (`extra`, including `isrc`, `genres.primary`) and Apple Music / Spotify / YouTube link synthesis.
- **Track Details & Metadata**: `track_about` (always uses `iphone` profile), `get_youtube_data`.
- **Apple ID Mapping & iTunes Search**: `track_keys_from_apple_ids` (enforcing `{country}/{language}/{ids}` ordering, `application/octet-stream` content-type validation, and `200 {"error": ...}` -> `BadAppleIds`), and `search_tracks_via_itunes` (validating `1..=200` limit, one-ID-per-call concurrent mapping to preserve Apple ordering despite Shazam canonicalization, deduplication, and fail-fast cancellation).
- **Charts & GeoService**: `GeoService` country/city URL slug resolution from `/services/charts/locations` with in-memory caching; `top_world_tracks`, `top_country_tracks`, `top_city_tracks`, `top_world_genre_tracks`, `top_country_genre_tracks` with BOM/caption preamble skipping and malformed-row resilience.
- **HTTP Transport**: Dalvik app `User-Agent` pool, strict content-type & status validation, `RateLimited` / `BadResponseStatus` / `BadContentType` / `FailedDecodeJson` / `BadParseData` error classification, exponential retry with `Retry-After` support, rate limiting, and per-call HTTP proxy support.

## License

MIT. Ported from upstream `ShazamIO` (`c1053faac27e49ea32a20e3af52a52c59a174cf6`, MIT) and `shazamio-core` (`083d6388c78e388c6fb5dc68c39effe523298daf`, v2.1.0 MIT rewrite).
