//! Authenticated playlist & rootlist folder management (`PlaylistHandler` & `UserPlaylist`).

use crate::catalogue::Catalogue;
use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::catalogue::{PlaylistDetails, PlaylistEntry};
use crate::models::discovery::RecommendedTrack;
use crate::operations::Operations;
use crate::protocol::routes::{
    playlist_changes_url, playlist_register_image_url, playlist_url, rootlist_url, PLAYLIST_BASE,
    PLAYLIST_UPLOAD,
};
use crate::query::QueryClient;
use crate::resources::{parse_spotify_resource, ResourceKind};
use crate::session::AuthSession;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

fn now_ms_str() -> String {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().to_string())
        .unwrap_or_else(|_| "0".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveType {
    TopOfPlaylist,
    BottomOfPlaylist,
}

impl MoveType {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TopOfPlaylist => "TOP_OF_PLAYLIST",
            Self::BottomOfPlaylist => "BOTTOM_OF_PLAYLIST",
        }
    }
}

/// Manages playlist creation, metadata edits, cover uploads, and library rootlist changes.
pub struct PlaylistHandler {
    session: Arc<AuthSession>,
    client: AsyncClient,
    qc: QueryClient,
    username: Mutex<Option<String>>,
}

impl PlaylistHandler {
    pub fn new(session: Arc<AuthSession>) -> Self {
        let client = AsyncClient::from_session(session.clone());
        let qc = QueryClient::new(session.clone());
        Self {
            session,
            client,
            qc,
            username: Mutex::new(None),
        }
    }

    async fn post_json(&self, url: &str, payload: Value) -> Result<Value> {
        let mut opts = RequestOptions::new();
        opts.json = Some(payload);
        opts.max_attempts = Some(1);
        opts.headers.push(("accept".into(), "application/json".into()));
        opts.headers.push((
            "content-type".into(),
            "application/json;charset=UTF-8".into(),
        ));
        let resp = self.client.post(url, true, opts).await?;
        resp.json
            .ok_or_else(|| SpotApiError::playlist("Playlist endpoint returned empty response"))
    }

    async fn username(&self) -> Result<String> {
        let mut guard = self.username.lock().await;
        if let Some(u) = guard.as_ref() {
            return Ok(u.clone());
        }
        let attrs = self.qc.get_profile_attributes().await?;
        *guard = Some(attrs.username.clone());
        Ok(attrs.username)
    }

    async fn push_rootlist_changes(&self, ops: Vec<Value>) -> Result<()> {
        let user = self.username().await?;
        let payload = json!({
            "deltas": [{
                "ops": ops,
                "info": { "source": { "client": "WEBPLAYER" } }
            }]
        });
        let body = self.post_json(&rootlist_url(&user), payload).await?;
        if body.get("revision").is_none() {
            return Err(SpotApiError::playlist("Rootlist mutation returned no revision"));
        }
        Ok(())
    }

    pub async fn create_playlist(&self, name: &str) -> Result<UserPlaylist> {
        let body = self
            .post_json(
                PLAYLIST_BASE,
                json!({
                    "ops": [{
                        "kind": "UPDATE_LIST_ATTRIBUTES",
                        "updateListAttributes": {
                            "newAttributes": { "values": { "name": name } }
                        }
                    }]
                }),
            )
            .await?;
        let uri = body
            .get("uri")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::playlist("Playlist creation returned no URI"))?
            .to_string();

        self.push_rootlist_changes(vec![json!({
            "kind": "ADD",
            "add": {
                "items": [{ "uri": uri, "attributes": { "timestamp": now_ms_str() } }],
                "addFirst": true
            }
        })])
        .await?;

