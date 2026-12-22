//! Authenticated library, saved resources, artist follows, and liked tracks.

use crate::errors::{Result, SpotApiError};
use crate::models::library::{LibraryPage, SavedTrack};
use crate::operations::Operations;
use crate::query::QueryClient;
use crate::resources::{parse_spotify_resource, ResourceKind};
use crate::session::AuthSession;
use serde_json::{json, Value};
use std::sync::Arc;

fn normalize_library_uris(values: &[String], force_kind: Option<ResourceKind>) -> Result<Vec<String>> {
    let mut uris = Vec::with_capacity(values.len());
    for v in values {
        let kind = force_kind.or_else(|| {
            (!v.contains(':') && !v.contains('/')).then_some(ResourceKind::Track)
        });
        let res = parse_spotify_resource(v, kind)?;
        if !matches!(
            res.kind,
            ResourceKind::Track
                | ResourceKind::Album
                | ResourceKind::Artist
                | ResourceKind::Show
                | ResourceKind::Episode
                | ResourceKind::Audiobook
                | ResourceKind::Playlist
        ) {
            return Err(SpotApiError::invalid(
                "This resource cannot be saved to the library",
            ));
        }
        uris.push(res.uri);
    }
    Ok(uris)
}

async fn check_contains(queries: &QueryClient, uris: &[String]) -> Result<Vec<bool>> {
    let mut flags = Vec::with_capacity(uris.len());
    for chunk in uris.chunks(50) {
        let data = queries
            .query_op(Operations::AreEntitiesInLibrary, json!({ "uris": chunk }))
            .await?;
        let found = data
            .get("lookup")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned incomplete library lookup"))?;
        if found.len() != chunk.len() {
            return Err(SpotApiError::base("Spotify returned incomplete library lookup"));
        }
        for item in found {
            let saved = item
                .pointer("/data/saved")
                .and_then(Value::as_bool)
                .ok_or_else(|| SpotApiError::base("Invalid saved-item flag"))?;
            flags.push(saved);
        }
    }
    Ok(flags)
}

async fn mutate_library(queries: &QueryClient, op: Operations, uris: &[String]) -> Result<()> {
    let (key, expected_typename) = if op == Operations::AddToLibrary {
        ("addLibraryItems", "AddLibraryItemsResponse")
    } else {
        ("removeLibraryItems", "RemoveLibraryItemsResponse")
    };
    for chunk in uris.chunks(50) {
        let mut vars = serde_json::Map::new();
        vars.insert("libraryItemUris".into(), json!(chunk));
        if op == Operations::AddToLibrary {
            vars.insert("interactionId".into(), json!(uuid::Uuid::new_v4().to_string()));
        }
        let data = queries
            .pathfinder_query(Value::Object(vars), op.as_str(), Some(1))
            .await?;
        if data
            .get(key)
            .and_then(|o| o.get("__typename"))
            .and_then(Value::as_str)
            != Some(expected_typename)
        {
            return Err(SpotApiError::base(
                "Spotify did not confirm library change",
            ));
        }
    }
    Ok(())
}

/// Authenticated Liked Tracks manager.
pub struct LikedTracks {
    queries: QueryClient,
}

impl LikedTracks {
    pub fn new(session: Arc<AuthSession>) -> Self {
        Self {
            queries: QueryClient::new(session),
        }
    }

    pub async fn contains(&self, tracks: &[String]) -> Result<Vec<bool>> {
        let uris = normalize_library_uris(tracks, Some(ResourceKind::Track))?;
        check_contains(&self.queries, &uris).await
    }

    pub async fn add(&self, tracks: &[String]) -> Result<()> {
        let uris = normalize_library_uris(tracks, Some(ResourceKind::Track))?;
        mutate_library(&self.queries, Operations::AddToLibrary, &uris).await
    }

    pub async fn remove(&self, tracks: &[String]) -> Result<()> {
        let uris = normalize_library_uris(tracks, Some(ResourceKind::Track))?;
        mutate_library(&self.queries, Operations::RemoveFromLibrary, &uris).await
    }

