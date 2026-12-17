// SPDX-License-Identifier: AGPL-3.0-only
//! ES256 JWTs: the APNs provider token (signing, cached) and MollySocket VAPID (verifying).

use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use p256::ecdsa::{
    signature::{Signer, Verifier},
    Signature, SigningKey, VerifyingKey,
};
use p256::pkcs8::DecodePrivateKey;
use serde::Deserialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Apple accepts a provider token for 60 min and rejects refreshes more often than every
/// 20 min. We reuse one for 40 min (SPEC-v0 section 6: refreshed at most every 50 min).
pub const REFRESH_AFTER_SECS: u64 = 40 * 60;
/// A token APNs rejects is replaced only if it is at least this old. A younger one was
/// rejected for a reason a new signature will not fix (clock skew, wrong key or team id),
/// and signing again would earn `429 TooManyProviderTokenUpdates` for every push.
pub const MIN_RESIGN_SECS: u64 = 20 * 60;
const _: () = assert!(MIN_RESIGN_SECS < REFRESH_AFTER_SECS && REFRESH_AFTER_SECS < 50 * 60);

struct Cached {
    generation: u64,
    /// Monotonic time of signing: ages survive wall-clock steps.
    signed: Instant,
    token: String,
}

pub struct ProviderToken {
    key: SigningKey,
    key_id: String,
    team_id: String,
    cache: Mutex<(u64, Option<Cached>)>,
}

impl ProviderToken {
    /// `pem` is the contents of Apple's `.p8` file (PKCS#8 PEM). The caller zeroizes it.
    pub fn from_p8(pem: &str, key_id: &str, team_id: &str) -> Result<Self, String> {
        let key = SigningKey::from_pkcs8_pem(pem).map_err(|e| format!("bad .p8 key: {e}"))?;
        Ok(Self::new(key, key_id, team_id))
    }

    fn new(key: SigningKey, key_id: &str, team_id: &str) -> Self {
        Self {
            key,
            key_id: key_id.to_string(),
            team_id: team_id.to_string(),
            cache: Mutex::new((0, None)),
        }
    }

    /// The bearer token and its generation. `now` (unix seconds) becomes `iat` when a new
    /// token is signed; the cached one is reused while it is younger than 40 min.
    pub fn bearer(&self, now: u64) -> (u64, String) {
        self.bearer_at(now, Instant::now())
    }

    fn bearer_at(&self, now: u64, mono: Instant) -> (u64, String) {
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let (generation, cached) = &mut *guard;
        if let Some(c) = cached.as_ref() {
            if mono.saturating_duration_since(c.signed) < Duration::from_secs(REFRESH_AFTER_SECS) {
                return (c.generation, c.token.clone());
            }
        }
        *generation += 1;
        let token = self.sign(now);
        *cached = Some(Cached {
            generation: *generation,
            signed: mono,
            token: token.clone(),
        });
        (*generation, token)
    }

    /// APNs rejected the token of `generation` (Expired/InvalidProviderToken). Returns true
    /// if a retry may use a different token: a newer one already exists, or the rejected one
    /// was old enough to replace. Concurrent rejections of one token sign at most once.
    pub fn rejected(&self, generation: u64) -> bool {
        self.rejected_at(generation, Instant::now())
    }

    fn rejected_at(&self, generation: u64, mono: Instant) -> bool {
        let mut guard = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        match guard.1.as_ref() {
            Some(c) if c.generation == generation => {
                let old = mono.saturating_duration_since(c.signed)
                    >= Duration::from_secs(MIN_RESIGN_SECS);
                if old {
                    guard.1 = None;
                }
                old
            }
            _ => true,
        }
    }

