//! Reusable typed access to Spotify's public catalogue mirroring upstream `spotapi.Catalogue`.

use crate::batch::fetch_many as run_fetch_many;
use crate::cache::ResponseCache;
use crate::charts::{chart as lookup_chart, list_charts as builtin_charts};
use crate::embeds::get_embed_with_client;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::catalogue::{
    Album, AlbumDetails, AlbumTrack, Artist, ArtistDetails, ArtistRelatedArtist,
    ArtistRelatedArtists, ArtistRelease, ArtistReleaseGroups, ArtistTopTrack, Audiobook,
    AudiobookChapter, Author, Credit, Episode, Genre, Playlist, PlaylistDetails, PlaylistEntry,
    PlaylistItem, PlaylistTrack, Podcast, PodcastDetails, PodcastEpisodeDetails, PublicProfile,
    Track, TrackCredits, TrackDetails, User,
};
use crate::models::discovery::{
    parse_recommended_tracks, Canvas, Chart, Concert, CoverColors, RecommendedTrack,
};
use crate::models::extras::BatchItem;
use crate::models::search::{SearchResults, SpotifyItem};
use crate::models::transcripts::Transcript;
use crate::operations::{Operations, SearchKind, SearchOptions, DEFAULT_SEARCH_TYPES};
use crate::protocol::protobuf::{encode_field_bytes, encode_field_str, ProtoMessage};
use crate::protocol::routes::{profile_url, radio_url, CANVASES, RECOMMENDATIONS};
use crate::query::{extract_resource_data, parse_connection_items, QueryClient};
use crate::resources::{parse_spotify_image, parse_spotify_resource, ResourceKind, SpotifyResource};
use crate::session::AuthSession;
use crate::transcripts::Transcripts;
use futures::{stream, StreamExt};
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};
use std::sync::Arc;

fn validate_page_limit(limit: usize) -> Result<()> {
    if !(1..=100).contains(&limit) {
        return Err(SpotApiError::invalid(
            "limit must be an integer between 1 and 100",
        ));
    }
    Ok(())
}

/// Reusable typed Spotify public catalogue client backed by one `QueryClient` / `AuthSession`.
#[derive(Clone)]
pub struct Catalogue {
    queries: QueryClient,
}

impl Catalogue {
    /// Open a new anonymous catalogue client (zero API keys needed).
    pub async fn anonymous(proxy: Option<&str>, language: &str) -> Result<Self> {
        let qc = QueryClient::create(proxy, language).await?;
        Ok(Self { queries: qc })
    }

    /// Open a new anonymous catalogue client with opt-in response caching.
    pub async fn anonymous_cached(
        proxy: Option<&str>,
        language: &str,
        cache: Arc<ResponseCache>,
    ) -> Result<Self> {
        let qc = QueryClient::create(proxy, language).await?;
        let ns = format!("{}|{}", language, proxy.unwrap_or("direct"));
        Ok(Self {
            queries: qc.with_cache(cache, ns),
        })
    }

    /// Wrap an existing `AuthSession` (anonymous or cookie-authenticated).
    pub fn from_session(session: Arc<AuthSession>) -> Self {
        Self {
            queries: QueryClient::new(session),
        }
    }

    /// Wrap an existing `QueryClient`.
    pub fn from_queries(queries: QueryClient) -> Self {
        Self { queries }
    }

    pub fn queries(&self) -> &QueryClient {
        &self.queries
    }

    pub fn parse_url(value: &str, kind: Option<ResourceKind>) -> Result<SpotifyResource> {
        parse_spotify_resource(value, kind)
    }

    /// Fetch any Spotify resource by URL, URI, or typed ID.
    pub async fn get(&self, value: &str, kind: Option<ResourceKind>) -> Result<SpotifyItem> {
        let resource = parse_spotify_resource(value, kind)?;
        match resource.kind {
            ResourceKind::Track => Ok(SpotifyItem::Track(Box::new(
                self.get_track(&resource.uri).await?,
            ))),
            ResourceKind::Album => Ok(SpotifyItem::Album(Box::new(
                self.get_album(&resource.uri).await?,
            ))),
            ResourceKind::Artist => Ok(SpotifyItem::Artist(Box::new(
                self.get_artist(&resource.uri).await?,
            ))),
            ResourceKind::Episode => Ok(SpotifyItem::Episode(Box::new(
                self.get_podcast_episode(&resource.uri).await?,
            ))),
            ResourceKind::Playlist => Ok(SpotifyItem::Playlist(Box::new(
                self.get_playlist(&resource.uri).await?,
            ))),
            ResourceKind::Show => self.show_details(&resource.uri).await,
            ResourceKind::User => Ok(SpotifyItem::Profile(Box::new(
                self.get_profile(&resource.uri, 20).await?,
            ))),
            ResourceKind::Audiobook => Ok(SpotifyItem::Audiobook(Box::new(
                self.get_audiobook(&resource.uri).await?,
            ))),
            ResourceKind::Chapter => Ok(SpotifyItem::Raw(
                self.queries
                    .resource_raw(&resource.uri, Operations::GetEpisodeOrChapter)
                    .await?,
            )),
        }
    }

