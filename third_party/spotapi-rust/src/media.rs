//! Bounded unauthenticated media downloader for Spotify CDN artwork, preview clips, and Canvas assets.

use crate::errors::{Result, SpotApiError};
use crate::http::{HttpClient, HttpClientConfig};
use crate::models::discovery::Canvas;
use crate::models::embeds::Embed;
use std::path::{Path, PathBuf};
use url::Url;

const DEFAULT_MAX_BYTES: usize = 32 * 1024 * 1024;
const ALLOWED_MEDIA_DOMAINS: &[&str] = &["scdn.co", "spotifycdn.com", "spotifycdn.net"];

pub fn validate_media_url(url: &str) -> Result<()> {
    let parsed = Url::parse(url)
        .map_err(|_| SpotApiError::invalid("Use an HTTPS Spotify media CDN URL"))?;
    let host = parsed
        .host_str()
        .unwrap_or("")
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let domain_ok = ALLOWED_MEDIA_DOMAINS
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")));
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || !domain_ok
    {
        return Err(SpotApiError::invalid("Use an HTTPS Spotify media CDN URL"));
    }
    Ok(())
}

/// Safe media downloader enforcing Spotify CDN host allow-list, no redirects, and max byte cap.
pub struct Media {
    pub max_bytes: usize,
    http: HttpClient,
}

impl Media {
    pub fn new(max_bytes: usize, proxy: Option<&str>) -> Result<Self> {
        if max_bytes == 0 {
            return Err(SpotApiError::invalid("max_bytes must be positive"));
        }
        let http = HttpClient::new(HttpClientConfig {
            proxy: proxy.map(ToString::to_string),
            ..HttpClientConfig::default()
        })?;
        Ok(Self { max_bytes, http })
    }

    pub fn default_client() -> Result<Self> {
        Self::new(DEFAULT_MAX_BYTES, None)
    }

    pub async fn download_bytes(&self, url: &str, expected_mime_prefix: &str) -> Result<(Vec<u8>, String)> {
        validate_media_url(url)?;
        self.http
            .download_bounded(url, expected_mime_prefix, self.max_bytes)
            .await
    }

    async fn download_to_file(
        &self,
        url: &str,
        destination: &Path,
        expected_mime_prefix: &str,
    ) -> Result<PathBuf> {
        if destination.exists() {
            return Err(SpotApiError::invalid(format!(
                "Destination already exists and will not be overwritten: {}",
                destination.display()
            )));
        }
        let (bytes, _) = self.download_bytes(url, expected_mime_prefix).await?;
        let parent = destination
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        tokio::fs::create_dir_all(parent).await?;
        let tmp = parent.join(format!(".spotapi-media-{}.tmp", uuid::Uuid::new_v4()));
        tokio::fs::write(&tmp, &bytes).await?;
        if let Err(err) = tokio::fs::rename(&tmp, destination).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(SpotApiError::Io(err));
        }
        Ok(destination.to_path_buf())
    }

    pub async fn download_cover(&self, source: &Embed, destination: impl AsRef<Path>) -> Result<PathBuf> {
        let url = source
            .image_urls
            .first()
            .ok_or_else(|| SpotApiError::base("This resource has no cover image"))?;
        self.download_to_file(url, destination.as_ref(), "image/").await
    }

    pub async fn download_preview(&self, source: &Embed, destination: impl AsRef<Path>) -> Result<PathBuf> {
        let url = source
            .preview_url
            .as_deref()
            .ok_or_else(|| SpotApiError::base("This resource has no published audio preview"))?;
        self.download_to_file(url, destination.as_ref(), "audio/").await
    }

    pub async fn download_canvas(&self, source: &Canvas, destination: impl AsRef<Path>) -> Result<PathBuf> {
        self.download_to_file(&source.url, destination.as_ref(), "video/")
            .await
    }
}
