//! Grouped search results and polymorphic `SpotifyItem` enum.

use crate::models::catalogue::{
    Album, AlbumDetails, Artist, ArtistDetails, Audiobook, Author, Episode, Genre, Playlist,
    PlaylistDetails, Podcast, PodcastDetails, PodcastEpisodeDetails, PublicProfile, Track,
    TrackDetails, User,
};
use crate::models::embeds::Embed;
use crate::operations::SearchKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Typed search hits grouped by category in Spotify's returned order.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SearchResults {
    pub query: String,
    pub requested_types: Vec<SearchKind>,
    pub tracks: Vec<Track>,
    pub albums: Vec<Album>,
    pub artists: Vec<Artist>,
    pub playlists: Vec<Playlist>,
    pub podcasts: Vec<Podcast>,
    pub audiobooks: Vec<Audiobook>,
    pub episodes: Vec<Episode>,
    pub authors: Vec<Author>,
    pub genres: Vec<Genre>,
    pub users: Vec<User>,
}

impl SearchResults {
    pub fn is_empty(&self) -> bool {
        self.total_hits() == 0
    }

    pub fn total_hits(&self) -> usize {
        self.tracks.len()
            + self.albums.len()
            + self.artists.len()
            + self.playlists.len()
            + self.podcasts.len()
            + self.audiobooks.len()
            + self.episodes.len()
            + self.authors.len()
            + self.genres.len()
            + self.users.len()
    }
}

/// Polymorphic resource returned by `Catalogue::get` and `Catalogue::lookup`.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "entityKind", rename_all = "camelCase")]
pub enum SpotifyItem {
    Track(Box<TrackDetails>),
    Album(Box<AlbumDetails>),
    Artist(Box<ArtistDetails>),
    Episode(Box<PodcastEpisodeDetails>),
    Playlist(Box<PlaylistDetails>),
    Podcast(Box<PodcastDetails>),
    Profile(Box<PublicProfile>),
    Audiobook(Box<Audiobook>),
    Embed(Box<Embed>),
    Raw(Value),
}
