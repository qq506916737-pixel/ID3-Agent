//! Persisted Pathfinder GraphQL operation names and search options.

use crate::errors::{Result, SpotApiError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// Search categories supported by Spotify's `searchDesktop` and per-kind search endpoints.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SearchKind {
    Track,
    Album,
    Artist,
    Playlist,
    Podcast,
    Audiobook,
    Episode,
    User,
    Author,
    Genre,
}

pub const DEFAULT_SEARCH_TYPES: &[SearchKind] = &[
    SearchKind::Track,
    SearchKind::Artist,
    SearchKind::Album,
    SearchKind::Playlist,
    SearchKind::Podcast,
];

impl SearchKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Track => "track",
            Self::Album => "album",
            Self::Artist => "artist",
            Self::Playlist => "playlist",
            Self::Podcast => "podcast",
            Self::Audiobook => "audiobook",
            Self::Episode => "episode",
            Self::User => "user",
            Self::Author => "author",
            Self::Genre => "genre",
        }
    }

    pub fn parse_alias(value: &str) -> Result<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "track" | "tracks" | "song" | "songs" => Ok(Self::Track),
            "album" | "albums" => Ok(Self::Album),
            "artist" | "artists" => Ok(Self::Artist),
            "playlist" | "playlists" => Ok(Self::Playlist),
            "podcast" | "podcasts" | "show" | "shows" => Ok(Self::Podcast),
            "audiobook" | "audiobooks" => Ok(Self::Audiobook),
            "episode" | "episodes" => Ok(Self::Episode),
            "user" | "users" | "profile" | "profiles" => Ok(Self::User),
            "author" | "authors" => Ok(Self::Author),
            "genre" | "genres" => Ok(Self::Genre),
            _ => Err(SpotApiError::invalid(format!(
                "Unsupported Spotify search kind: {value}"
            ))),
        }
    }

    /// Candidate GraphQL response keys inside `data.searchV2` for this search kind.
    pub const fn desktop_sections(self) -> &'static [&'static str] {
        match self {
            Self::Track => &["tracksV2", "tracks"],
            Self::Album => &["albumsV2", "albums"],
            Self::Artist => &["artists"],
            Self::Playlist => &["playlists"],
            Self::Podcast => &["podcasts"],
            Self::Audiobook => &["audiobooks"],
            Self::Episode => &["episodes"],
            Self::User => &["users"],
            Self::Author => &["authors"],
            Self::Genre => &["genres"],
        }
    }
}

/// Persisted Pathfinder v2 GraphQL operation identifiers mirrored from SpotAPI v2.1.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operations {
    // Catalogue reads
    GetTrack,
    GetAlbum,
    QueryAlbumTracks,
    QueryArtistOverview,
    QueryArtistRelated,
    QueryArtistDiscoveredOn,
    QueryArtistDiscographyAll,
    QueryArtistDiscographyAlbums,
    QueryArtistDiscographySingles,
    QueryArtistDiscographyCompilations,
    QueryTrackCreditsGroupedModal,
    QueryTrackCreditsModal,
    FetchPlaylistMetadata,
    FetchPlaylistContents,
    FetchPlaylist,
    QueryShowMetadataV2,
    QueryPodcastEpisodes,
    QueryBookChapters,
    GetEpisodeOrChapter,
    SimilarAlbumsBasedOnThisTrack,
    ArtistConcerts,
    FetchExtractedColors,

    // Search
    SearchDesktop,
    SearchTracks,
    SearchAlbums,
    SearchArtists,
    SearchPlaylists,
    SearchPodcasts,
    SearchEpisodes,
    SearchAudiobooks,
    SearchUsers,
    SearchAuthors,
    SearchGenres,

    // Profile / Library / Account / Playlist mutations
    ProfileAttributes,
    LibraryV3,
    FetchLibraryTracks,
    AreEntitiesInLibrary,
    AddToLibrary,
    RemoveFromLibrary,
    PinLibraryItem,
    UnpinLibraryItem,
    AddToPlaylist,
    RemoveFromPlaylist,
    MoveItemsInPlaylist,
    IsFollowingUsers,
    FollowUsers,
    UnfollowUsers,
    Recents,
    UserTopContent,
}

