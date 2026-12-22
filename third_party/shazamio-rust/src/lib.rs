pub mod apple;
pub mod charts;
pub mod client;
pub mod endpoints;
pub mod enums;
pub mod errors;
pub mod geo;
pub mod http;
pub mod itunes;
pub mod models;
pub mod user_agent;

pub use apple::{parse_apple_to_shazam_keys, APPLE_TO_SHAZAM_CONTENT_TYPE};
pub use charts::{parse_chart_csv, CHART_CONTENT_TYPE};
pub use client::{
    window_warning, MultiWindowRecognition, Shazam, ShazamConfig, WindowAttempt,
    NO_MATCH_WINDOW_SECONDS, SILENCE_RMS_THRESHOLD, WINDOW_SECONDS,
};
pub use endpoints::{quote_plus, Endpoints};
pub use enums::{Device, GenreMusic};
pub use errors::ShazamError;
pub use geo::{GeoService, LocationCity, LocationCountry};
pub use http::{HeaderList, RetryOptions, ShazamHttpClient};
pub use itunes::{parse_itunes_track_ids, ITUNES_SEARCH_CONTENT_TYPE, ITUNES_SEARCH_MAX_LIMIT};
pub use models::{
    ActionModel, ArtistSection, BaseIdTypeModel, BeaconDataLyricsSection, ChartTrack, HubProvider,
    HubProviderAction, LocationModel, LyricsSection, MatchModel, RelatedSection, ResponseTrack,
    SerializeHelper as Serialize, ShareModel, SongMetaPages, SongMetadata, SongSection,
    TopTracksModel, TrackInfo, TrackSection, VideoSection, YoutubeData, YoutubeDimensions,
    YoutubeImage,
};
pub use shazamio_core_rust::{Recognizer, SearchParams, Signature, SignatureSong, WindowSignature};
pub use user_agent::{pick_user_agent, USER_AGENTS};

#[cfg(test)]
mod tests;
