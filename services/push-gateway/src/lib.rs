// SPDX-License-Identifier: AGPL-3.0-only
//! Vernam push gateway: a web-push-style endpoint for MollySocket that wakes the Vernam app
//! through APNs (iOS) or FCM (Android, Vernam's own Firebase sender). SPEC-v0 section 6,
//! research 15.
//!
//! Routes:
//! - `POST /v1/register` `{apns_token, topic, environment}` or `{fcm_token, app_id}`
//!   -> 201 `{endpoint, delete_token}`
//! - `POST /push/{id}` (MollySocket) -> 201 | 404 unknown | 410 token dead | 429 | 502
//! - `DELETE /v1/register/{id}` with the delete token -> 204 | 401 | 404
//! - `GET /health`
//! - `GET /source` (AGPL-3.0 section 13: the repository and commit of this build)
//!
//! No IPs, request bodies, device tokens or endpoint ids are ever logged.

pub mod apns;
pub mod config;
pub mod fcm;
pub mod jwt;
pub mod provider;
pub mod ratelimit;
pub mod store;

use apns::HttpApns;
use axum::{
    body::Bytes,
    extract::{DefaultBodyLimit, Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use config::Config;
use fcm::{HttpFcm, ServiceAccount};
use jwt::{ProviderToken, VapidVerifier};
use provider::{Providers, PushOutcome};
use ratelimit::RateLimiter;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use store::{ApnsEnv, Hash, Provider, Store};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

/// SPEC-v0 section 6: push bodies are at most 4 KiB. The same cap covers every route.
pub const MAX_BODY: usize = 4096;

pub struct AppState {
    pub store: Store,
    pub providers: Providers,
    vapid: Option<VapidVerifier>,
    push_limiter: RateLimiter,
    register_token_limiter: RateLimiter,
    register_limiter: RateLimiter,
    allowed_topics: Vec<String>,
    allowed_app_ids: Vec<String>,
    public_base: String,
    source_url: String,
    source_commit: String,
    /// Unix second of the last "VAPID rejected" log line (one per minute at most).
    vapid_logged: AtomicU64,
}

impl AppState {
    pub fn from_config(cfg: &Config) -> Result<Self, String> {
        let providers = if cfg.dry_run {
            Providers::dry_run()
        } else {
            let providers = Providers {
                apns: apns_from_config(cfg)?,
                fcm: fcm_from_config(cfg)?,
                dry_run: false,
            };
            if providers.apns.is_none() && providers.fcm.is_none() {
                return Err("no provider configured: set apns_key_file, apns_key_id and \
                            apns_team_id (APNs) or fcm_service_account_file (FCM), or use --dry-run"
                    .into());
            }
            providers
        };
        let store = Store::open(&cfg.db).map_err(|e| format!("open db {}: {e}", cfg.db))?;
        Self::new(cfg, store, providers)
    }

    pub fn new(cfg: &Config, store: Store, providers: Providers) -> Result<Self, String> {
        // Blank entries come from compose files that interpolate an unset variable: `[""]`.
        let nonblank = |v: &[String]| -> Vec<String> {
            v.iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        };
        let allowed_topics = nonblank(&cfg.allowed_topics);
        if allowed_topics.is_empty() && providers.apns.is_some() {
            // An APNs key is scoped to the team, not the app: failing open would let anyone
            // push to every app of the publisher's team.
            return Err("allowed_topics is empty: set it to the app's bundle id".into());
        }
        let allowed_app_ids = nonblank(&cfg.allowed_app_ids);
        if allowed_app_ids.is_empty() && providers.fcm.is_some() {
            // The same for a Firebase project: it can hold several apps.
            return Err("allowed_app_ids is empty: set it to the Android package name".into());
        }
        let vapid_keys = nonblank(&cfg.vapid_keys);
        let vapid = if vapid_keys.is_empty() {
            None
        } else {
            let origin = url::Url::parse(&cfg.public_url)
                .map_err(|e| format!("public_url: {e}"))?
                .origin()
                .unicode_serialization();
            Some(VapidVerifier::new(&vapid_keys, origin)?)
        };
        Ok(Self {
            store,
            providers,
            vapid,
            push_limiter: RateLimiter::new(cfg.push_burst, cfg.push_per_minute),
            register_token_limiter: RateLimiter::new(
                cfg.register_token_burst,
                cfg.register_token_per_minute,
            ),
            register_limiter: RateLimiter::new(cfg.register_burst, cfg.register_per_minute),
            allowed_topics,
            allowed_app_ids,
            public_base: cfg.public_base(),
            source_url: cfg.source_url.clone(),
            source_commit: cfg.source_commit.clone(),
            vapid_logged: AtomicU64::new(0),
        })
    }
}

fn set(v: &Option<String>) -> Option<String> {
    v.clone().filter(|s| !s.trim().is_empty())
}

/// APNs is on when a key id or team id is set (then the key file, key id and team id are all
/// required), off when neither is. The key file alone does not count: compose files always
/// pass its path.
fn apns_from_config(cfg: &Config) -> Result<Option<HttpApns>, String> {
    let (file, kid, team) = (
        set(&cfg.apns_key_file),
        set(&cfg.apns_key_id),
        set(&cfg.apns_team_id),
    );
    if kid.is_none() && team.is_none() {
        return Ok(None);
    }
    let (Some(file), Some(kid), Some(team)) = (file, kid, team) else {
        return Err("apns_key_file, apns_key_id and apns_team_id must be set together".into());
    };
    let pem =
        Zeroizing::new(std::fs::read_to_string(&file).map_err(|e| format!("read {file}: {e}"))?);
    let token = ProviderToken::from_p8(&pem, &kid, &team)?;
    Ok(Some(HttpApns::new(
        token,
        cfg.apns_production_url.clone(),
        cfg.apns_sandbox_url.clone(),
        cfg.apns_expiration_secs,
    )?))
}

/// FCM is on when `fcm_service_account_file` is set.
fn fcm_from_config(cfg: &Config) -> Result<Option<HttpFcm>, String> {
    let Some(file) = set(&cfg.fcm_service_account_file) else {
        return Ok(None);
    };
    let json =
        Zeroizing::new(std::fs::read_to_string(&file).map_err(|e| format!("read {file}: {e}"))?);
    let mut account = ServiceAccount::from_json(&json)?;
    if let Some(url) = set(&cfg.fcm_token_url) {
        account.token_url = url;
    }
    let project = set(&cfg.fcm_project_id)
        .or_else(|| account.project_id.clone())
        .ok_or("fcm_project_id is not set and the key file names no project_id")?;
    Ok(Some(HttpFcm::new(
        account,
        &project,
        &cfg.fcm_url,
        cfg.fcm_ttl_secs,
    )?))
}

pub fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/v1/register", post(register))
        .route("/v1/register/{id}", delete(unregister))
        .route("/push/{id}", post(push))
        .route("/health", get(health))
        .route("/source", get(source))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .with_state(state)
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn sha256(b: &[u8]) -> Hash {
    Sha256::digest(b).into()
}

/// Rate-limit key for one app install: every endpoint registered for the same provider,
/// device token and topic shares it, so registering many endpoints does not multiply the
/// push budget.
fn device_key(domain: &[u8], provider: Provider, topic: &str, token: &str) -> Hash {
    let mut h = Sha256::new();
    h.update(domain);
    h.update(provider.name().as_bytes());
    h.update([0]);
    h.update(topic.as_bytes());
    h.update([0]);
    h.update(token.as_bytes());
    h.finalize().into()
}

fn random32() -> Zeroizing<[u8; 32]> {
    let mut b = Zeroizing::new([0u8; 32]);
    getrandom::getrandom(&mut b[..]).expect("OS RNG unavailable");
    b
}

/// Decode a path id (32 bytes, base64url) and return its storage key.
fn id_key(id: &str) -> Option<Hash> {
    let raw = URL_SAFE_NO_PAD.decode(id).ok()?;
    (raw.len() == 32).then(|| sha256(&raw))
}

fn status(code: StatusCode, msg: &'static str) -> Response {
    (code, Json(serde_json::json!({ "error": msg }))).into_response()
}

fn db_error(e: rusqlite::Error) -> Response {
    tracing::error!(error = %e, "database error");
    status(StatusCode::INTERNAL_SERVER_ERROR, "internal")
}

/// One of `{apns_token, topic, environment}` (APNs) or `{fcm_token, app_id}` (FCM).
#[derive(Deserialize)]
struct RegisterReq {
    apns_token: Option<String>,
    topic: Option<String>,
    environment: Option<String>,
    fcm_token: Option<String>,
    app_id: Option<String>,
}

fn valid_token(t: &str) -> bool {
    (64..=200).contains(&t.len())
        && t.len().is_multiple_of(2)
        && t.bytes().all(|b| b.is_ascii_hexdigit())
}

fn valid_topic(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 255
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

/// FCM registration tokens are opaque (about 160 characters of base64url and `:` today).
fn valid_fcm_token(t: &str) -> bool {
    (32..=1024).contains(&t.len())
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':' | b'.'))
}

/// An Android package name: letters, digits, `_` and `.`.
fn valid_app_id(t: &str) -> bool {
    !t.is_empty()
        && t.len() <= 255
        && t.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

/// Validates a registration body: `(provider, token, topic or app id)`, or the 400 message.
fn parse_registration(
    st: &AppState,
    req: RegisterReq,
) -> Result<(Provider, String, String), &'static str> {
    match (req.apns_token, req.fcm_token) {
        (Some(apns), None) => {
            let token = apns.to_ascii_lowercase();
            if !valid_token(&token) {
                return Err("apns_token must be hex");
            }
            let topic = req.topic.unwrap_or_default();
            if !valid_topic(&topic)
                || (!st.allowed_topics.is_empty() && !st.allowed_topics.contains(&topic))
            {
                return Err("topic not allowed");
            }
            let env = req
                .environment
                .as_deref()
                .and_then(ApnsEnv::parse)
                .ok_or("environment must be production or sandbox")?;
            Ok((Provider::Apns(env), token, topic))
        }
        (None, Some(token)) => {
            if !valid_fcm_token(&token) {
                return Err("fcm_token is not a registration token");
            }
            let app_id = req.app_id.unwrap_or_default();
            if !valid_app_id(&app_id)
                || (!st.allowed_app_ids.is_empty() && !st.allowed_app_ids.contains(&app_id))
            {
                return Err("app_id not allowed");
            }
            Ok((Provider::Fcm, token, app_id))
        }
        _ => Err("give exactly one of apns_token or fcm_token"),
    }
}

async fn register(State(st): State<Arc<AppState>>, Json(req): Json<RegisterReq>) -> Response {
    let (provider, token, topic) = match parse_registration(&st, req) {
        Ok(r) => r,
        Err(msg) => return status(StatusCode::BAD_REQUEST, msg),
    };
    if !st.providers.accepts(provider) {
        return status(
            StatusCode::BAD_REQUEST,
            match provider {
                Provider::Apns(_) => "apns is not enabled on this gateway",
                Provider::Fcm => "fcm is not enabled on this gateway",
            },
        );
    }
    // Invalid requests are refused above without spending tokens. The per-device bucket comes
    // first, so one device token in a retry loop cannot drain the global backstop.
    let now = Instant::now();
    if !st
        .register_token_limiter
        .allow(&device_key(b"register", provider, &topic, &token), now)
        || !st.register_limiter.allow(&[0u8; 32], now)
    {
        return status(StatusCode::TOO_MANY_REQUESTS, "rate limited");
    }
    let id = random32();
    let del = random32();
    if let Err(e) = st.store.insert(
        &sha256(&id[..]),
        &sha256(&del[..]),
        provider,
        &token,
        &topic,
        now_unix() as i64,
    ) {
        return db_error(e);
    }
    tracing::info!(
        provider = provider.name(),
        env = provider.columns().1,
        "registered"
    );
    let body = serde_json::json!({
        "endpoint": format!("{}/push/{}", st.public_base, URL_SAFE_NO_PAD.encode(&id[..])),
        "delete_token": URL_SAFE_NO_PAD.encode(&del[..]),
    });
    (StatusCode::CREATED, Json(body)).into_response()
}

/// MollySocket bodies: `{"urgent":true}` (a message waits: push), `{"test":true}` (the
/// registration ping) and `{"code":4409}` (delivery check). The last two only confirm the
/// endpoint exists; they must not show an alert on the phone.
fn wants_push(body: &[u8]) -> bool {
    match serde_json::from_slice::<serde_json::Value>(body) {
        Ok(serde_json::Value::Object(m)) => {
            m.contains_key("urgent") || !(m.contains_key("test") || m.contains_key("code"))
        }
        _ => true,
    }
}

async fn push(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(key) = id_key(&id) else {
        return status(StatusCode::NOT_FOUND, "unknown endpoint");
    };
    // Lookup first: a registration that is gone answers 404 even to a mis-keyed MollySocket,
    // so it stops pushing. The lookup is one primary-key read, cheaper than an ECDSA verify.
    let reg = match st.store.get(&key) {
        Ok(Some(r)) => r,
        Ok(None) => return status(StatusCode::NOT_FOUND, "unknown endpoint"),
        Err(e) => return db_error(e),
    };
    // Never 403 here: MollySocket treats 403 like 404/410 and drops the registration.
    if let Some(v) = &st.vapid {
        let auth = headers.get("authorization").and_then(|h| h.to_str().ok());
        let now = now_unix();
        if !v.verify(auth, now) {
            // MollySocket ignores 401, so the operator is the only one who can notice.
            let last = st.vapid_logged.load(Ordering::Relaxed);
            if now >= last + 60
                && st
                    .vapid_logged
                    .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
                    .is_ok()
            {
                tracing::warn!(
                    "push refused: VAPID header missing or not signed by a key in vapid_keys \
                     (check MOLLY_VAPID_PUBKEY matches MOLLY_VAPID_PRIVKEY); logged once a minute"
                );
            }
            return status(StatusCode::UNAUTHORIZED, "vapid");
        }
    }
    let device = device_key(b"push", reg.provider, &reg.topic, &reg.token);
    if !st.push_limiter.allow(&device, Instant::now()) {
        return status(StatusCode::TOO_MANY_REQUESTS, "rate limited");
    }
    if !wants_push(&body) {
        return StatusCode::CREATED.into_response();
    }
    let now = now_unix();
    match st.providers.push(&reg, now).await {
        PushOutcome::Delivered => {
            if let Err(e) = st.store.touch(&key, now as i64) {
                return db_error(e);
            }
            StatusCode::CREATED.into_response()
        }
        PushOutcome::Dead => {
            if let Err(e) = st.store.delete(&key) {
                return db_error(e);
            }
            tracing::info!(
                provider = reg.provider.name(),
                "push token dead; registration deleted"
            );
            status(StatusCode::GONE, "push token is no longer valid")
        }
        PushOutcome::RateLimited => {
            status(StatusCode::TOO_MANY_REQUESTS, "push service rate limited")
        }
        PushOutcome::Failed(why) => {
            tracing::warn!(provider = reg.provider.name(), %why, "push failed");
            status(StatusCode::BAD_GATEWAY, "push service error")
        }
    }
}

#[derive(Deserialize)]
struct DeleteReq {
    delete_token: String,
}

async fn unregister(
    State(st): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(key) = id_key(&id) else {
        return status(StatusCode::NOT_FOUND, "unknown endpoint");
    };
    let stored = match st.store.delete_hash(&key) {
        Ok(Some(h)) => h,
        Ok(None) => return status(StatusCode::NOT_FOUND, "unknown endpoint"),
        Err(e) => return db_error(e),
    };
    let presented: Option<Zeroizing<String>> = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .map(|t| Zeroizing::new(t.to_string()))
        .or_else(|| {
            serde_json::from_slice::<DeleteReq>(&body)
                .ok()
                .map(|d| Zeroizing::new(d.delete_token))
        });
    let ok = presented
        .and_then(|t| {
            URL_SAFE_NO_PAD
                .decode(t.as_bytes())
                .ok()
                .map(Zeroizing::new)
        })
        .map(|raw| bool::from(sha256(&raw).ct_eq(stored.as_slice())))
        .unwrap_or(false);
    if !ok {
        return status(StatusCode::UNAUTHORIZED, "bad delete_token");
    }
    match st.store.delete(&key) {
        Ok(_) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => db_error(e),
    }
}

async fn health(State(st): State<Arc<AppState>>) -> Response {
    let providers = st.providers.mode();
    if st.store.healthy() {
        Json(serde_json::json!({
            "status": "ok",
            "mode": providers.join("+"),
            "providers": providers,
        }))
        .into_response()
    } else {
        status(StatusCode::SERVICE_UNAVAILABLE, "database")
    }
}

/// AGPL-3.0 section 13: every user who talks to this gateway over the network can get the
/// Corresponding Source of the running version. The apps link here from their About screen.
async fn source(State(st): State<Arc<AppState>>) -> Response {
    let commit = (!st.source_commit.is_empty()).then_some(st.source_commit.as_str());
    Json(serde_json::json!({
        "name": env!("CARGO_PKG_NAME"),
        "version": env!("CARGO_PKG_VERSION"),
        "license": env!("CARGO_PKG_LICENSE"),
        "repository": st.source_url,
        "commit": commit,
    }))
    .into_response()
}