impl Operations {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::GetTrack => "getTrack",
            Self::GetAlbum => "getAlbum",
            Self::QueryAlbumTracks => "queryAlbumTracks",
            Self::QueryArtistOverview => "queryArtistOverview",
            Self::QueryArtistRelated => "queryArtistRelated",
            Self::QueryArtistDiscoveredOn => "queryArtistDiscoveredOn",
            Self::QueryArtistDiscographyAll => "queryArtistDiscographyAll",
            Self::QueryArtistDiscographyAlbums => "queryArtistDiscographyAlbums",
            Self::QueryArtistDiscographySingles => "queryArtistDiscographySingles",
            Self::QueryArtistDiscographyCompilations => "queryArtistDiscographyCompilations",
            Self::QueryTrackCreditsGroupedModal => "queryTrackCreditsGroupedModal",
            Self::QueryTrackCreditsModal => "queryTrackCreditsModal",
            Self::FetchPlaylistMetadata => "fetchPlaylistMetadata",
            Self::FetchPlaylistContents => "fetchPlaylistContents",
            Self::FetchPlaylist => "fetchPlaylist",
            Self::QueryShowMetadataV2 => "queryShowMetadataV2",
            Self::QueryPodcastEpisodes => "queryPodcastEpisodes",
            Self::QueryBookChapters => "queryBookChapters",
            Self::GetEpisodeOrChapter => "getEpisodeOrChapter",
            Self::SimilarAlbumsBasedOnThisTrack => "similarAlbumsBasedOnThisTrack",
            Self::ArtistConcerts => "ArtistConcerts",
            Self::FetchExtractedColors => "fetchExtractedColors",
            Self::SearchDesktop => "searchDesktop",
            Self::SearchTracks => "searchTracks",
            Self::SearchAlbums => "searchAlbums",
            Self::SearchArtists => "searchArtists",
            Self::SearchPlaylists => "searchPlaylists",
            Self::SearchPodcasts => "searchPodcasts",
            Self::SearchEpisodes => "searchEpisodes",
            Self::SearchAudiobooks => "searchAudiobooks",
            Self::SearchUsers => "searchUsers",
            Self::SearchAuthors => "searchAuthors",
            Self::SearchGenres => "searchGenres",
            Self::ProfileAttributes => "profileAttributes",
            Self::LibraryV3 => "libraryV3",
            Self::FetchLibraryTracks => "fetchLibraryTracks",
            Self::AreEntitiesInLibrary => "areEntitiesInLibrary",
            Self::AddToLibrary => "addToLibrary",
            Self::RemoveFromLibrary => "removeFromLibrary",
            Self::PinLibraryItem => "pinItemInLibrary",
            Self::UnpinLibraryItem => "unpinItemInLibrary",
            Self::AddToPlaylist => "addToPlaylist",
            Self::RemoveFromPlaylist => "removeFromPlaylist",
            Self::MoveItemsInPlaylist => "moveItemsInPlaylist",
            Self::IsFollowingUsers => "isFollowingUsers",
            Self::FollowUsers => "followUsers",
            Self::UnfollowUsers => "unfollowUsers",
            Self::Recents => "recents",
            Self::UserTopContent => "userTopContent",
        }
    }

    pub const fn is_read_only(self) -> bool {
        !matches!(
            self,
            Self::AddToLibrary
                | Self::RemoveFromLibrary
                | Self::PinLibraryItem
                | Self::UnpinLibraryItem
                | Self::AddToPlaylist
                | Self::RemoveFromPlaylist
                | Self::MoveItemsInPlaylist
                | Self::FollowUsers
                | Self::UnfollowUsers
        )
    }

    pub fn is_read_operation_name(name: &str) -> bool {
        !matches!(
            name,
            "addToLibrary"
                | "removeFromLibrary"
                | "pinItemInLibrary"
                | "unpinItemInLibrary"
                | "addToPlaylist"
                | "removeFromPlaylist"
                | "moveItemsInPlaylist"
                | "followUsers"
                | "unfollowUsers"
        )
    }

    pub const fn is_public_cacheable(self) -> bool {
        matches!(
            self,
            Self::GetTrack
                | Self::GetAlbum
                | Self::QueryArtistOverview
                | Self::GetEpisodeOrChapter
                | Self::QueryShowMetadataV2
                | Self::QueryPodcastEpisodes
                | Self::QueryAlbumTracks
                | Self::SearchDesktop
                | Self::QueryArtistRelated
                | Self::SimilarAlbumsBasedOnThisTrack
                | Self::ArtistConcerts
                | Self::FetchExtractedColors
        )
    }

    /// Corresponding `searchV2` section names for single-kind search operations.
    pub const fn search_sections(self) -> Option<&'static [&'static str]> {
        match self {
            Self::SearchTracks => Some(SearchKind::Track.desktop_sections()),
            Self::SearchAlbums => Some(SearchKind::Album.desktop_sections()),
            Self::SearchArtists => Some(SearchKind::Artist.desktop_sections()),
            Self::SearchPlaylists => Some(SearchKind::Playlist.desktop_sections()),
            Self::SearchPodcasts => Some(SearchKind::Podcast.desktop_sections()),
            Self::SearchEpisodes => Some(SearchKind::Episode.desktop_sections()),
            Self::SearchAudiobooks => Some(SearchKind::Audiobook.desktop_sections()),
            Self::SearchUsers => Some(SearchKind::User.desktop_sections()),
            Self::SearchAuthors => Some(SearchKind::Author.desktop_sections()),
            Self::SearchGenres => Some(SearchKind::Genre.desktop_sections()),
            _ => None,
        }
    }

    /// Primary root key in Pathfinder `data` envelope for single-resource operations.
    pub const fn resource_root_key(self) -> Option<&'static str> {
        match self {
            Self::GetTrack => Some("trackUnion"),
            Self::GetAlbum => Some("albumUnion"),
            Self::QueryArtistOverview | Self::QueryArtistDiscoveredOn => Some("artistUnion"),
            Self::FetchPlaylistMetadata | Self::FetchPlaylist => Some("playlistV2"),
            Self::QueryShowMetadataV2 => Some("podcastUnionV2"),
            Self::GetEpisodeOrChapter => Some("episodeUnionV2"),
            _ => None,
        }
    }
}

