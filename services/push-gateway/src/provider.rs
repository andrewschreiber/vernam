// SPDX-License-Identifier: AGPL-3.0-only
//! The push providers behind `/push/{id}`: APNs (iOS) and FCM (Android, Vernam's own Firebase
//! sender). A registration names one; the gateway answers MollySocket the same way for both.

use crate::apns::HttpApns;
use crate::fcm::HttpFcm;
use crate::store::{Provider, Registration};
use std::time::Duration;

/// What a provider made of one push, mapped to MollySocket's status rules in `lib.rs`.
#[derive(Debug, PartialEq, Eq)]
pub enum PushOutcome {
    Delivered,
    /// The provider says the token will never work again: delete the registration (410).
    Dead,
    RateLimited,
    Failed(String),
}

/// Pause before retrying a transient failure; hyper opens a new connection if the provider
/// closed it.
pub const RETRY_DELAY: Duration = Duration::from_millis(250);

/// The configured providers. A provider that is not configured refuses registrations for it.
pub struct Providers {
    pub apns: Option<HttpApns>,
    pub fcm: Option<HttpFcm>,
    /// `--dry-run`: accept every push for every provider and contact nobody.
    pub dry_run: bool,
}

impl Providers {
    pub fn dry_run() -> Self {
        Self {
            apns: None,
            fcm: None,
            dry_run: true,
        }
    }

    /// True when a registration for this provider can be accepted.
    pub fn accepts(&self, provider: Provider) -> bool {
        self.dry_run
            || match provider {
                Provider::Apns(_) => self.apns.is_some(),
                Provider::Fcm => self.fcm.is_some(),
            }
    }

    /// `"dry-run"`, or the configured providers in a fixed order (for `/health`).
    pub fn mode(&self) -> Vec<&'static str> {
        if self.dry_run {
            return vec!["dry-run"];
        }
        let mut v = Vec::new();
        if self.apns.is_some() {
            v.push("apns");
        }
        if self.fcm.is_some() {
            v.push("fcm");
        }
        v
    }

    pub async fn push(&self, reg: &Registration, now: u64) -> PushOutcome {
        if self.dry_run {
            tracing::info!(
                provider = reg.provider.name(),
                "dry-run: push accepted, provider not contacted"
            );
            return PushOutcome::Delivered;
        }
        match (reg.provider, &self.apns, &self.fcm) {
            (Provider::Apns(env), Some(apns), _) => apns.push(reg, env, now).await,
            (Provider::Fcm, _, Some(fcm)) => fcm.push(reg).await,
            // A row from a provider this instance no longer runs: a config error, not a dead
            // token, so the row stays and MollySocket gets 502 (which it ignores).
            (p, _, _) => PushOutcome::Failed(format!("{} is not configured", p.name())),
        }
    }
}
