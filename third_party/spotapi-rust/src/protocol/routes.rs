//! Canonical Spotify Web Player, Pathfinder, Spclient, Connect, and Account endpoints.

pub const OPEN_BASE: &str = "https://open.spotify.com/";
pub const PARTNER: &str = "https://api-partner.spotify.com/pathfinder/v2/query";
pub const CLIENT_TOKEN: &str = "https://clienttoken.spotify.com/v1/clienttoken";
pub const WEB_TOKEN: &str = "https://open.spotify.com/api/token";
pub const SPCLIENT: &str = "https://spclient.wg.spotify.com";
pub const RESOLVE: &str = "https://apresolve.spotify.com/";

pub const PLAYLIST_BASE: &str = "https://spclient.wg.spotify.com/playlist/v2/playlist";
pub const PLAYLIST_UPLOAD: &str = "https://image-upload.spotify.com/v4/user-playlist";

pub const CANVASES: &str = "https://spclient.wg.spotify.com/canvaz-cache/v0/canvases";
pub const RECOMMENDATIONS: &str = "https://spclient.wg.spotify.com/inspiredby-mix/v2/seed_to_playlist/playlist";

pub const NOTIFICATIONS: &str = "https://spclient.wg.spotify.com/notification-center-view/v1/notifications";
pub const NOTIFICATIONS_UNREAD: &str = "https://spclient.wg.spotify.com/notification-center-view/v1/unread";
pub const NOTIFICATIONS_SEEN: &str = "https://spclient.wg.spotify.com/notification-center-view/v1/seen";

pub const BLEND_CREATE: &str = "https://spclient.wg.spotify.com/blend-invitation/v1/generate";

pub fn profile_url(user_id: &str) -> String {
    format!("{SPCLIENT}/user-profile-view/v3/profile/{user_id}")
}

pub fn profile_section_url(user_id: &str, section: &str) -> String {
    format!(
        "{SPCLIENT}/user-profile-view/v3/profile/{user_id}/{}",
        section.trim_start_matches('/')
    )
}

pub fn radio_url(seed_uri: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(seed_uri.as_bytes()).collect();
    format!("{SPCLIENT}/inspiredby-mix/v2/seed_to_playlist/{encoded}")
}

pub fn lyrics_url(spclient_base: &str, track_id: &str) -> String {
    format!(
        "{}/color-lyrics/v2/track/{track_id}",
        spclient_base.trim_end_matches('/')
    )
}

pub fn lyrics_image_url(spclient_base: &str, track_id: &str, image_url: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(image_url.as_bytes()).collect();
    format!(
        "{}/color-lyrics/v2/track/{track_id}/image/{encoded}",
        spclient_base.trim_end_matches('/')
    )
}

pub fn transcript_url(episode_id: &str) -> String {
    format!("{SPCLIENT}/transcript-read-along/v2/episode/{episode_id}")
}

pub fn rootlist_url(username: &str) -> String {
    format!("{SPCLIENT}/playlist/v2/user/{username}/rootlist/changes")
}

pub fn playlist_url(playlist_id: &str) -> String {
    format!("{SPCLIENT}/playlist/v2/playlist/{playlist_id}")
}

pub fn playlist_changes_url(playlist_id: &str) -> String {
    format!("{SPCLIENT}/playlist/v2/playlist/{playlist_id}/changes")
}

pub fn playlist_register_image_url(playlist_id: &str) -> String {
    format!("{SPCLIENT}/playlist/v2/playlist/{playlist_id}/register-image")
}

pub fn blend_join_url(invitation_id: &str) -> String {
    format!("{SPCLIENT}/blend-invitation/v1/accept/{invitation_id}")
}

pub fn device_register_url(base: &str) -> String {
    format!("{}/track-playback/v1/devices", base.trim_end_matches('/'))
}

pub fn device_url(base: &str, device_id: &str) -> String {
    format!(
        "{}/track-playback/v1/devices/{device_id}",
        base.trim_end_matches('/')
    )
}

pub fn device_state_url(base: &str, device_id: &str) -> String {
    format!(
        "{}/track-playback/v1/devices/{device_id}/state",
        base.trim_end_matches('/')
    )
}

pub fn connect_observer_url(base: &str, device_id: &str) -> String {
    format!(
        "{}/connect-state/v1/devices/{device_id}",
        base.trim_end_matches('/')
    )
}

pub fn connect_route_url(base: &str, operation: &str, source: &str, target: &str) -> String {
    format!(
        "{}/connect-state/v1/{operation}/from/{source}/to/{target}",
        base.trim_end_matches('/')
    )
}

pub fn embed_url(kind: &str, id: &str) -> String {
    format!("https://open.spotify.com/embed/{kind}/{id}")
}
