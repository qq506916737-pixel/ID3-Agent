//! Full pure-Rust asynchronous port of SpotAPI v2.1.3.
//!
//! Provides zero-API-key Spotify public catalogue access (Web Player dynamic TOTP, `client-token`,
//! Pathfinder GraphQL v2 persisted queries, and public Embeds fallback), full authenticated APIs
//! (`Account`, `Library`, `LikedTracks`, `PlaylistHandler`, `UserPlaylist`, `Profiles`,
//! `LyricsClient`, `Transcripts`, `ListeningHistory`, `ListeningStats`, `Notifications`, `Blends`,
//! `Player`, `RegisteredDevice`, `PasswordReset`), and the `fetch_id3_combo` ID3 aggregation flow.

pub mod account;
pub mod batch;
pub mod blend;
pub mod cache;
pub mod catalogue;
pub mod charts;
pub mod client;
pub mod connect;
pub mod embeds;
pub mod errors;
pub mod history;
pub mod http;
pub mod id3_combo;
pub mod library;
pub mod lyrics;
pub mod media;
pub mod models;
pub mod notifications;
pub mod operations;
pub mod playlist;
pub mod profiles;
pub mod protocol;
pub mod public;
pub mod query;
pub mod resources;
pub mod session;
pub mod stats;
pub mod transcripts;

#[cfg(test)]
mod tests;

pub use account::{Account, AccountPage, AccountSession, PasswordReset};
pub use batch::fetch_many;
pub use blend::Blends;
pub use cache::ResponseCache;
pub use catalogue::Catalogue;
pub use charts::{chart, list_charts};
pub use client::AsyncClient;
pub use connect::{ConnectEndpoints, Player, RegisteredDevice};
pub use embeds::{get_embed, get_embed_with_client};
pub use errors::{Result, SpotApiError};
pub use history::ListeningHistory;
pub use http::{HttpClient, HttpClientConfig, HttpResponse, RateLimiter, RequestOptions};
pub use id3_combo::{classify_credits, score_search_track, ClassifiedCredits, Id3LookupQuery, SpotifyId3Bundle};
pub use library::{Library, LikedTracks};
pub use lyrics::LyricsClient;
pub use media::Media;
pub use models::*;
pub use notifications::Notifications;
pub use operations::{Operations, SearchKind, SearchOptions, DEFAULT_SEARCH_TYPES};
pub use playlist::{MoveType, PlaylistHandler, UserPlaylist};
pub use profiles::Profiles;
pub use public::Public;
pub use query::{fallback_query_hash, QueryClient, SharedQueryClient};
pub use resources::{parse_spotify_image, parse_spotify_resource, ResourceKind, SpotifyResource};
pub use session::{normalize_language, AccessToken, AuthSession, BundleSession, QueryCache, ServerConfig, SessionEndpoints};
pub use stats::ListeningStats;
pub use transcripts::Transcripts;
