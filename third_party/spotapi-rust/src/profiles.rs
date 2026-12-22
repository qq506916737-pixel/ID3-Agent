//! User profile views (JSON & Protobuf), public playlist pagination, and follow actions.

use crate::client::AsyncClient;
use crate::errors::{Result, SpotApiError};
use crate::http::RequestOptions;
use crate::models::catalogue::{ProfilePlaylist, PublicProfile};
use crate::models::extras::ProfilePlaylists;
use crate::operations::Operations;
use crate::protocol::protobuf::ProtoMessage;
use crate::protocol::routes::{profile_section_url, profile_url};
use crate::query::QueryClient;
use crate::resources::{parse_spotify_resource, ResourceKind};
use crate::session::AuthSession;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;

fn decode_proto_playlist(msg: &ProtoMessage) -> ProfilePlaylist {
    let non_empty = |s: String| (!s.is_empty()).then_some(s);
    ProfilePlaylist {
        uri: msg.string(1),
        name: msg.string(2),
        image_url: non_empty(msg.string(3)),
        followers_count: msg.integer(4),
        owner_name: non_empty(msg.string(5)),
        owner_uri: non_empty(msg.string(6)),
        is_following: None,
    }
}

fn decode_proto_profile(msg: &ProtoMessage) -> Result<PublicProfile> {
    let uri = msg.string(1);
    if !uri.starts_with("spotify:user:") {
        return Err(SpotApiError::base(
            "Spotify returned a profile without a user URI",
        ));
    }
    let non_empty = |s: String| (!s.is_empty()).then_some(s);
    Ok(PublicProfile {
        uri,
        name: msg.string(2),
        image_url: non_empty(msg.string(3)),
        followers_count: msg.integer(4),
        following_count: msg.integer(5),
        public_playlists: msg.messages(8).iter().map(decode_proto_playlist).collect(),
        total_public_playlists_count: msg.integer(9),
        is_verified: None,
        is_current_user: None,
    })
}

pub struct Profiles {
    client: AsyncClient,
    queries: QueryClient,
    pub protobuf: bool,
}

impl Profiles {
    pub fn new(session: Arc<AuthSession>, protobuf: bool) -> Self {
        let client = AsyncClient::from_session(session.clone());
        let queries = QueryClient::new(session);
        Self {
            client,
            queries,
            protobuf,
        }
    }

    async fn get_section(
        &self,
        user: &str,
        section: Option<&str>,
        extra_query: Vec<(String, String)>,
    ) -> Result<crate::http::HttpResponse> {
        let res = parse_spotify_resource(user, Some(ResourceKind::User))?;
        let endpoint = match section {
            Some(sec) => profile_section_url(&res.id, sec),
            None => profile_url(&res.id),
        };
        let mut opts = RequestOptions::new();
        opts.headers.push((
            "accept".into(),
            if self.protobuf {
                "application/x-protobuf".into()
            } else {
                "application/json".into()
            },
        ));
        opts.query.push(("market".into(), "from_token".into()));
        opts.query.extend(extra_query);
        self.client.get(&endpoint, true, opts).await
    }

    pub async fn get(&self, user: &str, playlist_limit: usize) -> Result<PublicProfile> {
        if !(1..=200).contains(&playlist_limit) {
            return Err(SpotApiError::invalid("limit must be between 1 and 200"));
        }
        let resp = self
            .get_section(
                user,
                None,
                vec![
                    ("playlist_limit".into(), playlist_limit.to_string()),
                    ("artist_limit".into(), "10".into()),
                    ("episode_limit".into(), "10".into()),
                ],
            )
            .await?;
        if !resp.body.is_empty() {
            return decode_proto_profile(&ProtoMessage::decode(&resp.body)?);
        }
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify returned no public profile"))?;
        serde_json::from_value(body).map_err(SpotApiError::from)
    }