/// Inclusion options sent in Spotify's `searchDesktop` GraphQL variables.
#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub limit: usize,
    pub number_of_top_results: usize,
    pub include_audiobooks: bool,
    pub include_artist_has_concerts_field: bool,
    pub include_pre_releases: bool,
    pub include_authors: bool,
    pub include_episode_content_ratings_v2: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            limit: 20,
            number_of_top_results: 5,
            include_audiobooks: false,
            include_artist_has_concerts_field: false,
            include_pre_releases: true,
            include_authors: false,
            include_episode_content_ratings_v2: false,
        }
    }
}

impl SearchOptions {
    pub fn with_limit(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }

    pub fn to_variables(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("limit".into(), json!(self.limit));
        m.insert("numberOfTopResults".into(), json!(self.number_of_top_results));
        m.insert("includeAudiobooks".into(), json!(self.include_audiobooks));
        m.insert(
            "includeArtistHasConcertsField".into(),
            json!(self.include_artist_has_concerts_field),
        );
        m.insert("includePreReleases".into(), json!(self.include_pre_releases));
        m.insert("includeAuthors".into(), json!(self.include_authors));
        m.insert(
            "includeEpisodeContentRatingsV2".into(),
            json!(self.include_episode_content_ratings_v2),
        );
        m
    }
}
