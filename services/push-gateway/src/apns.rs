// SPDX-License-Identifier: AGPL-3.0-only
//! APNs client: HTTP/2, token auth, content-free alert with `mutable-content`.

use crate::jwt::ProviderToken;
use crate::provider::{PushOutcome, RETRY_DELAY};
use crate::store::{ApnsEnv, Registration};
use std::time::Duration;

/// SPEC-v0 section 6: the payload carries no message content.
pub const PAYLOAD: &str = r#"{"aps":{"alert":{"loc-key":"NEW_MESSAGE"},"mutable-content":1}}"#;
/// Collapses a burst of wake-ups into one visible fallback alert.
pub const COLLAPSE_ID: &str = "incoming-message";

pub struct HttpApns {
    client: reqwest::Client,
    token: ProviderToken,
    production_url: String,
    sandbox_url: String,
    expiration_secs: u64,
}

impl HttpApns {
    pub fn new(
        token: ProviderToken,
        production_url: String,
        sandbox_url: String,
        expiration_secs: u64,
    ) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(15))
            .pool_idle_timeout(Duration::from_secs(55 * 60))
            .http2_keep_alive_interval(Duration::from_secs(60))
            .http2_keep_alive_while_idle(true)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            client,
            token,
            production_url: production_url.trim_end_matches('/').to_string(),
            sandbox_url: sandbox_url.trim_end_matches('/').to_string(),
            expiration_secs,
        })
    }
}

impl HttpApns {
    pub async fn push(&self, reg: &Registration, env: ApnsEnv, now: u64) -> PushOutcome {
        // One retry at most. Apple's guidance is to retry 500/503 and network errors, and
        // MollySocket never resends (it ignores every status but 403/404/410), so without this
        // a single transient APNs failure loses the wake-up.
        let mut retried = false;
        loop {
            match self.send(reg, env, now).await {
                Attempt::Done(o) => return o,
                // Expired/InvalidProviderToken: retry only if a different token is available
                // (see ProviderToken::rejected).
                Attempt::ProviderTokenRejected(generation)
                    if !retried && self.token.rejected(generation) => {}
                Attempt::ProviderTokenRejected(_) => {
                    return PushOutcome::Failed("provider token rejected".into())
                }
                Attempt::Transient(_) if !retried => {
                    tokio::time::sleep(RETRY_DELAY).await;
                }
                Attempt::Transient(why) => return PushOutcome::Failed(why),
            }
            retried = true;
        }
    }
}

enum Attempt {
    Done(PushOutcome),
    /// The provider token of this generation was rejected.
    ProviderTokenRejected(u64),
    /// 500, 503, timeout or connect error: worth one more try.
    Transient(String),
}

impl HttpApns {
    async fn send(&self, reg: &Registration, env: ApnsEnv, now: u64) -> Attempt {
        let base = match env {
            ApnsEnv::Production => &self.production_url,
            ApnsEnv::Sandbox => &self.sandbox_url,
        };
        let (generation, bearer) = self.token.bearer(now);
        let res = self
            .client
            .post(format!("{base}/3/device/{}", reg.token))
            .header("authorization", format!("bearer {bearer}"))
            .header("apns-topic", &reg.topic)
            .header("apns-push-type", "alert")
            .header("apns-priority", "10")
            .header("apns-expiration", (now + self.expiration_secs).to_string())
            .header("apns-collapse-id", COLLAPSE_ID)
            .header("content-type", "application/json")
            .body(PAYLOAD)
            .send()
            .await;
        let resp = match res {
            Ok(r) => r,
            // reqwest errors can carry the URL (with the device token): log the kind only.
            Err(e) => {
                let why = |kind: &str| format!("apns {kind} error");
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
        let reason = resp
            .json::<serde_json::Value>()
            .await
            .ok()
            .and_then(|v| v.get("reason").and_then(|r| r.as_str()).map(str::to_string))
            .unwrap_or_default();
        Attempt::Done(match (status, reason.as_str()) {
            (200, _) => PushOutcome::Delivered,
            (410, _) | (400, "BadDeviceToken") | (400, "DeviceTokenNotForTopic") => {
                PushOutcome::Dead
            }
            (403, "ExpiredProviderToken") | (403, "InvalidProviderToken") => {
                return Attempt::ProviderTokenRejected(generation)
            }
            (500, _) | (503, _) => return Attempt::Transient(format!("apns {status} {reason}")),
            (429, _) => PushOutcome::RateLimited,
            _ => PushOutcome::Failed(format!("apns {status} {reason}")),
        })
    }
}