    fn sign(&self, iat: u64) -> String {
        let header = serde_json::json!({"alg": "ES256", "kid": self.key_id});
        let claims = serde_json::json!({"iss": self.team_id, "iat": iat});
        let msg = format!(
            "{}.{}",
            URL_SAFE_NO_PAD.encode(header.to_string()),
            URL_SAFE_NO_PAD.encode(claims.to_string())
        );
        let sig: Signature = self.key.sign(msg.as_bytes());
        format!("{msg}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    }
}

/// Verify a compact ES256 JWT's signature and return its claims JSON.
pub fn verify_es256(token: &str, key: &VerifyingKey) -> Option<serde_json::Value> {
    let mut parts = token.split('.');
    let (h, c, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let header: serde_json::Value =
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(h).ok()?).ok()?;
    if header.get("alg")?.as_str()? != "ES256" {
        return None;
    }
    let sig = Signature::from_slice(&URL_SAFE_NO_PAD.decode(s).ok()?).ok()?;
    let signed = &token[..h.len() + 1 + c.len()];
    key.verify(signed.as_bytes(), &sig).ok()?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(c).ok()?).ok()
}

/// Checks MollySocket's `Authorization: vapid t=<jwt>,k=<pubkey>` header (RFC 8292).
pub struct VapidVerifier {
    keys: Vec<(Vec<u8>, VerifyingKey)>,
    audience: String,
}

#[derive(Deserialize)]
struct VapidClaims {
    aud: String,
    exp: u64,
}

impl VapidVerifier {
    /// `keys` are base64url uncompressed P-256 public keys; `audience` is our origin
    /// exactly as MollySocket serializes it (`url::Url::origin().unicode_serialization()`).
    pub fn new(keys: &[String], audience: String) -> Result<Self, String> {
        let keys = keys
            .iter()
            .map(|k| {
                let raw = decode_b64url(k).ok_or_else(|| format!("bad VAPID key {k}"))?;
                let vk = VerifyingKey::from_sec1_bytes(&raw)
                    .map_err(|_| format!("bad VAPID key {k}"))?;
                Ok((raw, vk))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self { keys, audience })
    }

    pub fn verify(&self, header: Option<&str>, now: u64) -> bool {
        let Some(rest) = header.and_then(|h| h.strip_prefix("vapid ")) else {
            return false;
        };
        let (mut t, mut k) = (None, None);
        for part in rest.split(',') {
            let part = part.trim();
            if let Some(v) = part.strip_prefix("t=") {
                t = Some(v);
            } else if let Some(v) = part.strip_prefix("k=") {
                k = Some(v);
            }
        }
        let (Some(t), Some(k)) = (t, k.and_then(decode_b64url)) else {
            return false;
        };
        let Some((_, vk)) = self.keys.iter().find(|(raw, _)| *raw == k) else {
            return false;
        };
        let Some(claims) = verify_es256(t, vk) else {
            return false;
        };
        let Ok(c) = serde_json::from_value::<VapidClaims>(claims) else {
            return false;
        };
        c.aud == self.audience && c.exp > now && c.exp <= now + 24 * 3600
    }
}

fn decode_b64url(s: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(s.trim_end_matches('=')).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    // MollySocket's own VAPID test pair (src/vapid.rs): a known answer for key handling.
    const MS_PRIV: &str = "DSqYuWchrB6yIMYJtidvqANeRQic4uWy34afzZRsZnI";
    const MS_PUB: &str =
        "BOniQ9xHBPNY9gnQW4o-16vHqOb40pEIMifyUdFsxAgyzVkFMguxw0QrdbZcq8hRjN2zpeInRvKVPlkzABvuTnI";

    fn ms_header(sk: &SigningKey, aud: &str, exp: u64) -> String {
        // Same shape as jwt_simple's ES256 token in MollySocket.
        let h = URL_SAFE_NO_PAD.encode(r#"{"alg":"ES256","typ":"JWT"}"#);
        let c = URL_SAFE_NO_PAD.encode(
            serde_json::json!({"iat": exp - 4500, "exp": exp, "nbf": exp - 4500, "aud": aud,
                "sub": "https://github.com/mollyim/mollysocket"})
            .to_string(),
        );
        let msg = format!("{h}.{c}");
        let sig: Signature = sk.sign(msg.as_bytes());
        format!(
            "vapid t={msg}.{},k={MS_PUB}",
            URL_SAFE_NO_PAD.encode(sig.to_bytes())
        )
    }

    #[test]
    fn vapid_accepts_mollysocket_key_and_rejects_bad_claims() {
        let sk = SigningKey::from_slice(&URL_SAFE_NO_PAD.decode(MS_PRIV).unwrap()).unwrap();
        let derived = URL_SAFE_NO_PAD.encode(sk.verifying_key().to_sec1_point(false).as_bytes());
        assert_eq!(derived, MS_PUB);

        let aud = "https://push.example.org";
        let v = VapidVerifier::new(&[MS_PUB.to_string()], aud.to_string()).unwrap();
        let now = 1_800_000_000;
        assert!(v.verify(Some(&ms_header(&sk, aud, now + 4500)), now));
        assert!(
            !v.verify(Some(&ms_header(&sk, aud, now - 1)), now),
            "expired"
        );
        assert!(!v.verify(Some(&ms_header(&sk, "https://evil.example", now + 60)), now));
        let other = SigningKey::from_slice(&[7u8; 32]).unwrap();
        assert!(
            !v.verify(Some(&ms_header(&other, aud, now + 60)), now),
            "wrong signer"
        );
        assert!(!v.verify(None, now));
    }

    #[test]
    fn provider_token_cache_refresh_and_rejection_storm() {
        let sk = SigningKey::from_slice(&[9u8; 32]).unwrap();
        let p = ProviderToken::new(sk.clone(), "KEYID12345", "TEAMID1234");
        let (t0, m0) = (1_800_000_000, Instant::now());
        let secs = Duration::from_secs;
        let (g1, a) = p.bearer_at(t0, m0);
        // Reuse is timed by the monotonic clock: a wall clock stepping back does not re-sign.
        assert_eq!(
            p.bearer_at(t0 - 3600, m0 + secs(REFRESH_AFTER_SECS - 1)),
            (g1, a.clone())
        );
        let (g2, b) = p.bearer_at(t0 + REFRESH_AFTER_SECS, m0 + secs(REFRESH_AFTER_SECS));
        assert_ne!(a, b);
        let claims = verify_es256(&b, sk.verifying_key()).unwrap();
        assert_eq!(claims["iss"], "TEAMID1234");
        assert_eq!(claims["iat"], t0 + REFRESH_AFTER_SECS);

        // Regression: 50 concurrent pushes rejected with a young token used to sign 50 new
        // ones. A young token is kept (no retry); a stale generation retries with the new one.
        let m2 = m0 + secs(REFRESH_AFTER_SECS);
        assert!(p.rejected_at(g1, m2), "newer token exists");
        for _ in 0..50 {
            assert!(!p.rejected_at(g2, m2 + secs(60)));
        }
        assert_eq!(p.bearer_at(t0, m2 + secs(60)).0, g2);
        // Once old enough, the first rejection replaces it; the rest reuse the replacement.
        let m3 = m2 + secs(MIN_RESIGN_SECS);
        assert!(p.rejected_at(g2, m3));
        let (g3, _) = p.bearer_at(t0, m3);
        assert!(p.rejected_at(g2, m3));
        assert_eq!(p.bearer_at(t0, m3).0, g3);
    }
}
