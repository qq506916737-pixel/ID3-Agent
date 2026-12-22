//! One-shot `Public` catalogue helpers matching upstream `spotapi.Public`.

use crate::catalogue::Catalogue;
use crate::charts::list_charts as builtin_charts;
use crate::embeds::get_embed as fetch_embed;
use crate::errors::Result;
use crate::models::catalogue::{
    Album, AlbumDetails, Artist, ArtistDetails, ArtistRelatedArtist, ArtistTopTrack,
    PlaylistDetails, PodcastDetails, PodcastEpisodeDetails, PublicProfile, Track, TrackCredits,
    TrackDetails,
};
use crate::models::discovery::{Canvas, Chart, Concert, CoverColors, RecommendedTrack};
use crate::models::embeds::Embed;
use crate::models::extras::BatchItem;
use crate::models::search::{SearchResults, SpotifyItem};
use crate::operations::{SearchKind, SearchOptions};
use crate::resources::{parse_spotify_resource, ResourceKind, SpotifyResource};

/// Stateless public Spotify catalogue facade (no API key required).
/// For repeated queries across a batch, reuse [`Catalogue`] or [`crate::query::SharedQueryClient`].
pub struct Public;

impl Public {
    pub fn parse_url(value: &str, kind: Option<ResourceKind>) -> Result<SpotifyResource> {
        parse_spotify_resource(value, kind)
    }

    pub fn list_charts() -> &'static [Chart] {
        builtin_charts()
    }

    pub async fn search(
        query: &str,
        types: Option<&[SearchKind]>,
        options: Option<SearchOptions>,
        language: &str,
    ) -> Result<SearchResults> {
        Catalogue::anonymous(None, language)
            .await?
            .search(query, types, options)
            .await
    }

    pub async fn get(
        value: &str,
        kind: Option<ResourceKind>,
        language: &str,
    ) -> Result<SpotifyItem> {
        Catalogue::anonymous(None, language)
            .await?
            .get(value, kind)
            .await
    }

    pub async fn lookup(
        value: &str,
        kind: Option<ResourceKind>,
        fallback: bool,
        language: &str,
    ) -> Result<SpotifyItem> {
        Catalogue::anonymous(None, language)
            .await?
            .lookup(value, kind, fallback)
            .await
    }

    pub async fn get_track(uri: &str, language: &str) -> Result<TrackDetails> {
        Catalogue::anonymous(None, language)
            .await?
            .get_track(uri)
            .await
    }

    pub async fn get_album(uri: &str, language: &str) -> Result<AlbumDetails> {
        Catalogue::anonymous(None, language)
            .await?
            .get_album(uri)
            .await
    }

    pub async fn get_artist(uri: &str, language: &str) -> Result<ArtistDetails> {
        Catalogue::anonymous(None, language)
            .await?
            .get_artist(uri)
            .await
    }

    pub async fn get_track_credits(uri: &str, language: &str) -> Result<TrackCredits> {
        Catalogue::anonymous(None, language)
            .await?
            .get_track_credits(uri)
            .await
    }

    pub async fn get_playlist(uri: &str, language: &str) -> Result<PlaylistDetails> {
        Catalogue::anonymous(None, language)
            .await?
            .get_playlist(uri)
            .await
    }

    pub async fn get_podcast(uri: &str, language: &str) -> Result<PodcastDetails> {
        Catalogue::anonymous(None, language)
            .await?
            .get_podcast(uri)
            .await
    }

    pub async fn get_podcast_episode(uri: &str, language: &str) -> Result<PodcastEpisodeDetails> {
        Catalogue::anonymous(None, language)
            .await?
            .get_podcast_episode(uri)
            .await
    }

    pub async fn get_profile(value: &str, limit: usize, language: &str) -> Result<PublicProfile> {
        Catalogue::anonymous(None, language)
            .await?
            .get_profile(value, limit)
            .await
    }

    pub async fn get_related_artists(
        uri: &str,
        language: &str,
    ) -> Result<Vec<ArtistRelatedArtist>> {
        Catalogue::anonymous(None, language)
            .await?
            .get_related_artists(uri)
            .await
    }

    pub async fn get_artist_top_tracks(uri: &str, language: &str) -> Result<Vec<ArtistTopTrack>> {
        Catalogue::anonymous(None, language)
            .await?
            .get_artist_top_tracks(uri)
            .await
    }

    pub async fn get_similar_albums(track: &str, limit: usize, language: &str) -> Result<Vec<Album>> {
        Catalogue::anonymous(None, language)
            .await?
            .get_similar_albums(track, limit)
            .await
    }

    pub async fn get_artist_events(artist: &str, language: &str) -> Result<Vec<Concert>> {
        Catalogue::anonymous(None, language)
            .await?
            .get_artist_events(artist)
            .await
    }

    pub async fn get_colors(image: &str, language: &str) -> Result<CoverColors> {
        Catalogue::anonymous(None, language)
            .await?
            .get_colors(image)
            .await
    }

    pub async fn get_chart(key: &str, language: &str) -> Result<PlaylistDetails> {
        Catalogue::anonymous(None, language)
            .await?
            .get_chart(key)
            .await
    }

    pub async fn get_radio(seed: &str, language: &str) -> Result<Option<SpotifyResource>> {
        Catalogue::anonymous(None, language)
            .await?
            .get_radio(seed)
            .await
    }

    pub async fn get_playlist_recommendations(
        playlist: &str,
        limit: usize,
        skip: &[String],
    ) -> Result<Vec<RecommendedTrack>> {
        Catalogue::anonymous(None, "en")
            .await?
            .get_playlist_recommendations(playlist, limit, skip)
            .await
    }

    pub async fn get_canvas(track: &str) -> Result<Option<Canvas>> {
        Catalogue::anonymous(None, "en")
            .await?
            .get_canvas(track)
            .await
    }

    pub async fn get_canvases(tracks: &[String]) -> Result<Vec<Canvas>> {
        Catalogue::anonymous(None, "en")
            .await?
            .get_canvases(tracks)
            .await
    }

    pub async fn get_embed(value: &str, kind: Option<ResourceKind>) -> Result<Embed> {
        fetch_embed(value, kind, None).await
    }

    pub async fn search_tracks(query: &str, limit: usize, max_pages: usize) -> Result<Vec<Track>> {
        Catalogue::anonymous(None, "en")
            .await?
            .search_tracks(query, limit, max_pages)
            .await
    }

    pub async fn search_artists(
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Artist>> {
        Catalogue::anonymous(None, "en")
            .await?
            .search_artists(query, limit, max_pages)
            .await
    }

    pub async fn fetch_many(
        values: &[String],
        kind: Option<ResourceKind>,
        concurrency: usize,
        language: &str,
    ) -> Result<Vec<BatchItem<SpotifyItem>>> {
        Catalogue::anonymous(None, language)
            .await?
            .fetch_many(values, kind, concurrency)
            .await
    }
}
