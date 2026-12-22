//! Public embed metadata reads (`/embed/{kind}/{id}`) without Pathfinder authentication.

use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::embeds::Embed;
use crate::protocol::routes::embed_url;
use crate::resources::{parse_spotify_resource, ResourceKind};

/// Fetch sparse public embed metadata (title, artists, duration, cover URLs, preview URL)
/// directly from `https://open.spotify.com/embed/{kind}/{id}` without login or Pathfinder.
pub async fn get_embed(
    value: &str,
    kind: Option<ResourceKind>,
    proxy: Option<&str>,
) -> Result<Embed> {
    let client = AsyncClient::new(proxy)?;
    get_embed_with_client(&client, value, kind, None).await
}

/// Same as `get_embed` using an existing `AsyncClient` (and optional base URL override for tests).
pub async fn get_embed_with_client(
    client: &AsyncClient,
    value: &str,
    kind: Option<ResourceKind>,
    base_url_override: Option<&str>,
) -> Result<Embed> {
    let resource = parse_spotify_resource(value, kind)?;
    if !resource.kind.supports_public_embed() {
        return Err(SpotApiError::invalid(
            "This resource has no supported public embed",
        ));
    }
    let url = match base_url_override {
        Some(base) => format!(
            "{}/embed/{}/{}",
            base.trim_end_matches('/'),
            resource.kind.as_str(),
            resource.id
        ),
        None => embed_url(resource.kind.as_str(), &resource.id),
    };
    let mut opts = RequestOptions::new();
    opts.headers.push(("accept".into(), "text/html".into()));
    let resp = client.get(&url, false, opts).await?;
    Embed::from_html(&resp.text, resource)
}