    /// Read a rich resource, falling back to public Embed HTML on transient/contract failures.
    pub async fn lookup(
        &self,
        value: &str,
        kind: Option<ResourceKind>,
        fallback: bool,
    ) -> Result<SpotifyItem> {
        let resource = parse_spotify_resource(value, kind)?;
        match self.get(&resource.uri, Some(resource.kind)).await {
            Ok(item) => Ok(item),
            Err(err)
                if fallback
                    && !self.queries.session().is_authenticated_user()
                    && resource.kind.supports_public_embed()
                    && err.is_fallback_eligible() =>
            {
                let embed = get_embed_with_client(
                    self.queries.client(),
                    &resource.uri,
                    Some(resource.kind),
                    None,
                )
                .await?;
                Ok(SpotifyItem::Embed(Box::new(embed)))
            }
            Err(err) => Err(err),
        }
    }

    /// Consolidated multi-category Spotify search via `searchDesktop`.
    pub async fn search(
        &self,
        query: &str,
        types: Option<&[SearchKind]>,
        options: Option<SearchOptions>,
    ) -> Result<SearchResults> {
        let term = query.trim();
        if term.is_empty() {
            return Err(SpotApiError::invalid("Search query must not be empty"));
        }
        let requested_slice = types.unwrap_or(DEFAULT_SEARCH_TYPES);
        if requested_slice.is_empty() {
            return Err(SpotApiError::invalid(
                "At least one search type must be requested",
            ));
        }
        let mut selected = Vec::new();
        for &k in requested_slice {
            if !selected.contains(&k) {
                selected.push(k);
            }
        }

        let mut opts = options.unwrap_or_default();
        validate_page_limit(opts.limit)?;
        opts.include_audiobooks |= selected.contains(&SearchKind::Audiobook);
        opts.include_authors |= selected.contains(&SearchKind::Author);
        opts.include_episode_content_ratings_v2 |= selected.contains(&SearchKind::Episode);

        let mut vars = opts.to_variables();
        vars.insert("searchTerm".into(), json!(term));
        vars.insert("offset".into(), json!(0));
        vars.insert("isPrefix".into(), Value::Null);
        vars.insert("sectionFilters".into(), json!(["GENERIC"]));

        let data = self
            .queries
            .query_op(Operations::SearchDesktop, Value::Object(vars))
            .await?;
        let root = data
            .get("searchV2")
            .or_else(|| data.get("search"))
            .filter(|v| v.is_object())
            .ok_or_else(|| SpotApiError::base("searchDesktop: missing searchV2 response"))?;

        let parse_kind = |kind: SearchKind| -> Option<&Value> {
            if !selected.contains(&kind) {
                return None;
            }
            kind.desktop_sections()
                .iter()
                .find_map(|name| root.get(*name).filter(|v| v.is_object()))
        };

        let parse_vec = |kind: SearchKind| -> Vec<Value> {
            let _ = kind;
            Vec::new()
        };
        let _ = parse_vec;

        fn decode_section<T: DeserializeOwned>(section: Option<&Value>) -> Vec<T> {
            section
                .and_then(|s| parse_connection_items(s, "searchDesktop", true).ok())
                .unwrap_or_default()
        }

        Ok(SearchResults {
            query: term.to_string(),
            requested_types: selected.clone(),
            tracks: decode_section(parse_kind(SearchKind::Track)),
            albums: decode_section(parse_kind(SearchKind::Album)),
            artists: decode_section(parse_kind(SearchKind::Artist)),
            playlists: decode_section(parse_kind(SearchKind::Playlist)),
            podcasts: decode_section(parse_kind(SearchKind::Podcast)),
            audiobooks: decode_section(parse_kind(SearchKind::Audiobook)),
            episodes: decode_section(parse_kind(SearchKind::Episode)),
            users: decode_section(parse_kind(SearchKind::User)),
            authors: decode_section(parse_kind(SearchKind::Author)),
            genres: decode_section(parse_kind(SearchKind::Genre)),
        })
    }

