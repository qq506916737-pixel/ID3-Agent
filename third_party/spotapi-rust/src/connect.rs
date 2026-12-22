//! Spotify Connect regional endpoint resolver, device registration, and REST playback commands.

use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::extras::PlayerState;
use crate::protocol::routes::{
    connect_observer_url, connect_route_url, device_register_url, device_state_url, device_url,
    RESOLVE, SPCLIENT,
};
use crate::protocol::user_agent::WEB_PLAYER_MODEL;
use crate::resources::{parse_spotify_resource, ResourceKind};
use crate::session::AuthSession;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::Mutex;
use url::Url;

/// Resolved Spotify Connect regional hosts (`dealer-g2` WebSocket + `spclient` HTTPS).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectEndpoints {
    pub dealer: String,
    pub spclient: String,
    pub playback: String,
}

impl ConnectEndpoints {
    pub async fn resolve(session: &AuthSession) -> Result<Self> {
        let client = AsyncClient::from_session(Arc::new(AuthSession::new_without_disk_cache(
            session.http().clone(),
            session.language(),
            session.endpoints().clone(),
        )?));
        let mut opts = RequestOptions::new();
        opts.query = vec![
            ("type".into(), "dealer-g2".into()),
            ("type".into(), "spclient".into()),
        ];
        let resp = client.get(RESOLVE, false, opts).await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify endpoint resolver returned no JSON"))?;

        let resolve_host = |kind: &str, scheme: &str| -> Result<String> {
            let host = body
                .get(kind)
                .and_then(Value::as_array)
                .and_then(|a| a.first())
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    SpotApiError::base(format!("Spotify endpoint resolver returned no {kind} host"))
                })?;
            let endpoint = format!("{scheme}://{host}");
            let parsed = Url::parse(&endpoint).map_err(|_| {
                SpotApiError::base("Spotify endpoint resolver returned an invalid host")
            })?;
            let valid_host = parsed
                .host_str()
                .is_some_and(|h| h.ends_with(".spotify.com"));
            if !valid_host || parsed.port() != Some(443) {
                return Err(SpotApiError::base(
                    "Spotify endpoint resolver returned an untrusted host",
                ));
            }
            Ok(endpoint)
        };

        Ok(Self {
            dealer: resolve_host("dealer-g2", "wss")?,
            spclient: resolve_host("spclient", "https")?,
            playback: SPCLIENT.to_string(),
        })
    }
}

/// Owned Spotify Connect device registration.
pub struct RegisteredDevice {
    client: AsyncClient,
    pub id: String,
    pub keep_alive_seconds: u64,
    pub supports_observing: bool,
    url: String,
    state_url: String,
    sequence: Mutex<u64>,
}

impl RegisteredDevice {
    pub async fn create(
        session: Arc<AuthSession>,
        connection_id: &str,
        name: &str,
        client_version: &str,
        platform_identifier: &str,
        capabilities: Value,
        endpoint: Option<&str>,
    ) -> Result<Self> {
        if name.trim().is_empty()
            || client_version.trim().is_empty()
            || platform_identifier.trim().is_empty()
        {
            return Err(SpotApiError::invalid(
                "Name, client_version, and platform_identifier are required",
            ));
        }
        let base = endpoint.unwrap_or(SPCLIENT);
        let id = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        );
        let client = AsyncClient::from_session(session);
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.json = Some(json!({
            "device": {
                "brand": "spotify",
                "device_id": id,
                "device_type": "computer",
                "name": name,
                "model": WEB_PLAYER_MODEL,
                "platform_identifier": platform_identifier,
                "correlation_id": uuid::Uuid::new_v4().to_string(),
                "metadata": {},
                "is_group": false,
                "is_public": false,
                "capabilities": capabilities,
                "client_version": client_version
            },
            "connection_id": connection_id,
            "client_version": client_version,
            "outro_endcontent_snooping": false,
            "volume": 65535
        }));
        let resp = client
            .post(&device_register_url(base), true, opts)
            .await?;
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("No device registration response"))?;
        let seq = body
            .get("initial_seq_num")
            .and_then(Value::as_u64)
            .ok_or_else(|| SpotApiError::base("Missing initial_seq_num"))?;

        Ok(Self {
            client,
            url: device_url(base, &id),
            state_url: device_state_url(base, &id),
            id,
            keep_alive_seconds: body
                .get("device_keep_alive_update_seconds")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            supports_observing: body
                .get("supports_observing")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            sequence: Mutex::new(seq),
        })
    }

    pub async fn report(
        &self,
        state_ref: Value,
        sub_state: Value,
        debug_source: &str,
    ) -> Result<()> {
        let mut seq = self.sequence.lock().await;
        *seq += 1;
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.json = Some(json!({
            "seq_num": *seq,
            "state_ref": state_ref,
            "sub_state": sub_state,
            "debug_source": debug_source
        }));
        self.client.put(&self.state_url, true, opts).await?;
        Ok(())
    }

    pub async fn close(&self) -> Result<()> {
        let mut seq = self.sequence.lock().await;
        *seq += 1;
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.json = Some(json!({
            "seq_num": *seq,
            "state_ref": Value::Null,
            "sub_state": {
                "playback_speed": 1,
                "format": "file_urls_external",
                "is_video_on": false
            },
            "debug_source": "deregister"
        }));
        self.client.delete(&self.url, true, &[404], opts).await?;
        Ok(())
    }
}