        UserPlaylist::new(self.session.clone(), &uri)
    }

    pub async fn create_folder(&self, name: &str) -> Result<String> {
        let folder_hash: String = uuid::Uuid::new_v4()
            .simple()
            .to_string()
            .chars()
            .take(16)
            .collect();
        let encoded_title: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
        let ts = now_ms_str();
        self.push_rootlist_changes(vec![json!({
            "kind": "ADD",
            "add": {
                "items": [
                    { "uri": format!("spotify:start-group:{folder_hash}:{encoded_title}"), "attributes": { "timestamp": ts } },
                    { "uri": format!("spotify:end-group:{folder_hash}"), "attributes": { "timestamp": ts } }
                ],
                "addFirst": true
            }
        })])
        .await?;
        Ok(folder_hash)
    }

    pub async fn move_items_to_folder(&self, folder_hash: &str, item_uris: &[String]) -> Result<()> {
        if item_uris.is_empty() {
            return Ok(());
        }
        let items: Vec<Value> = item_uris
            .iter()
            .map(|u| json!({ "uri": u, "attributes": {} }))
            .collect();
        self.push_rootlist_changes(vec![json!({
            "kind": "MOV",
            "mov": {
                "items": items,
                "addAfterItem": { "uri": format!("spotify:start-group:{folder_hash}"), "attributes": {} }
            }
        })])
        .await
    }

    pub async fn remove_items(&self, item_uris: &[String]) -> Result<()> {
        if item_uris.is_empty() {
            return Ok(());
        }
        let items: Vec<Value> = item_uris.iter().map(|u| json!({ "uri": u })).collect();
        self.push_rootlist_changes(vec![json!({
            "kind": "REM",
            "rem": { "items": items, "itemsAsKey": true }
        })])
        .await
    }

    pub async fn edit_playlist(
        &self,
        playlist: &str,
        name: Option<&str>,
        description: Option<&str>,
    ) -> Result<()> {
        if let Some(n) = name {
            if n.trim().is_empty() {
                return Err(SpotApiError::invalid("Playlist name cannot be empty"));
            }
        }
        if name.is_none() && description.is_none() {
            return Ok(());
        }
        let mut values = serde_json::Map::new();
        values.insert("formatAttributes".into(), json!([]));
        values.insert("pictureSize".into(), json!([]));
        let mut cleared: Vec<&str> = Vec::new();
        if let Some(n) = name {
            values.insert("name".into(), json!(n));
        }
        if let Some(d) = description {
            if d.is_empty() {
                cleared.push("LIST_DESCRIPTION");
            } else {
                values.insert("description".into(), json!(d));
            }
        }
        self.set_playlist_attributes(playlist, Value::Object(values), &cleared)
            .await
    }

    async fn set_playlist_attributes(
        &self,
        playlist: &str,
        values: Value,
        cleared: &[&str],
    ) -> Result<()> {
        let res = parse_spotify_resource(playlist, Some(ResourceKind::Playlist))?;
        let payload = json!({
            "deltas": [{
                "ops": [{
                    "kind": "UPDATE_LIST_ATTRIBUTES",
                    "updateListAttributes": {
                        "newAttributes": { "values": values, "noValue": cleared }
                    }
                }],
                "info": { "source": { "client": "WEBPLAYER" } }
            }],
            "wantSyncResult": true
        });
        let body = self.post_json(&playlist_changes_url(&res.id), payload).await?;
        if body.get("revision").is_none() {
            return Err(SpotApiError::playlist("Playlist edit returned no revision"));
        }
        Ok(())
    }

    pub async fn set_playlist_cover(&self, playlist: &str, jpeg: Option<&[u8]>) -> Result<()> {
        let res = parse_spotify_resource(playlist, Some(ResourceKind::Playlist))?;
        let Some(bytes) = jpeg else {
            return self
                .set_playlist_attributes(
                    &res.uri,
                    json!({ "formatAttributes": [], "pictureSize": [] }),
                    &["LIST_PICTURE"],
                )
                .await;
        };
        if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            return Err(SpotApiError::invalid("Provide valid JPEG image bytes"));
        }
        let mut opts = RequestOptions::new();
        opts.body = Some(bytes.to_vec());
        opts.max_attempts = Some(1);
        opts.headers
            .push(("content-type".into(), "image/jpeg".into()));
        let upload = self.client.post(PLAYLIST_UPLOAD, true, opts).await?;
        let token = upload
            .json
            .as_ref()
            .and_then(|j| j.get("uploadToken"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::playlist("No playlist cover uploadToken returned"))?;

        let reg = self
            .post_json(
                &playlist_register_image_url(&res.id),
                json!({ "uploadToken": token }),
            )
            .await?;
        let picture = reg
            .get("picture")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SpotApiError::playlist("No registered playlist picture returned"))?;

        self.set_playlist_attributes(
            &res.uri,
            json!({ "formatAttributes": [], "pictureSize": [], "picture": picture }),
            &[],
        )
        .await
    }

    pub async fn set_playlist_published(&self, playlist: &str, published: bool) -> Result<()> {
        let res = parse_spotify_resource(playlist, Some(ResourceKind::Playlist))?;
        self.push_rootlist_changes(vec![json!({
            "kind": "UPDATE_ITEM_ATTRIBUTES",
            "updateItemAttributes": {
                "item": { "uri": res.uri },
                "newAttributes": {
                    "values": {
                        "public": published,
                        "formatAttributes": [],
                        "availableSignals": []
                    },
                    "noValue": []
                }
            }
        })])
        .await
    }

    pub async fn get_playlist_metadata(&self, playlist: &str) -> Result<PlaylistDetails> {
        let res = parse_spotify_resource(playlist, Some(ResourceKind::Playlist))?;
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.headers.push(("accept".into(), "application/json".into()));
        let resp = self.client.get(&playlist_url(&res.id), true, opts).await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::playlist("Spotify returned no playlist metadata"))?;
        let attrs = body
            .get("attributes")
            .ok_or_else(|| SpotApiError::playlist("Playlist metadata missing attributes"))?;
        let name = attrs
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| SpotApiError::playlist("Playlist metadata missing name"))?;

        let synthesized = json!({
            "uri": res.uri,
            "name": name,
            "description": attrs.get("description").and_then(Value::as_str).unwrap_or(""),
            "revisionId": body.get("revision"),
            "content": { "totalCount": body.get("length") },
            "ownerV2": { "data": { "username": body.get("ownerUsername") } }
        });
        serde_json::from_value(synthesized).map_err(SpotApiError::from)
    }
}