    pub async fn get_playlists(
        &self,
        user: &str,
        limit: usize,
        offset: usize,
    ) -> Result<ProfilePlaylists> {
        if !(1..=200).contains(&limit) {
            return Err(SpotApiError::invalid("limit must be between 1 and 200"));
        }
        let resp = self
            .get_section(
                user,
                Some("playlists"),
                vec![
                    ("limit".into(), limit.to_string()),
                    ("offset".into(), offset.to_string()),
                ],
            )
            .await?;
        if !resp.body.is_empty() {
            let msg = ProtoMessage::decode(&resp.body)?;
            let items = msg.messages(1).iter().map(decode_proto_playlist).collect();
            let total = msg.integer(2).unwrap_or(0).max(0) as usize;
            return Ok(ProfilePlaylists {
                items,
                total,
                offset,
                limit,
            });
        }
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify returned no public playlist page"))?;
        let arr = body
            .get("public_playlists")
            .and_then(Value::as_array)
            .ok_or_else(|| SpotApiError::base("Spotify returned no public_playlists"))?;
        let mut items = Vec::with_capacity(arr.len());
        for row in arr {
            items.push(serde_json::from_value(row.clone())?);
        }
        let total = body
            .get("total_public_playlists_count")
            .and_then(Value::as_u64)
            .unwrap_or(items.len() as u64) as usize;
        Ok(ProfilePlaylists {
            items,
            total,
            offset,
            limit,
        })
    }

    pub async fn followers(&self, user: &str) -> Result<Vec<PublicProfile>> {
        self.connections(user, "followers").await
    }

    pub async fn following(&self, user: &str) -> Result<Vec<PublicProfile>> {
        self.connections(user, "following").await
    }

    async fn connections(&self, user: &str, kind: &str) -> Result<Vec<PublicProfile>> {
        let resp = self.get_section(user, Some(kind), Vec::new()).await?;
        if !resp.body.is_empty() {
            let msg = ProtoMessage::decode(&resp.body)?;
            let mut out = Vec::new();
            for item in msg.messages(1) {
                out.push(decode_proto_profile(&item)?);
            }
            return Ok(out);
        }
        let body = resp
            .json
            .ok_or_else(|| SpotApiError::base("Spotify returned no profile connections"))?;
        let rows = body
            .get("profiles")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(serde_json::from_value(row)?);
        }
        Ok(out)
    }

    pub async fn is_following(&self, users: &[String]) -> Result<Vec<bool>> {
        let mut uris = Vec::with_capacity(users.len());
        for u in users {
            uris.push(parse_spotify_resource(u, Some(ResourceKind::User))?.uri);
        }
        let mut flags = Vec::with_capacity(uris.len());
        for chunk in uris.chunks(50) {
            let data = self
                .queries
                .query_op(Operations::IsFollowingUsers, json!({ "uris": chunk }))
                .await?;
            let rows = data
                .get("users")
                .and_then(Value::as_array)
                .ok_or_else(|| SpotApiError::base("Spotify returned incomplete follow lookup"))?;
            if rows.len() != chunk.len() {
                return Err(SpotApiError::base("Spotify returned incomplete follow lookup"));
            }
            for row in rows {
                let flag = row
                    .get("following")
                    .and_then(Value::as_bool)
                    .ok_or_else(|| SpotApiError::base("Invalid following flag"))?;
                flags.push(flag);
            }
        }
        Ok(flags)
    }

    pub async fn follow(&self, users: &[String]) -> Result<()> {
        self.mutate_follow(Operations::FollowUsers, users).await
    }

    pub async fn unfollow(&self, users: &[String]) -> Result<()> {
        self.mutate_follow(Operations::UnfollowUsers, users).await
    }

    async fn mutate_follow(&self, op: Operations, users: &[String]) -> Result<()> {
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        for u in users {
            let id = parse_spotify_resource(u, Some(ResourceKind::User))?.id;
            if seen.insert(id.clone()) {
                names.push(id);
            }
        }
        let expected_typename = if op == Operations::FollowUsers {
            "FollowUserResult"
        } else {
            "UnfollowUserResult"
        };
        for chunk in names.chunks(50) {
            let data = self
                .queries
                .pathfinder_query(json!({ "usernames": chunk }), op.as_str(), Some(1))
                .await?;
            let rows = data
                .get(op.as_str())
                .and_then(|o| o.get("responses"))
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    SpotApiError::base("Spotify did not confirm follow change")
                })?;
            let ok = rows.len() == chunk.len()
                && rows.iter().all(|r| {
                    r.get("__typename").and_then(Value::as_str) == Some(expected_typename)
                        && r.get("result").and_then(Value::as_bool) == Some(true)
                });
            if !ok {
                return Err(SpotApiError::base(
                    "Spotify did not confirm every follow change",
                ));
            }
        }
        Ok(())
    }
}