/// REST Connect controller capable of fetching cluster state and dispatching playback commands.
pub struct Player {
    session: Arc<AuthSession>,
    client: AsyncClient,
    pub controller_id: String,
    pub observer_id: String,
    pub target_device_id: Option<String>,
}

impl Player {
    pub fn new(session: Arc<AuthSession>, target_device_id: Option<String>) -> Self {
        let controller_id = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            &uuid::Uuid::new_v4().simple().to_string()[..8]
        );
        let observer_id = format!("hobs_{}", &controller_id[..32]);
        let client = AsyncClient::from_session(session.clone());
        Self {
            session,
            client,
            controller_id,
            observer_id,
            target_device_id,
        }
    }

    pub async fn fetch_cluster_state(
        &self,
        connection_id: &str,
    ) -> Result<Option<PlayerState>> {
        let ep = ConnectEndpoints::resolve(&self.session).await?;
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.headers
            .push(("x-spotify-connection-id".into(), connection_id.to_string()));
        opts.json = Some(json!({
            "member_type": "CONNECT_STATE",
            "device": {
                "device_info": {
                    "capabilities": {
                        "can_be_player": false,
                        "hidden": true,
                        "needs_full_player_state": true
                    }
                }
            }
        }));
        let resp = self
            .client
            .put(&connect_observer_url(&ep.spclient, &self.observer_id), true, opts)
            .await?;
        let Some(body) = resp.json else {
            return Ok(None);
        };
        let cluster = body.get("cluster").unwrap_or(&body);
        if cluster.get("player_state").is_some() {
            Ok(Some(PlayerState::from_cluster(cluster)))
        } else {
            Ok(None)
        }
    }

    pub async fn send_command(&self, target_device_id: &str, endpoint: &str, args: Value) -> Result<()> {
        if target_device_id.is_empty() || target_device_id.starts_with("hobs_") {
            return Err(SpotApiError::invalid(
                "Use a full playback device ID, not a HOBS observer ID",
            ));
        }
        let ep = ConnectEndpoints::resolve(&self.session).await?;
        let mut cmd = args.as_object().cloned().unwrap_or_default();
        cmd.insert("endpoint".into(), json!(endpoint));
        cmd.insert(
            "logging_params".into(),
            json!({
                "page_instance_ids": [],
                "interaction_ids": [],
                "command_id": uuid::Uuid::new_v4().simple().to_string()
            }),
        );
        let mut opts = RequestOptions::new();
        opts.max_attempts = Some(1);
        opts.json = Some(json!({ "command": Value::Object(cmd) }));
        let url = connect_route_url(
            &ep.spclient,
            "player/command",
            &self.controller_id,
            target_device_id,
        );
        self.client.post(&url, true, opts).await?;
        Ok(())
    }

    pub async fn play(&self, target_device_id: &str, resource_value: &str) -> Result<()> {
        let inferred =
            (!resource_value.contains(':') && !resource_value.contains('/')).then_some(ResourceKind::Track);
        let res = parse_spotify_resource(resource_value, inferred)?;
        self.send_command(
            target_device_id,
            "play",
            json!({
                "context": { "uri": res.uri, "url": format!("context://{}", res.uri), "metadata": {} },
                "play_origin": { "feature_identifier": "spotapi", "referrer_identifier": "spotapi" },
                "options": { "initially_paused": false, "seek_to": 0 }
            }),
        )
        .await
    }

    pub async fn pause(&self, target_device_id: &str) -> Result<()> {
        self.send_command(target_device_id, "pause", json!({})).await
    }

    pub async fn resume(&self, target_device_id: &str) -> Result<()> {
        self.send_command(target_device_id, "resume", json!({})).await
    }

    pub async fn next(&self, target_device_id: &str) -> Result<()> {
        self.send_command(target_device_id, "skip_next", json!({}))
            .await
    }

    pub async fn previous(&self, target_device_id: &str) -> Result<()> {
        self.send_command(target_device_id, "skip_prev", json!({}))
            .await
    }

    pub async fn seek(&self, target_device_id: &str, position_ms: u64) -> Result<()> {
        self.send_command(
            target_device_id,
            "seek_to",
            json!({
                "value": position_ms,
                "position": position_ms,
                "relative": "beginning"
            }),
        )
        .await
    }
}
