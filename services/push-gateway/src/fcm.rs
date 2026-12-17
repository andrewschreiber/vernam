// SPDX-License-Identifier: AGPL-3.0-only
//! FCM HTTP v1 client: a Google service-account key, an OAuth2 JWT-bearer access token
//! (cached for its lifetime), and a content-free high-priority data message.
//!
//! The wake goes through the gateway operator's own Firebase project (research 15, option A1),
//! never Signal's sender. The message carries no sender, account or count: `data: {"w":"1"}`.
//!
//! Google's documentation (read 2026-12-09):
//! - token: `POST https://oauth2.googleapis.com/token`, form `grant_type=
//!   urn:ietf:params:oauth:grant-type:jwt-bearer&assertion=<RS256 JWT>`; claims `iss` (the
//!   service account's email), `scope`, `aud` (the token URL), `iat`, `exp` (at most 1 h later);
//!   header `kid` = `private_key_id`. Answer `{access_token, expires_in, token_type}`.
//! - send: `POST https://fcm.googleapis.com/v1/projects/<project>/messages:send` with
//!   `Authorization: Bearer <access token>`. Errors are `google.rpc.Status` with a detail of
//!   type `google.firebase.fcm.v1.FcmError` carrying `errorCode` (`UNREGISTERED` 404,
//!   `INVALID_ARGUMENT` 400 with a `google.rpc.BadRequest` naming the field, `QUOTA_EXCEEDED`
//!   429, `UNAVAILABLE` 503, `INTERNAL` 500, `SENDER_ID_MISMATCH` 403, `THIRD_PARTY_AUTH_ERROR` 401).

use crate::provider::{PushOutcome, RETRY_DELAY};
use crate::store::Registration;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use ring::rand::SystemRandom;
use ring::signature::{RsaKeyPair, RSA_PKCS1_SHA256};
use serde::Deserialize;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use zeroize::{Zeroize, Zeroizing};

/// The OAuth scope for sending FCM messages.
pub const SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
/// Google's token endpoint (also the JWT `aud`), used when the key file names none.
pub const DEFAULT_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
pub const GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:jwt-bearer";
/// Collapses a burst of wake-ups into one (the same key as APNs `apns-collapse-id`).
pub const COLLAPSE_KEY: &str = "incoming-message";
/// Lifetime asked for in the assertion; Google allows at most one hour.
pub const ASSERTION_LIFETIME_SECS: u64 = 3600;
/// A cached access token is replaced this long before Google says it expires.
pub const REFRESH_MARGIN_SECS: u64 = 300;
/// An access token FCM rejects (401) is fetched again only if it is at least this old. A
/// younger one was refused for a reason a new token will not fix (the FCM API disabled, a
/// wrong project), and refetching on every push would hammer the token endpoint.
pub const MIN_REFETCH_SECS: u64 = 60;

/// The fields of a Google service-account key file (`*.json`) that the gateway uses.
#[derive(Deserialize)]
struct KeyFile {
    #[serde(rename = "type")]
    kind: Option<String>,
    project_id: Option<String>,
    private_key_id: Option<String>,
    private_key: String,
    client_email: String,
    token_uri: Option<String>,
}

pub struct ServiceAccount {
    key: RsaKeyPair,
    client_email: String,
    key_id: Option<String>,
    pub project_id: Option<String>,
    pub token_url: String,
}

impl ServiceAccount {
    /// Parses a service-account key file. The caller zeroizes `json`.
    pub fn from_json(json: &str) -> Result<Self, String> {
        let mut file: KeyFile =
            serde_json::from_str(json).map_err(|e| format!("service account key: {e}"))?;
        let der = pem_to_der(&file.private_key);
        file.private_key.zeroize();
        if file.kind.as_deref().is_some_and(|k| k != "service_account") {
            return Err("service account key: type is not service_account".into());
        }
        let der = der.ok_or("service account key: private_key is not a PKCS#8 PEM")?;
        let key = RsaKeyPair::from_pkcs8(&der)
            .map_err(|e| format!("service account key: private_key: {e}"))?;
        Ok(Self {
            key,
            client_email: file.client_email,
            key_id: file.private_key_id.filter(|k| !k.is_empty()),
            project_id: file.project_id.filter(|p| !p.is_empty()),
            token_url: file
                .token_uri
                .filter(|u| !u.is_empty())
                .unwrap_or_else(|| DEFAULT_TOKEN_URL.into()),
        })
    }

