// SPDX-License-Identifier: AGPL-3.0-only
//! Configuration: defaults, then an optional TOML file, then `PUSH_GATEWAY_*` env vars.

use figment::{
    providers::{Env, Format, Serialized, Toml},
    Figment,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const ENV_PREFIX: &str = "PUSH_GATEWAY_";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Socket address to listen on (plain HTTP; TLS terminates at the reverse proxy).
    pub listen: String,
    /// Public origin of this gateway, used to build endpoint URLs and as the VAPID audience.
    pub public_url: String,
    /// SQLite database path.
    pub db: String,
    /// Accept pushes but never contact APNs or FCM (no key needed).
    pub dry_run: bool,
    /// APNs token-auth key (`AuthKey_XXXXXXXXXX.p8`).
    pub apns_key_file: Option<String>,
    pub apns_key_id: Option<String>,
    pub apns_team_id: Option<String>,
    /// APNs base URLs (override only for tests or a mock).
    pub apns_production_url: String,
    pub apns_sandbox_url: String,
    /// `apns-expiration` = now + this many seconds.
    pub apns_expiration_secs: u64,
    /// Bundle ids a registration may name as `topic`. Required when APNs is configured: an
    /// APNs key is scoped to the team, so an empty list would push to any app of the team.
    pub allowed_topics: Vec<String>,
    /// FCM: the Google service-account key file (JSON) with FCM send rights. Unset = no FCM.
    pub fcm_service_account_file: Option<String>,
    /// FCM project id; defaults to the key file's `project_id`.
    pub fcm_project_id: Option<String>,
    /// FCM API base URL (override only for tests or a mock).
    pub fcm_url: String,
    /// OAuth token endpoint; defaults to the key file's `token_uri`, else Google's.
    pub fcm_token_url: Option<String>,
    /// `android.ttl` of each wake, in seconds.
    pub fcm_ttl_secs: u64,
    /// Android package names a registration may name as `app_id`. Required when FCM is
    /// configured, for the same reason as `allowed_topics`.
    pub allowed_app_ids: Vec<String>,
    /// AGPL section 13: where `GET /source` sends users for the Corresponding Source.
    pub source_url: String,
    /// The commit this build came from (`GET /source`). Defaults to the build-time
    /// `VERNAM_GIT_COMMIT` (a Docker build argument); empty = not known.
    pub source_commit: String,
    /// MollySocket VAPID public keys (base64url, uncompressed P-256) allowed to push.
    /// Empty = no VAPID check (the unguessable endpoint id is the only credential).
    pub vapid_keys: Vec<String>,
    /// Token bucket per device token (APNs or FCM, shared by every endpoint registered for it):
    /// burst size and refill rate. MollySocket sends at most one push per second.
    pub push_burst: u32,
    pub push_per_minute: u32,
    /// Token bucket per device token for `POST /v1/register`.
    pub register_token_burst: u32,
    pub register_token_per_minute: u32,
    /// Global token bucket for `POST /v1/register`: a backstop on database growth.
    pub register_burst: u32,
    pub register_per_minute: u32,
    /// Delete a registration after this many days without a push. 0 = keep until the
    /// provider reports the token dead or the app deletes it.
    pub retention_days: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: "0.0.0.0:8080".into(),
            public_url: "http://localhost:8080".into(),
            db: "./push-gateway.sqlite".into(),
            dry_run: false,
            apns_key_file: None,
            apns_key_id: None,
            apns_team_id: None,
            apns_production_url: "https://api.push.apple.com".into(),
            apns_sandbox_url: "https://api.sandbox.push.apple.com".into(),
            apns_expiration_secs: 3600,
            allowed_topics: Vec::new(),
            fcm_service_account_file: None,
            fcm_project_id: None,
            fcm_url: "https://fcm.googleapis.com".into(),
            fcm_token_url: None,
            fcm_ttl_secs: 3600,
            allowed_app_ids: Vec::new(),
            source_url: env!("CARGO_PKG_REPOSITORY").into(),
            source_commit: option_env!("VERNAM_GIT_COMMIT").unwrap_or("").into(),
            vapid_keys: Vec::new(),
            push_burst: 30,
            push_per_minute: 60,
            register_token_burst: 5,
            register_token_per_minute: 1,
            register_burst: 600,
            register_per_minute: 600,
            retention_days: 0,
        }
    }
}

impl Config {
    /// Load defaults, then `file` (if any), then environment variables.
    pub fn load(file: Option<&Path>) -> Result<Self, Box<figment::Error>> {
        let mut fig = Figment::from(Serialized::defaults(Config::default()));
        if let Some(path) = file {
            fig = fig.merge(Toml::file_exact(path));
        }
        fig = fig.merge(Env::prefixed(ENV_PREFIX).ignore(&["config"]));
        fig.extract().map_err(Box::new)
    }

    /// The public origin with no trailing slash, e.g. `https://push.example.org`.
    pub fn public_base(&self) -> String {
        self.public_url.trim_end_matches('/').to_string()
    }
}
