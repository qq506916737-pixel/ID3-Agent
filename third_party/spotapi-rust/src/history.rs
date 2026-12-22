//! Authenticated listening recents (`ListeningHistory`).

use crate::errors::{Result, SpotApiError};
use crate::models::extras::RecentItem;
use crate::operations::Operations;
use crate::query::QueryClient;
use crate::session::AuthSession;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct ListeningHistory {
    queries: QueryClient,
}

impl ListeningHistory {
    pub fn new(session: Arc<AuthSession>) -> Self {
        Self {
            queries: QueryClient::new(session),
        }
    }

    pub async fn get(&self, limit: usize, offset: usize) -> Result<Vec<RecentItem>> {
        if !(1..=100).contains(&limit) {
            return Err(SpotApiError::invalid("limit must be between 1 and 100"));
        }
        let data = self
            .queries
            .query_op(
                Operations::Recents,
                json!({
                    "uris": ["spotify:list:recents:page"],
                    "limit": limit,
                    "offset": offset
                }),
            )
            .await?;
        let items = data
            .pointer("/lists/0/items/items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(items.iter().filter_map(RecentItem::from_value).collect())
    }
}