    /// The RS256 JWT assertion for the token request, issued at `iat` (unix seconds).
    pub fn assertion(&self, iat: u64) -> Result<String, String> {
        let mut header = serde_json::json!({"alg": "RS256", "typ": "JWT"});
        if let Some(kid) = &self.key_id {
            header["kid"] = kid.clone().into();
        }
        let claims = serde_json::json!({
            "iss": self.client_email,
            "scope": SCOPE,
            "aud": self.token_url,
            "iat": iat,
            "exp": iat + ASSERTION_LIFETIME_SECS,
        });
        let msg = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let mut sig = vec![0u8; self.key.public().modulus_len()];
        self.key
            .sign(
                &RSA_PKCS1_SHA256,
                &SystemRandom::new(),
                msg.as_bytes(),
                &mut sig,
            )
            .map_err(|_| "RS256 signing failed".to_string())?;
        Ok(format!("{msg}.{}", URL_SAFE_NO_PAD.encode(sig)))
    }

    /// The public key (PKCS#1 `RSAPublicKey` DER), for tests that verify the assertion.
    pub fn public_key_der(&self) -> Vec<u8> {
        self.key.public().as_ref().to_vec()
    }
}

/// The DER body of a `-----BEGIN PRIVATE KEY-----` PEM block.
fn pem_to_der(pem: &str) -> Option<Zeroizing<Vec<u8>>> {
    const BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
    const END: &str = "-----END PRIVATE KEY-----";
    let start = pem.find(BEGIN)? + BEGIN.len();
    let end = start + pem[start..].find(END)?;
    let b64: Zeroizing<String> = Zeroizing::new(
        pem[start..end]
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect(),
    );
    STANDARD.decode(b64.as_bytes()).ok().map(Zeroizing::new)
}

struct Cached {
    generation: u64,
    token: Zeroizing<String>,
    /// Monotonic times: ages survive wall-clock steps.
    fetched: Instant,
    refresh_at: Instant,
}

/// The cached OAuth access token, the same pattern as the APNs provider token (`jwt.rs`).
pub struct AccessTokens {
    account: ServiceAccount,
    client: reqwest::Client,
    cache: Mutex<(u64, Option<Cached>)>,
    /// Held while one token request is in flight, so a burst of pushes fetches once.
    refresh: tokio::sync::Mutex<()>,
}

/// Why no access token could be had.
pub struct TokenError {
    /// A network failure or a 5xx: worth one more try.
    pub transient: bool,
    pub why: String,
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    expires_in: Option<u64>,
}

impl AccessTokens {
    pub fn new(account: ServiceAccount, client: reqwest::Client) -> Self {
        Self {
            account,
            client,
            cache: Mutex::new((0, None)),
            refresh: tokio::sync::Mutex::new(()),
        }
    }

    fn cached(&self, mono: Instant) -> Option<(u64, String)> {
        let guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .1
            .as_ref()
            .filter(|c| mono < c.refresh_at)
            .map(|c| (c.generation, c.token.to_string()))
    }

    /// The bearer token and its generation, fetched only when the cached one is near expiry.
    pub async fn bearer(&self) -> Result<(u64, String), TokenError> {
        if let Some(t) = self.cached(Instant::now()) {
            return Ok(t);
        }
        let _gate = self.refresh.lock().await;
        if let Some(t) = self.cached(Instant::now()) {
            return Ok(t);
        }
        let iat = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let assertion = Zeroizing::new(self.account.assertion(iat).map_err(|why| TokenError {
            transient: false,
            why,
        })?);
        let form = Zeroizing::new(format!(
            "grant_type={}&assertion={}",
            form_encode(GRANT_TYPE),
            assertion.as_str()
        ));
        let res = self
            .client
            .post(&self.account.token_url)
            .header("content-type", "application/x-www-form-urlencoded")
            .body(form.to_string())
            .send()
            .await;
        let resp = match res {
            Ok(r) => r,
            Err(e) => {
                return Err(TokenError {
                    transient: e.is_timeout() || e.is_connect(),
                    why: "fcm oauth request error".into(),
                })
            }
        };
        let status = resp.status().as_u16();
        if status != 200 {
            // The body can name the problem (`invalid_grant`), never a secret; keep the
            // `error` code only.
            let code = resp
                .json::<serde_json::Value>()
                .await
                .ok()
                .and_then(|v| v.get("error").and_then(|e| e.as_str()).map(str::to_string))
                .unwrap_or_default();
            return Err(TokenError {
                transient: status >= 500,
                why: format!("fcm oauth {status} {code}"),
            });
        }
        let answer: TokenAnswer = resp.json().await.map_err(|_| TokenError {
            transient: false,
            why: "fcm oauth answer unreadable".into(),
        })?;
        let lifetime = answer.expires_in.unwrap_or(ASSERTION_LIFETIME_SECS);
        let now = Instant::now();
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        guard.0 += 1;
        let generation = guard.0;
        guard.1 = Some(Cached {
            generation,
            token: Zeroizing::new(answer.access_token.clone()),
            fetched: now,
            refresh_at: now + Duration::from_secs(lifetime.saturating_sub(REFRESH_MARGIN_SECS)),
        });
        Ok((generation, answer.access_token))
    }

