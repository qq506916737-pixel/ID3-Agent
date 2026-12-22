//! Authenticated Spotify notification center reads and explicit acknowledgement.

use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::extras::NotificationPage;
use crate::protocol::routes::{NOTIFICATIONS, NOTIFICATIONS_SEEN, NOTIFICATIONS_UNREAD};
use crate::session::AuthSession;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct Notifications {
    client: AsyncClient,
}

impl Notifications {
    pub fn new(session: Arc<AuthSession>) -> Self {
        Self {
            client: AsyncClient::from_session(session),
        }
    }

    pub async fn has_unread(&self) -> Result<bool> {
        let mut opts = RequestOptions::new();
        opts.query.push(("postFix".into(), "a".into()));
        let resp = self.client.get(NOTIFICATIONS_UNREAD, true, opts).await?;
        resp.json
            .as_ref()
            .and_then(|j| j.get("userHasUnreadNotification"))
            .and_then(Value::as_bool)
            .ok_or_else(|| SpotApiError::base("Spotify returned no unread notification state"))
    }

    pub async fn mark_seen(&self, cursor: &str) -> Result<()> {
        if cursor.trim().is_empty() {
            return Err(SpotApiError::invalid("Notification cursor is required"));
        }
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.json = Some(json!({ "cursor": cursor }));
        self.client.post(NOTIFICATIONS_SEEN, true, opts).await?;
        Ok(())
    }

    pub async fn get(
        &self,
        limit: usize,
        cursor: Option<&str>,
        locale: &str,
    ) -> Result<NotificationPage> {
        if !(1..=100).contains(&limit) {
            return Err(SpotApiError::invalid("limit must be between 1 and 100"));
        }
        let mut opts = RequestOptions::new();
        opts.query.push(("limit".into(), limit.to_string()));
        opts.query.push(("locale".into(), locale.to_string()));
        if let Some(c) = cursor {
            opts.query.push(("cursor".into(), c.to_string()));
        }
        let resp = self.client.get(NOTIFICATIONS, true, opts).await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify returned no notifications JSON"))?;
        NotificationPage::from_value(&body)
    }
}
