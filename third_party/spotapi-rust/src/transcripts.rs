//! Authenticated podcast read-along transcripts client (`Transcripts`).

use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::transcripts::Transcript;
use crate::protocol::routes::transcript_url;
use crate::resources::{parse_spotify_resource, ResourceKind};
use crate::session::AuthSession;
use std::sync::Arc;

pub struct Transcripts {
    client: AsyncClient,
}

impl Transcripts {
    pub fn new(session: Arc<AuthSession>) -> Self {
        Self {
            client: AsyncClient::from_session(session),
        }
    }

    pub async fn get(&self, episode: &str) -> Result<Transcript> {
        let res = parse_spotify_resource(episode, Some(ResourceKind::Episode))?;
        let mut opts = RequestOptions::new();
        opts.headers.push(("accept".into(), "application/json".into()));
        opts.query.push(("format".into(), "json".into()));
        let resp = self.client.get(&transcript_url(&res.id), true, opts).await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify returned no transcript JSON"))?;
        Transcript::from_value(&body)
    }
}