    /// FCM answered 401 to the token of `generation`. Returns true if a retry may use a
    /// different token: a newer one already exists, or the rejected one was old enough to drop.
    pub fn rejected(&self, generation: u64) -> bool {
        self.rejected_at(generation, Instant::now())
    }

    fn rejected_at(&self, generation: u64, mono: Instant) -> bool {
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        match guard.1.as_ref() {
            Some(c) if c.generation == generation => {
                let old = mono.saturating_duration_since(c.fetched)
                    >= Duration::from_secs(MIN_REFETCH_SECS);
                if old {
                    guard.1 = None;
                }
                old
            }
            _ => true,
        }
    }
}

/// `application/x-www-form-urlencoded` for the fixed grant type (no secret passes here; the
/// assertion is base64url and dots, which need no escaping).
fn form_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'*') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub struct HttpFcm {
    client: reqwest::Client,
    tokens: AccessTokens,
    send_url: String,
    ttl_secs: u64,
}

impl HttpFcm {
    /// `base_url` is `https://fcm.googleapis.com` (or a mock).
    pub fn new(
        account: ServiceAccount,
        project_id: &str,
        base_url: &str,
        ttl_secs: u64,
    ) -> Result<Self, String> {
        let valid_project = !project_id.is_empty()
            && project_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if !valid_project {
            return Err("fcm project id must be letters, digits and '-'".into());
        }
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(55 * 60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            tokens: AccessTokens::new(account, client.clone()),
            client,
            send_url: format!(
                "{}/v1/projects/{project_id}/messages:send",
                base_url.trim_end_matches('/')
            ),
            ttl_secs,
        })
    }

    /// The HTTP v1 message for one registration: high priority, a TTL, a collapse key, the
    /// token pinned to the registered package, and no content.
    pub fn message(&self, reg: &Registration) -> serde_json::Value {
        message(&reg.token, &reg.topic, self.ttl_secs)
    }

    pub async fn push(&self, reg: &Registration) -> PushOutcome {
        // One retry at most, as for APNs: MollySocket never resends.
        let mut retried = false;
        loop {
            match self.send(reg).await {
                Attempt::Done(o) => return o,
                Attempt::TokenRejected(generation)
                    if !retried && self.tokens.rejected(generation) => {}
                Attempt::TokenRejected(_) => {
                    return PushOutcome::Failed("fcm access token rejected".into())
                }
                Attempt::Transient(_) if !retried => tokio::time::sleep(RETRY_DELAY).await,
                Attempt::Transient(why) => return PushOutcome::Failed(why),
            }
            retried = true;
        }
    }

    async fn send(&self, reg: &Registration) -> Attempt {
        let (generation, bearer) = match self.tokens.bearer().await {
            Ok(t) => t,
            Err(e) if e.transient => return Attempt::Transient(e.why),
            Err(e) => return Attempt::Done(PushOutcome::Failed(e.why)),
        };
        let bearer = Zeroizing::new(bearer);
        let res = self
            .client
            .post(&self.send_url)
            .header("authorization", format!("Bearer {}", bearer.as_str()))
            .header("content-type", "application/json")
            .body(self.message(reg).to_string())
            .send()
            .await;
        let resp = match res {
            Ok(r) => r,
            Err(e) => {
                let why = |kind: &str| format!("fcm {kind} error");
                return if e.is_timeout() {
                    Attempt::Transient(why("timeout"))
                } else if e.is_connect() {
                    Attempt::Transient(why("connect"))
                } else {
                    Attempt::Done(PushOutcome::Failed(why("request")))
                };
            }
        };
        let status = resp.status().as_u16();
        let body = resp
            .json::<serde_json::Value>()
            .await
            .unwrap_or(serde_json::Value::Null);
        classify(status, &body, generation)
    }
}

