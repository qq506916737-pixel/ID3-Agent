//! Authenticated Spotify color-lyrics client (`LyricsClient`).

use crate::client::AsyncClient;
use crate::connect::ConnectEndpoints;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::lyrics::Lyrics;
use crate::protocol::routes::{lyrics_image_url, lyrics_url};
use crate::resources::{parse_spotify_resource, ResourceKind};
use crate::session::AuthSession;
use std::sync::Arc;
use tokio::sync::Mutex;
use url::Url;

/// Fetch synced or unsynced track lyrics using an authenticated Spotify session (`sp_dc`).
pub struct LyricsClient {
    session: Arc<AuthSession>,
    client: AsyncClient,
    endpoints: Mutex<Option<ConnectEndpoints>>,
}

impl LyricsClient {
    pub fn new(session: Arc<AuthSession>) -> Self {
        let client = AsyncClient::from_session(session.clone());
        Self {
            session,
            client,
            endpoints: Mutex::new(None),
        }
    }

    pub async fn get(&self, track: &str, image_url: Option<&str>) -> Result<Lyrics> {
        let res = parse_spotify_resource(track, Some(ResourceKind::Track))?;
        if let Some(img) = image_url {
            let parsed = Url::parse(img)
                .map_err(|_| SpotApiError::invalid("image_url must be an HTTPS image URL"))?;
            if parsed.scheme() != "https" {
                return Err(SpotApiError::invalid("image_url must be an HTTPS image URL"));
            }
        }

        let spclient = {
            let mut ep = self.endpoints.lock().await;
            if ep.is_none() {
                *ep = Some(ConnectEndpoints::resolve(&self.session).await?);
            }
            ep.as_ref().unwrap().spclient.clone()
        };

        let url = match image_url {
            Some(img) => lyrics_image_url(&spclient, &res.id, img),
            None => lyrics_url(&spclient, &res.id),
        };
        let mut opts = RequestOptions::new();
        opts.headers.push(("accept".into(), "application/json".into()));
        opts.query = vec![
            ("format".into(), "json".into()),
            ("vocalRemoval".into(), "false".into()),
            ("market".into(), "from_token".into()),
        ];

        let resp = self.client.get(&url, true, opts).await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify returned no lyrics JSON"))?;
        Lyrics::from_value(&body)
    }
}