    /// Paginated search helper for a specific search category (`max_pages` bounds total requests).
    pub async fn search_tracks(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Track>> {
        self.search_kind_pages(query, SearchKind::Track, limit, max_pages)
            .await
    }

    pub async fn search_albums(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Album>> {
        self.search_kind_pages(query, SearchKind::Album, limit, max_pages)
            .await
    }

    pub async fn search_artists(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Artist>> {
        self.search_kind_pages(query, SearchKind::Artist, limit, max_pages)
            .await
    }

    pub async fn search_playlists(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Playlist>> {
        self.search_kind_pages(query, SearchKind::Playlist, limit, max_pages)
            .await
    }

    pub async fn search_podcasts(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Podcast>> {
        self.search_kind_pages(query, SearchKind::Podcast, limit, max_pages)
            .await
    }

    pub async fn search_episodes(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Episode>> {
        self.search_kind_pages(query, SearchKind::Episode, limit, max_pages)
            .await
    }

    pub async fn search_audiobooks(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Audiobook>> {
        self.search_kind_pages(query, SearchKind::Audiobook, limit, max_pages)
            .await
    }

    pub async fn search_users(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<User>> {
        self.search_kind_pages(query, SearchKind::User, limit, max_pages)
            .await
    }

    pub async fn search_authors(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Author>> {
        self.search_kind_pages(query, SearchKind::Author, limit, max_pages)
            .await
    }

    pub async fn search_genres(
        &self,
        query: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<Genre>> {
        self.search_kind_pages(query, SearchKind::Genre, limit, max_pages)
            .await
    }

    async fn search_kind_pages<T: DeserializeOwned>(
        &self,
        query: &str,
        kind: SearchKind,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<T>> {
        let term = query.trim();
        if term.is_empty() {
            return Err(SpotApiError::invalid("Search query must not be empty"));
        }
        validate_page_limit(limit)?;
        let mut opts = SearchOptions::with_limit(limit);
        opts.include_audiobooks = kind == SearchKind::Audiobook;
        opts.include_authors = kind == SearchKind::Author;
        opts.include_episode_content_ratings_v2 = kind == SearchKind::Episode;

        let mut vars = opts.to_variables();
        vars.insert("searchTerm".into(), json!(term));
        vars.insert("offset".into(), json!(0));
        vars.insert("isPrefix".into(), Value::Null);
        vars.insert("sectionFilters".into(), json!(["GENERIC"]));

        let sections = kind.desktop_sections();
        let pages = self
            .queries
            .paginate_collect(Operations::SearchDesktop.as_str(), vars, max_pages, |data| {
                let root = data
                    .get("searchV2")
                    .or_else(|| data.get("search"))
                    .filter(|v| v.is_object())
                    .ok_or_else(|| {
                        SpotApiError::base("searchDesktop: missing searchV2 response")
                    })?;
                sections
                    .iter()
                    .find_map(|s| root.get(*s).filter(|v| v.is_object()).cloned())
                    .ok_or_else(|| {
                        SpotApiError::base(format!(
                            "searchDesktop: missing {} section",
                            sections.join("/")
                        ))
                    })
            })
            .await?;

        let mut out = Vec::new();
        for page in pages {
            let items = parse_connection_items::<T>(&page, "searchDesktop", true)?;
            out.extend(items);
        }
        Ok(out)
    }

    pub async fn get_track(&self, value: &str) -> Result<TrackDetails> {
        let res = parse_spotify_resource(value, Some(ResourceKind::Track))?;
        let track: TrackDetails = self.queries.resource(&res.uri, Operations::GetTrack).await?;
        if track.resolved_id().is_empty() || track.name.is_empty() {
            return Err(SpotApiError::base("get_track returned incomplete track details"));
        }
        Ok(track)
    }

    pub async fn get_album(&self, value: &str) -> Result<AlbumDetails> {
        let res = parse_spotify_resource(value, Some(ResourceKind::Album))?;
        let album: AlbumDetails = self.queries.resource(&res.uri, Operations::GetAlbum).await?;
        if album.id().is_empty() || album.name.is_empty() {
            return Err(SpotApiError::base("get_album returned incomplete album details"));
        }
        Ok(album)
    }

    pub async fn get_artist(&self, value: &str) -> Result<ArtistDetails> {
        let res = parse_spotify_resource(value, Some(ResourceKind::Artist))?;
        let artist: ArtistDetails = self
            .queries
            .resource(&res.uri, Operations::QueryArtistOverview)
            .await?;
        if artist.id.is_empty() || artist.profile.name.is_empty() {
            return Err(SpotApiError::base(
                "queryArtistOverview returned incomplete artist data",
            ));
        }
        Ok(artist)
    }

    pub async fn get_tracks(&self, tracks: &[String]) -> Result<Vec<TrackDetails>> {
        self.get_many_ordered(tracks, |uri| async move { self.get_track(&uri).await })
            .await
    }

    pub async fn get_albums(&self, albums: &[String]) -> Result<Vec<AlbumDetails>> {
        self.get_many_ordered(albums, |uri| async move { self.get_album(&uri).await })
            .await
    }

    pub async fn get_artists(&self, artists: &[String]) -> Result<Vec<ArtistDetails>> {
        self.get_many_ordered(artists, |uri| async move { self.get_artist(&uri).await })
            .await
    }

    async fn get_many_ordered<T, F, Fut>(&self, values: &[String], f: F) -> Result<Vec<T>>
    where
        F: Fn(String) -> Fut,
        Fut: std::future::Future<Output = Result<T>>,
    {
        let f_ref = &f;
        let mut results: Vec<(usize, T)> = Vec::with_capacity(values.len());
        let mut stream_out = stream::iter(values.iter().cloned().enumerate())
            .map(|(i, v)| async move { Ok::<_, SpotApiError>((i, f_ref(v).await?)) })
            .buffer_unordered(8);
        while let Some(item) = stream_out.next().await {
            results.push(item?);
        }
        results.sort_by_key(|(i, _)| *i);
        Ok(results.into_iter().map(|(_, v)| v).collect())
    }

    /// Fetch full song contributor credits (Composer, Lyricist, Remixer, Producer, Performer).
    pub async fn get_track_credits(&self, value: &str) -> Result<TrackCredits> {
        let res = parse_spotify_resource(value, Some(ResourceKind::Track))?;
        let data = match self
            .queries
            .query_op(
                Operations::QueryTrackCreditsGroupedModal,
                json!({ "trackUri": res.uri }),
            )
            .await
        {
            Ok(d) => d,
            Err(_) => {
                // Fallback to legacy ungrouped modal if grouped hash is absent in a build
                self.queries
                    .query_op(
                        Operations::QueryTrackCreditsModal,
                        json!({ "trackUri": res.uri }),
                    )
                    .await?
            }
        };

        let items = data
            .pointer("/trackUnion/creditsTrait/contributors/items")
            .or_else(|| data.pointer("/trackUnion/credits/contributors/items"))
            .and_then(Value::as_array)
            .ok_or_else(|| {
                SpotApiError::base("Track credits response has no contributors list")
            })?;

        let mut contributors = Vec::with_capacity(items.len());
        for item in items {
            if let Ok(credit) = serde_json::from_value::<Credit>(item.clone()) {
                if !credit.name.trim().is_empty() {
                    contributors.push(credit);
                }
            }
        }
        Ok(TrackCredits {
            uri: res.uri,
            contributors,
        })
    }

    pub async fn get_album_tracks(
        &self,
        value: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<AlbumTrack>> {
        validate_page_limit(limit)?;
        let res = parse_spotify_resource(value, Some(ResourceKind::Album))?;
        let mut vars = Map::new();
        vars.insert("uri".into(), json!(res.uri));
        vars.insert("offset".into(), json!(0));
        vars.insert("limit".into(), json!(limit));

        let pages = self
            .queries
            .paginate_collect(Operations::QueryAlbumTracks.as_str(), vars, max_pages, |data| {
                data.pointer("/albumUnion/tracksV2")
                    .filter(|v| v.is_object())
                    .cloned()
                    .ok_or_else(|| {
                        SpotApiError::base("Spotify response has no albumUnion.tracksV2 collection")
                    })
            })
            .await?;

        let mut tracks = Vec::new();
        for page in pages {
            let items = page
                .get("items")
                .and_then(Value::as_array)
                .ok_or_else(|| SpotApiError::base("Album response has no items list"))?;
            for item in items {
                if let Some(track_val) = item.get("track") {
                    if let Ok(t) = serde_json::from_value::<AlbumTrack>(track_val.clone()) {
                        tracks.push(t);
                    }
                }
            }
        }
        Ok(tracks)
    }

    pub async fn get_playlist(&self, value: &str) -> Result<PlaylistDetails> {
        let res = parse_spotify_resource(value, Some(ResourceKind::Playlist))?;
        self.queries
            .resource(&res.uri, Operations::FetchPlaylistMetadata)
            .await
    }

    pub async fn get_playlist_items(
        &self,
        value: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<PlaylistEntry>> {
        validate_page_limit(limit)?;
        let res = parse_spotify_resource(value, Some(ResourceKind::Playlist))?;
        let mut vars = Map::new();
        vars.insert("uri".into(), json!(res.uri));
        vars.insert("offset".into(), json!(0));
        vars.insert("limit".into(), json!(limit));
        vars.insert("enableWatchFeedEntrypoint".into(), json!(false));
        vars.insert("includeEpisodeContentRatingsV2".into(), json!(true));

        let pages = self
            .queries
            .paginate_collect(
                Operations::FetchPlaylistContents.as_str(),
                vars,
                max_pages,
                |data| {
                    data.pointer("/playlistV2/content")
                        .filter(|v| v.is_object())
                        .cloned()
                        .ok_or_else(|| {
                            SpotApiError::base("Spotify response has no playlistV2.content")
                        })
                },
            )
            .await?;

        let mut entries = Vec::new();
        for page in pages {
            let items = page
                .get("items")
                .and_then(Value::as_array)
                .ok_or_else(|| SpotApiError::base("Playlist response has no items list"))?;
            for row in items {
                let payload = row.pointer("/itemV2/data");
                let item = payload.and_then(|p| {
                    let uri = p.get("uri").and_then(Value::as_str)?;
                    if uri.starts_with("spotify:track:") {
                        serde_json::from_value::<PlaylistTrack>(p.clone())
                            .ok()
                            .map(|t| PlaylistItem::Track(Box::new(t)))
                    } else if uri.starts_with("spotify:episode:") {
                        serde_json::from_value::<Episode>(p.clone())
                            .ok()
                            .map(|e| PlaylistItem::Episode(Box::new(e)))
                    } else {
                        None
                    }
                });
                entries.push(PlaylistEntry {
                    item,
                    uid: row.get("uid").and_then(Value::as_str).map(ToString::to_string),
                    added_at: row
                        .pointer("/addedAt/isoString")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                });
            }
        }
        Ok(entries)
    }

    pub async fn get_playlist_tracks(
        &self,
        value: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<PlaylistTrack>> {
        let entries = self.get_playlist_items(value, limit, max_pages).await?;
        Ok(entries
            .into_iter()
            .filter_map(|e| match e.item {
                Some(PlaylistItem::Track(t)) => Some(*t),
                _ => None,
            })
            .collect())
    }

    pub async fn get_related_artists(&self, value: &str) -> Result<Vec<ArtistRelatedArtist>> {
        let res = parse_spotify_resource(value, Some(ResourceKind::Artist))?;
        let data = self
            .queries
            .query_op(Operations::QueryArtistRelated, json!({ "uri": res.uri }))
            .await?;
        let coll = data
            .pointer("/artistUnion/relatedContent/relatedArtists")
            .cloned()
            .ok_or_else(|| SpotApiError::base("Artist response has no relatedArtists"))?;
        let parsed: ArtistRelatedArtists = serde_json::from_value(coll)?;
        Ok(parsed.items)
    }

    pub async fn get_artist_top_tracks(&self, value: &str) -> Result<Vec<ArtistTopTrack>> {
        let artist = self.get_artist(value).await?;
        Ok(artist
            .discography
            .and_then(|d| d.top_tracks)
            .map(|tt| tt.items.into_iter().map(|i| i.track).collect())
            .unwrap_or_default())
    }

    pub async fn get_artist_discovered_on(&self, value: &str) -> Result<Vec<Option<Playlist>>> {
        let res = parse_spotify_resource(value, Some(ResourceKind::Artist))?;
        let data = self
            .queries
            .query_op(Operations::QueryArtistDiscoveredOn, json!({ "uri": res.uri }))
            .await?;
        let _ = extract_resource_data(&data, Operations::QueryArtistDiscoveredOn, Some(&res.uri))?;
        let items = data
            .pointer("/artistUnion/relatedContent/discoveredOnV2/items")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Artist response has no discoveredOnV2 items"))?;
        let mut out = Vec::with_capacity(items.len());
        for row in items {
            let payload = row.get("data").unwrap_or(&Value::Null);
            if payload.get("__typename").and_then(Value::as_str) == Some("GenericError") {
                out.push(None);
            } else {
                let pl: Playlist = serde_json::from_value(payload.clone())?;
                out.push(Some(pl));
            }
        }
        Ok(out)
    }

    pub async fn get_artist_releases(
        &self,
        value: &str,
        kind: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<ArtistRelease>> {
        validate_page_limit(limit)?;
        let op = match kind {
            "all" => Operations::QueryArtistDiscographyAll,
            "albums" => Operations::QueryArtistDiscographyAlbums,
            "singles" => Operations::QueryArtistDiscographySingles,
            "compilations" => Operations::QueryArtistDiscographyCompilations,
            _ => {
                return Err(SpotApiError::invalid(
                    "kind must be all, albums, singles, or compilations",
                ))
            }
        };
        let res = parse_spotify_resource(value, Some(ResourceKind::Artist))?;
        let mut vars = Map::new();
        vars.insert("uri".into(), json!(res.uri));
        vars.insert("offset".into(), json!(0));
        vars.insert("limit".into(), json!(limit));
        vars.insert("order".into(), json!("DATE_DESC"));

        let kind_owned = kind.to_string();
        let pages = self
            .queries
            .paginate_collect(op.as_str(), vars, max_pages, move |data| {
                data.pointer(&format!("/artistUnion/discography/{kind_owned}"))
                    .filter(|v| v.is_object())
                    .cloned()
                    .ok_or_else(|| {
                        SpotApiError::base("Artist response has no discography page")
                    })
            })
            .await?;

        let mut releases = Vec::new();
        for page in pages {
            let groups: ArtistReleaseGroups = serde_json::from_value(page)?;
            for g in groups.items {
                releases.extend(g.releases.items);
            }
        }
        Ok(releases)
    }

    pub async fn get_profile(&self, value: &str, limit: usize) -> Result<PublicProfile> {
        validate_page_limit(limit)?;
        let res = parse_spotify_resource(value, Some(ResourceKind::User))?;
        let data = self
            .queries
            .get_json(
                &profile_url(&res.id),
                vec![
                    ("playlist_limit".into(), limit.to_string()),
                    ("artist_limit".into(), "0".into()),
                    ("episode_limit".into(), "0".into()),
                ],
            )
            .await?;
        serde_json::from_value(data)
            .map_err(|e| SpotApiError::base(format!("Invalid public profile: {e}")))
    }

    pub async fn get_radio(&self, seed: &str) -> Result<Option<SpotifyResource>> {
        let inferred = (!seed.contains(':') && !seed.contains('/')).then_some(ResourceKind::Track);
        let res = parse_spotify_resource(seed, inferred)?;
        if !matches!(
            res.kind,
            ResourceKind::Track | ResourceKind::Artist | ResourceKind::Album
        ) {
            return Err(SpotApiError::invalid(
                "Radio requires a track, artist, or album",
            ));
        }
        let body = self
            .queries
            .get_json(
                &radio_url(&res.uri),
                vec![("response-format".into(), "json".into())],
            )
            .await?;
        let items = body
            .get("mediaItems")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned no radio result"))?;
        for item in items {
            if let Some(uri) = item.get("uri").and_then(Value::as_str) {
                if uri.starts_with("spotify:playlist:") {
                    return Ok(Some(parse_spotify_resource(uri, Some(ResourceKind::Playlist))?));
                }
            }
        }
        Ok(None)
    }

    pub async fn get_playlist_recommendations(
        &self,
        value: &str,
        limit: usize,
        skip_tracks: &[String],
    ) -> Result<Vec<RecommendedTrack>> {
        validate_page_limit(limit)?;
        let res = parse_spotify_resource(value, Some(ResourceKind::Playlist))?;
        let mut skip_ids = Vec::with_capacity(skip_tracks.len());
        for t in skip_tracks {
            skip_ids.push(parse_spotify_resource(t, Some(ResourceKind::Track))?.id);
        }
        let mut opts = RequestOptions::new();
        opts.retry_safe = Some(true);
        opts.json = Some(json!({
            "playlistURI": res.uri,
            "trackSkipIDs": skip_ids,
            "numResults": limit
        }));
        let resp = self
            .queries
            .authorized_request(Method::POST, RECOMMENDATIONS, opts)
            .await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify returned no recommendation response"))?;
        parse_recommended_tracks(&body)
    }

    pub async fn get_canvases(&self, tracks: &[String]) -> Result<Vec<Canvas>> {
        if tracks.len() > 50 {
            return Err(SpotApiError::invalid("Request at most 50 canvases at once"));
        }
        if tracks.is_empty() {
            return Ok(Vec::new());
        }
        let mut body = Vec::new();
        for t in tracks {
            let uri = parse_spotify_resource(t, Some(ResourceKind::Track))?.uri;
            let inner = encode_field_str(1, &uri);
            body.extend_from_slice(&encode_field_bytes(1, &inner));
        }
        let mut opts = RequestOptions::new();
        opts.retry_safe = Some(true);
        opts.body = Some(body);
        opts.headers
            .push(("accept".into(), "application/protobuf".into()));
        opts.headers
            .push(("content-type".into(), "application/x-protobuf".into()));

        let resp = self
            .queries
            .authorized_request(Method::POST, CANVASES, opts)
            .await?;
        if !resp
            .header("content-type")
            .unwrap_or("")
            .contains("protobuf")
        {
            return Err(SpotApiError::base(
                "Spotify returned no protobuf Canvas response",
            ));
        }
        let decoded = ProtoMessage::decode(&resp.body)?;
        Ok(decoded
            .messages(1)
            .iter()
            .map(Canvas::from_message)
            .collect())
    }

    pub async fn get_canvas(&self, track: &str) -> Result<Option<Canvas>> {
        let mut items = self.get_canvases(&[track.to_string()]).await?;
        Ok(items.pop())
    }

    async fn show_details(&self, value: &str) -> Result<SpotifyItem> {
        let inferred = (!value.contains(':') && !value.contains('/')).then_some(ResourceKind::Show);
        let res = parse_spotify_resource(value, inferred)?;
        if !matches!(res.kind, ResourceKind::Show | ResourceKind::Audiobook) {
            return Err(SpotApiError::invalid(
                "Expected a Spotify show or audiobook",
            ));
        }
        let uri = format!("spotify:show:{}", res.id);
        let node = self
            .queries
            .resource_raw(&uri, Operations::QueryShowMetadataV2)
            .await?;
        match node.get("__typename").and_then(Value::as_str) {
            Some("Audiobook") => Ok(SpotifyItem::Audiobook(Box::new(serde_json::from_value(
                node,
            )?))),
            Some("Podcast") => Ok(SpotifyItem::Podcast(Box::new(serde_json::from_value(
                node,
            )?))),
            _ => Err(SpotApiError::base(
                "Spotify returned no podcast or audiobook metadata",
            )),
        }
    }

    pub async fn get_podcast(&self, value: &str) -> Result<PodcastDetails> {
        match self.show_details(value).await? {
            SpotifyItem::Podcast(p) => Ok(*p),
            SpotifyItem::Audiobook(_) => Err(SpotApiError::invalid(
                "This is an audiobook; use get_audiobook()",
            )),
            _ => Err(SpotApiError::base("Unexpected show metadata variant")),
        }
    }

    pub async fn get_audiobook(&self, value: &str) -> Result<Audiobook> {
        match self.show_details(value).await? {
            SpotifyItem::Audiobook(a) => Ok(*a),
            SpotifyItem::Podcast(_) => Err(SpotApiError::invalid(
                "This is a podcast; use get_podcast()",
            )),
            _ => Err(SpotApiError::base("Unexpected show metadata variant")),
        }
    }

    pub async fn get_podcast_episode(&self, value: &str) -> Result<PodcastEpisodeDetails> {
        let res = parse_spotify_resource(value, Some(ResourceKind::Episode))?;
        let ep: PodcastEpisodeDetails = self
            .queries
            .resource(&res.uri, Operations::GetEpisodeOrChapter)
            .await?;
        if ep.id.is_empty() || ep.name.is_empty() {
            return Err(SpotApiError::base(
                "get_podcast_episode returned incomplete details",
            ));
        }
        Ok(ep)
    }

    pub async fn get_podcast_episodes(
        &self,
        value: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<PodcastEpisodeDetails>> {
        validate_page_limit(limit)?;
        let res = parse_spotify_resource(value, Some(ResourceKind::Show))?;
        let mut vars = Map::new();
        vars.insert("uri".into(), json!(res.uri));
        vars.insert("offset".into(), json!(0));
        vars.insert("limit".into(), json!(limit));
        vars.insert("includeEpisodeContentRatingsV2".into(), json!(true));
        self.show_connection_items(Operations::QueryPodcastEpisodes, "episodesV2", vars, max_pages)
            .await
    }

    pub async fn get_audiobook_chapters(
        &self,
        value: &str,
        limit: usize,
        max_pages: usize,
    ) -> Result<Vec<AudiobookChapter>> {
        validate_page_limit(limit)?;
        let res = parse_spotify_resource(value, Some(ResourceKind::Show))?;
        let mut vars = Map::new();
        vars.insert("uri".into(), json!(res.uri));
        vars.insert("offset".into(), json!(0));
        vars.insert("limit".into(), json!(limit));
        self.show_connection_items(Operations::QueryBookChapters, "chaptersV2", vars, max_pages)
            .await
    }

    async fn show_connection_items<T: DeserializeOwned>(
        &self,
        op: Operations,
        connection: &str,
        vars: Map<String, Value>,
        max_pages: usize,
    ) -> Result<Vec<T>> {
        let conn = connection.to_string();
        let pages = self
            .queries
            .paginate_collect(op.as_str(), vars, max_pages, move |data| {
                data.pointer(&format!("/podcastUnionV2/{conn}"))
                    .filter(|v| v.is_object())
                    .cloned()
                    .ok_or_else(|| {
                        SpotApiError::base(format!(
                            "Spotify response has no podcastUnionV2.{conn}"
                        ))
                    })
            })
            .await?;

        let mut out = Vec::new();
        for page in pages {
            let items = page
                .get("items")
                .or_else(|| page.get("_items"))
                .and_then(Value::as_array)
                .ok_or_else(|| SpotApiError::base(format!("{}: missing items", op.as_str())))?;
            for entry in items {
                if let Some(payload) = entry.pointer("/entity/data") {
                    if !payload.is_null() {
                        if let Ok(parsed) = serde_json::from_value::<T>(payload.clone()) {
                            out.push(parsed);
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    pub fn list_charts() -> &'static [Chart] {
        builtin_charts()
    }

    pub async fn get_chart(&self, key: &str) -> Result<PlaylistDetails> {
        let c = lookup_chart(key)?;
        self.get_playlist(&c.uri()).await
    }

    pub async fn get_similar_albums(&self, track: &str, limit: usize) -> Result<Vec<Album>> {
        if !(1..=50).contains(&limit) {
            return Err(SpotApiError::invalid("limit must be between 1 and 50"));
        }
        let res = parse_spotify_resource(track, Some(ResourceKind::Track))?;
        let data = self
            .queries
            .query_op(
                Operations::SimilarAlbumsBasedOnThisTrack,
                json!({ "uri": res.uri, "limit": limit }),
            )
            .await?;
        let coll = data
            .get("seoRecommendedTrackAlbum")
            .ok_or_else(|| SpotApiError::base("Spotify returned no similar albums collection"))?;
        parse_connection_items(coll, "similarAlbumsBasedOnThisTrack", true)
    }

    pub async fn get_artist_events(&self, artist: &str) -> Result<Vec<Concert>> {
        let res = parse_spotify_resource(artist, Some(ResourceKind::Artist))?;
        let data = self
            .queries
            .query_op(
                Operations::ArtistConcerts,
                json!({ "artistUri": res.uri, "includeNearby": false }),
            )
            .await?;
        let items = data
            .pointer("/concerts/concerts/items")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned no artist events collection"))?;
        let mut out = Vec::new();
        for row in items {
            let payload = row.get("data").unwrap_or(&Value::Null);
            let tn = payload.get("__typename").and_then(Value::as_str).unwrap_or("");
            if matches!(tn, "NotFound" | "Unavailable") {
                continue;
            }
            if let Ok(c) = Concert::from_value(payload) {
                out.push(c);
            }
        }
        Ok(out)
    }

    pub async fn get_colors(&self, image: &str) -> Result<CoverColors> {
        let image_uri = parse_spotify_image(image)?;
        let data = self
            .queries
            .query_op(
                Operations::FetchExtractedColors,
                json!({ "imageUris": [image_uri] }),
            )
            .await?;
        CoverColors::from_value(&data)
    }

    pub async fn get_transcript(&self, episode: &str) -> Result<Transcript> {
        if !self.queries.session().is_authenticated_user() {
            return Err(SpotApiError::LoginExpired {
                message: "Transcripts require an authenticated Spotify session (sp_dc cookie)"
                    .into(),
                status_code: Some(401),
            });
        }
        Transcripts::new(self.queries.session().clone())
            .get(episode)
            .await
    }

    pub async fn fetch_many(
        &self,
        values: &[String],
        kind: Option<ResourceKind>,
        concurrency: usize,
    ) -> Result<Vec<BatchItem<SpotifyItem>>> {
        let this = self.clone();
        run_fetch_many(values, concurrency, move |val| {
            let cat = this.clone();
            async move { cat.get(&val, kind).await }
        })
        .await
    }
}