    pub async fn get(&self, limit: usize, offset: usize) -> Result<Vec<SavedTrack>> {
        if !(1..=100).contains(&limit) {
            return Err(SpotApiError::invalid("limit must be between 1 and 100"));
        }
        let data = self
            .queries
            .query_op(
                Operations::FetchLibraryTracks,
                json!({ "limit": limit, "offset": offset }),
            )
            .await?;
        let items = data
            .pointer("/me/library/tracks/items")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned no saved tracks"))?;
        Ok(items.iter().map(SavedTrack::from_value).collect())
    }
}

/// Authenticated full Library manager (playlists, albums, artists, pins, follows).
pub struct Library {
    queries: QueryClient,
}

impl Library {
    pub fn new(session: Arc<AuthSession>) -> Self {
        Self {
            queries: QueryClient::new(session),
        }
    }

    pub async fn contains(&self, items: &[String]) -> Result<Vec<bool>> {
        let uris = normalize_library_uris(items, None)?;
        check_contains(&self.queries, &uris).await
    }

    pub async fn add(&self, items: &[String]) -> Result<()> {
        let uris = normalize_library_uris(items, None)?;
        mutate_library(&self.queries, Operations::AddToLibrary, &uris).await
    }

    pub async fn remove(&self, items: &[String]) -> Result<()> {
        let uris = normalize_library_uris(items, None)?;
        mutate_library(&self.queries, Operations::RemoveFromLibrary, &uris).await
    }

    pub async fn is_following_artists(&self, artists: &[String]) -> Result<Vec<bool>> {
        let uris = normalize_library_uris(artists, Some(ResourceKind::Artist))?;
        check_contains(&self.queries, &uris).await
    }

    pub async fn follow_artists(&self, artists: &[String]) -> Result<()> {
        let uris = normalize_library_uris(artists, Some(ResourceKind::Artist))?;
        mutate_library(&self.queries, Operations::AddToLibrary, &uris).await
    }

    pub async fn unfollow_artists(&self, artists: &[String]) -> Result<()> {
        let uris = normalize_library_uris(artists, Some(ResourceKind::Artist))?;
        mutate_library(&self.queries, Operations::RemoveFromLibrary, &uris).await
    }

    pub async fn get(
        &self,
        limit: usize,
        offset: usize,
        filters: &[String],
        order: Option<&str>,
        query: &str,
        folder_uri: Option<&str>,
    ) -> Result<LibraryPage> {
        if !(1..=100).contains(&limit) {
            return Err(SpotApiError::invalid("limit must be between 1 and 100"));
        }
        let vars = json!({
            "limit": limit,
            "offset": offset,
            "filters": filters,
            "order": order,
            "textFilter": query,
            "features": [],
            "folderUri": folder_uri,
            "flatten": false,
            "expandedFolders": [],
            "includeFoldersWhenFlattening": true
        });
        let data = self.queries.query_op(Operations::LibraryV3, vars).await?;
        let page = data
            .pointer("/me/libraryV3")
            .ok_or_else(|| SpotApiError::base("Spotify rejected libraryV3 query"))?;
        LibraryPage::from_value(page)
    }

    pub async fn pin(&self, value: &str) -> Result<()> {
        self.mutate_pin(Operations::PinLibraryItem, value).await
    }

    pub async fn unpin(&self, value: &str) -> Result<()> {
        self.mutate_pin(Operations::UnpinLibraryItem, value).await
    }

    async fn mutate_pin(&self, op: Operations, value: &str) -> Result<()> {
        let kind = (!value.contains(':') && !value.contains('/')).then_some(ResourceKind::Playlist);
        let res = parse_spotify_resource(value, kind)?;
        let data = self
            .queries
            .pathfinder_query(json!({ "pinnableItemUri": res.uri }), op.as_str(), Some(1))
            .await?;
        let key = if op == Operations::PinLibraryItem {
            "pinItemInLibrary"
        } else {
            "unpinItemInLibrary"
        };
        if data
            .get(key)
            .and_then(|o| o.get("pinResult"))
            .and_then(Value::as_str)
            != Some("SUCCESSFUL")
        {
            return Err(SpotApiError::base("Spotify did not confirm pin change"));
        }
        Ok(())
    }
}
