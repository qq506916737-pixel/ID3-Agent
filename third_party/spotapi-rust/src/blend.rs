//! Authenticated Spotify Blend invitation creation and acceptance.

use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::extras::BlendInvitation;
use crate::protocol::routes::{blend_join_url, BLEND_CREATE};
use crate::resources::{parse_spotify_resource, ResourceKind, SpotifyResource};
use crate::session::AuthSession;
use serde_json::Value;
use std::sync::Arc;

pub struct Blends {
    client: AsyncClient,
}

impl Blends {
    pub fn new(session: Arc<AuthSession>) -> Self {
        Self {
            client: AsyncClient::from_session(session),
        }
    }

    pub async fn create(&self) -> Result<BlendInvitation> {
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.query.push(("market".into(), "from_token".into()));
        let resp = self.client.post(BLEND_CREATE, true, opts).await?;
        let invite = resp
            .json
            .as_ref()
            .and_then(|j| j.get("invite"))
            .and_then(Value::as_str)
            .ok_or_else(|| SpotApiError::base("Spotify returned no Blend invitation"))?;
        BlendInvitation::parse(invite)
    }

    pub async fn join(&self, invitation: &str) -> Result<SpotifyResource> {
        let invite = BlendInvitation::parse(invitation)?;
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.query.push(("market".into(), "from_token".into()));
        let resp = self
            .client
            .put(&blend_join_url(&invite.id), true, opts)
            .await?;
        let uri = resp
            .json
            .as_ref()
            .and_then(|j| j.get("playlist_uri"))
            .and_then(Value::as_str)
            .ok_or_else(|| SpotApiError::base("Spotify returned no Blend playlist"))?;
        parse_spotify_resource(uri, Some(ResourceKind::Playlist))
    }
}