/// Read/write wrapper for a specific user Spotify playlist.
pub struct UserPlaylist {
    session: Arc<AuthSession>,
    handler: PlaylistHandler,
    pub playlist_uri: String,
}

impl UserPlaylist {
    pub fn new(session: Arc<AuthSession>, playlist_id: &str) -> Result<Self> {
        let res = parse_spotify_resource(playlist_id, Some(ResourceKind::Playlist))?;
        let handler = PlaylistHandler::new(session.clone());
        Ok(Self {
            session,
            handler,
            playlist_uri: res.uri,
        })
    }

    pub async fn get(&self, fresh: bool) -> Result<PlaylistDetails> {
        if fresh {
            self.handler.get_playlist_metadata(&self.playlist_uri).await
        } else {
            Catalogue::from_session(self.session.clone())
                .get_playlist(&self.playlist_uri)
                .await
        }
    }

    pub async fn items(&self, limit: usize, max_pages: usize) -> Result<Vec<PlaylistEntry>> {
        Catalogue::from_session(self.session.clone())
            .get_playlist_items(&self.playlist_uri, limit, max_pages)
            .await
    }

    pub async fn recommendations(&self, limit: usize) -> Result<Vec<RecommendedTrack>> {
        Catalogue::from_session(self.session.clone())
            .get_playlist_recommendations(&self.playlist_uri, limit, &[])
            .await
    }

    pub async fn edit(&self, name: Option<&str>, description: Option<&str>) -> Result<()> {
        self.handler
            .edit_playlist(&self.playlist_uri, name, description)
            .await
    }

    pub async fn set_cover(&self, jpeg: Option<&[u8]>) -> Result<()> {
        self.handler.set_playlist_cover(&self.playlist_uri, jpeg).await
    }

    pub async fn set_published(&self, published: bool) -> Result<()> {
        self.handler
            .set_playlist_published(&self.playlist_uri, published)
            .await
    }

    pub async fn add_tracks(&self, tracks: &[String], move_type: MoveType) -> Result<()> {
        if tracks.is_empty() {
            return Ok(());
        }
        let mut uris = Vec::with_capacity(tracks.len());
        for t in tracks {
            uris.push(parse_spotify_resource(t, Some(ResourceKind::Track))?.uri);
        }
        let data = self
            .handler
            .qc
            .pathfinder_query(
                json!({
                    "playlistItemUris": uris,
                    "playlistUri": self.playlist_uri,
                    "newPosition": { "moveType": move_type.as_str(), "fromUid": Value::Null }
                }),
                Operations::AddToPlaylist.as_str(),
                Some(1),
            )
            .await?;
        if data.pointer("/addItemsToPlaylist/__typename").and_then(Value::as_str)
            != Some("AddItemsToPlaylistPayload")
        {
            return Err(SpotApiError::playlist("Spotify rejected playlist addition"));
        }
        Ok(())
    }

    pub async fn remove_occurrences(&self, uids: &[String]) -> Result<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let data = self
            .handler
            .qc
            .pathfinder_query(
                json!({ "uids": uids, "playlistUri": self.playlist_uri }),
                Operations::RemoveFromPlaylist.as_str(),
                Some(1),
            )
            .await?;
        if data
            .pointer("/removeItemsFromPlaylist/__typename")
            .and_then(Value::as_str)
            != Some("RemoveItemsFromPlaylistPayload")
        {
            return Err(SpotApiError::playlist("Spotify rejected playlist removal"));
        }
        Ok(())
    }

    pub async fn move_occurrences(
        &self,
        uids: &[String],
        before_uid: Option<&str>,
        after_uid: Option<&str>,
    ) -> Result<()> {
        if before_uid.is_some() && after_uid.is_some() {
            return Err(SpotApiError::invalid("Specify either before_uid or after_uid"));
        }
        if uids.is_empty() {
            return Ok(());
        }
        let (move_type, anchor) = if let Some(b) = before_uid {
            ("BEFORE_UID", Some(b))
        } else if let Some(a) = after_uid {
            ("AFTER_UID", Some(a))
        } else {
            ("BOTTOM_OF_PLAYLIST", None)
        };
        let data = self
            .handler
            .qc
            .pathfinder_query(
                json!({
                    "uids": uids,
                    "playlistUri": self.playlist_uri,
                    "newPosition": { "moveType": move_type, "fromUid": anchor }
                }),
                Operations::MoveItemsInPlaylist.as_str(),
                Some(1),
            )
            .await?;
        if data
            .pointer("/moveItemsInPlaylist/__typename")
            .and_then(Value::as_str)
            != Some("MoveItemsInPlaylistPayload")
        {
            return Err(SpotApiError::playlist("Spotify rejected playlist move"));
        }
        Ok(())
    }

    pub async fn delete(&self) -> Result<()> {
        self.handler
            .remove_items(std::slice::from_ref(&self.playlist_uri))
            .await
    }
}
