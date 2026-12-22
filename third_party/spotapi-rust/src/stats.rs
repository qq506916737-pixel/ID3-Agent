//! Authenticated personal affinity rankings (`ListeningStats`).

use crate::errors::{Result, SpotApiError};
use crate::models::catalogue::{track_from_value, Artist, Track};
use crate::models::extras::{TimeRange, TopContent};
use crate::operations::Operations;
use crate::query::QueryClient;
use crate::session::AuthSession;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct ListeningStats {
    queries: QueryClient,
}

impl ListeningStats {
    pub fn new(session: Arc<AuthSession>) -> Self {
        Self {
            queries: QueryClient::new(session),
        }
    }

    pub async fn get(
        &self,
        time_range: TimeRange,
        limit: usize,
        offset: usize,
        include_artists: bool,
        include_tracks: bool,
    ) -> Result<TopContent> {
        if !(1..=50).contains(&limit) {
            return Err(SpotApiError::invalid("limit must be between 1 and 50"));
        }
        if !include_artists && !include_tracks {
            return Err(SpotApiError::invalid("Request artists, tracks, or both"));
        }
        let affinity = json!({
            "offset": offset,
            "limit": limit,
            "sortBy": "AFFINITY",
            "timeRange": time_range.graphql_value()
        });
        let data = self
            .queries
            .query_op(
                Operations::UserTopContent,
                json!({
                    "includeTopArtists": include_artists,
                    "topArtistsInput": affinity,
                    "includeTopTracks": include_tracks,
                    "topTracksInput": affinity
                }),
            )
            .await?;

        let profile = data
            .pointer("/me/profile")
            .ok_or_else(|| SpotApiError::base("Spotify returned no me.profile top content"))?;

        let artists: Vec<Artist> = profile
            .pointer("/topArtists/items")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| row.get("data"))
                    .filter_map(|d| serde_json::from_value::<Artist>(d.clone()).ok())
                    .collect()
            })
            .unwrap_or_default();

        let tracks: Vec<Track> = profile
            .pointer("/topTracks/items")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|row| row.get("data"))
                    .filter_map(|d| track_from_value(d, None))
                    .collect()
            })
            .unwrap_or_default();

        Ok(TopContent {
            total_artists: profile
                .pointer("/topArtists/totalCount")
                .and_then(Value::as_u64)
                .unwrap_or(artists.len() as u64) as usize,
            total_tracks: profile
                .pointer("/topTracks/totalCount")
                .and_then(Value::as_u64)
                .unwrap_or(tracks.len() as u64) as usize,
            artists,
            tracks,
        })
    }

    pub async fn top_tracks(&self, time_range: TimeRange, limit: usize) -> Result<Vec<Track>> {
        Ok(self.get(time_range, limit, 0, false, true).await?.tracks)
    }

    pub async fn top_artists(&self, time_range: TimeRange, limit: usize) -> Result<Vec<Artist>> {
        Ok(self.get(time_range, limit, 0, true, false).await?.artists)
    }
}