/// See [`HttpFcm::message`].
pub fn message(token: &str, app_id: &str, ttl_secs: u64) -> serde_json::Value {
    serde_json::json!({
        "message": {
            "token": token,
            "android": {
                "priority": "HIGH",
                "ttl": format!("{ttl_secs}s"),
                "collapse_key": COLLAPSE_KEY,
                "restricted_package_name": app_id,
            },
            "data": {"w": "1"},
        }
    })
}

enum Attempt {
    Done(PushOutcome),
    /// FCM refused the access token of this generation (401 without a third-party cause).
    TokenRejected(u64),
    /// 500, 503, timeout or connect error: worth one more try.
    Transient(String),
}

/// Maps an FCM answer to an outcome. Only a verdict about the token itself deletes the row:
/// `UNREGISTERED`, or `INVALID_ARGUMENT` that names `message.token`. Errors that would hit
/// every row alike (a wrong project, `SENDER_ID_MISMATCH`, a bad payload) answer 502 instead,
/// so a gateway misconfiguration cannot delete every registration.
fn classify(status: u16, body: &serde_json::Value, generation: u64) -> Attempt {
    if status == 200 {
        return Attempt::Done(PushOutcome::Delivered);
    }
    let err = body.get("error");
    let details = err
        .and_then(|e| e.get("details"))
        .and_then(|d| d.as_array())
        .map(Vec::as_slice)
        .unwrap_or_default();
    let code = details
        .iter()
        .filter(|d| {
            d.get("@type")
                .and_then(|t| t.as_str())
                .is_some_and(|t| t.ends_with("google.firebase.fcm.v1.FcmError"))
        })
        .find_map(|d| d.get("errorCode").and_then(|c| c.as_str()))
        .unwrap_or_default();
    let names_token = details.iter().any(|d| {
        d.get("fieldViolations")
            .and_then(|f| f.as_array())
            .is_some_and(|v| {
                v.iter()
                    .any(|f| f.get("field").and_then(|x| x.as_str()) == Some("message.token"))
            })
    }) || err
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .is_some_and(|m| m.to_ascii_lowercase().contains("registration token"));
    let invalid_argument = code == "INVALID_ARGUMENT"
        || err.and_then(|e| e.get("status")).and_then(|s| s.as_str()) == Some("INVALID_ARGUMENT");
    Attempt::Done(match (status, code) {
        (_, "UNREGISTERED") => PushOutcome::Dead,
        (400, _) if invalid_argument && names_token => PushOutcome::Dead,
        (401, c) if c != "THIRD_PARTY_AUTH_ERROR" => return Attempt::TokenRejected(generation),
        (429, _) | (_, "QUOTA_EXCEEDED") => PushOutcome::RateLimited,
        (500, _) | (503, _) | (_, "INTERNAL") | (_, "UNAVAILABLE") => {
            return Attempt::Transient(format!("fcm {status} {code}"))
        }
        _ => PushOutcome::Failed(format!("fcm {status} {code}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fcm_error(status: u16, code: &str, extra: serde_json::Value) -> serde_json::Value {
        let mut details = vec![serde_json::json!({
            "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError",
            "errorCode": code,
        })];
        if !extra.is_null() {
            details.push(extra);
        }
        serde_json::json!({"error": {"code": status, "message": "x", "status": "S",
            "details": details}})
    }

    fn outcome(status: u16, body: serde_json::Value) -> Result<PushOutcome, String> {
        match classify(status, &body, 7) {
            Attempt::Done(o) => Ok(o),
            Attempt::TokenRejected(g) => Err(format!("token-rejected {g}")),
            Attempt::Transient(w) => Err(format!("transient {w}")),
        }
    }

    #[test]
    fn error_mapping_deletes_only_on_a_verdict_about_the_token() {
        use PushOutcome::*;
        assert_eq!(
            outcome(200, serde_json::json!({"name": "m"})),
            Ok(Delivered)
        );
        assert_eq!(
            outcome(404, fcm_error(404, "UNREGISTERED", serde_json::Value::Null)),
            Ok(Dead)
        );
        let bad_token = serde_json::json!({"@type": "type.googleapis.com/google.rpc.BadRequest",
            "fieldViolations": [{"field": "message.token", "description": "Invalid"}]});
        assert_eq!(
            outcome(400, fcm_error(400, "INVALID_ARGUMENT", bad_token)),
            Ok(Dead)
        );
        // INVALID_ARGUMENT about something else (our payload): every row would get it.
        let bad_ttl = serde_json::json!({"@type": "type.googleapis.com/google.rpc.BadRequest",
            "fieldViolations": [{"field": "message.android.ttl"}]});
        assert!(matches!(
            outcome(400, fcm_error(400, "INVALID_ARGUMENT", bad_ttl)),
            Ok(Failed(_))
        ));
        // A wrong project or sender: a gateway error, never a reason to delete rows.
        assert!(matches!(
            outcome(
                403,
                fcm_error(403, "SENDER_ID_MISMATCH", serde_json::Value::Null)
            ),
            Ok(Failed(_))
        ));
        assert!(matches!(
            outcome(
                404,
                serde_json::json!({"error": {"code": 404, "status": "NOT_FOUND"}})
            ),
            Ok(Failed(_))
        ));
        assert_eq!(
            outcome(
                429,
                fcm_error(429, "QUOTA_EXCEEDED", serde_json::Value::Null)
            ),
            Ok(RateLimited)
        );
        assert_eq!(
            outcome(
                401,
                serde_json::json!({"error": {"code": 401, "status": "UNAUTHENTICATED"}})
            ),
            Err("token-rejected 7".into())
        );
        assert!(matches!(
            outcome(
                401,
                fcm_error(401, "THIRD_PARTY_AUTH_ERROR", serde_json::Value::Null)
            ),
            Ok(Failed(_))
        ));
        assert!(
            outcome(503, fcm_error(503, "UNAVAILABLE", serde_json::Value::Null))
                .unwrap_err()
                .starts_with("transient")
        );
        assert!(outcome(500, serde_json::Value::Null)
            .unwrap_err()
            .starts_with("transient"));
    }

    const TEST_KEY: &str = include_str!("../tests/fixtures/fcm-test-key.pem");

    fn account(extra: serde_json::Value) -> Result<ServiceAccount, String> {
        let mut v = serde_json::json!({"private_key": TEST_KEY, "client_email": "a@b.example"});
        if let serde_json::Value::Object(m) = extra {
            v.as_object_mut().unwrap().extend(m);
        }
        ServiceAccount::from_json(&v.to_string())
    }

    #[test]
    fn key_file_checks_and_defaults() {
        let a = account(serde_json::json!({})).unwrap();
        assert_eq!(a.token_url, DEFAULT_TOKEN_URL);
        assert_eq!(a.project_id, None);
        assert!(account(serde_json::json!({"type": "authorized_user"})).is_err());
        assert!(account(serde_json::json!({"private_key": "not a key"})).is_err());
        let a = account(serde_json::json!({"project_id": "p-1",
            "token_uri": "https://t.example/token"}))
        .unwrap();
        assert_eq!(a.project_id.as_deref(), Some("p-1"));
        assert_eq!(a.token_url, "https://t.example/token");
    }

    #[test]
    fn a_rejected_access_token_is_dropped_only_when_old_enough() {
        let t = AccessTokens::new(
            account(serde_json::json!({})).unwrap(),
            reqwest::Client::new(),
        );
        let m0 = Instant::now();
        let secs = Duration::from_secs;
        *t.cache.lock().unwrap() = (
            2,
            Some(Cached {
                generation: 2,
                token: Zeroizing::new("at".into()),
                fetched: m0,
                refresh_at: m0 + secs(3000),
            }),
        );
        assert!(t.rejected_at(1, m0), "a newer token exists");
        for _ in 0..20 {
            assert!(
                !t.rejected_at(2, m0 + secs(MIN_REFETCH_SECS - 1)),
                "young: kept"
            );
        }
        assert_eq!(t.cached(m0 + secs(1)).unwrap().0, 2);
        assert!(t.rejected_at(2, m0 + secs(MIN_REFETCH_SECS)));
        assert!(t.cached(m0 + secs(MIN_REFETCH_SECS)).is_none());
        assert!(
            t.rejected_at(2, m0 + secs(MIN_REFETCH_SECS)),
            "already dropped"
        );
    }

    #[test]
    fn form_encoding_of_the_grant_type() {
        assert_eq!(
            form_encode(GRANT_TYPE),
            "urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer"
        );
    }
}
