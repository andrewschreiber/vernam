// SPDX-License-Identifier: AGPL-3.0-only
//! push-gateway registration (`services/push-gateway`): `POST /v1/register` gives the
//! endpoint MollySocket posts to; `DELETE /v1/register/<id>` removes it.

use crate::error::{PushError, Service};
use crate::http::{join, HttpMethod, PushRequest};
use serde::{Deserialize, Serialize};
use url::Url;

/// The APNs environment the build was signed for (APNs refuses a mismatch).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApnsEnvironment {
    Production,
    Sandbox,
}

impl ApnsEnvironment {
    pub fn as_str(self) -> &'static str {
        match self {
            ApnsEnvironment::Production => "production",
            ApnsEnvironment::Sandbox => "sandbox",
        }
    }
}

/// Where this phone's wake-ups go: the token source of each platform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PushProvider {
    /// iOS: the APNs device token (hex), the app's bundle id, the signing environment.
    Apns {
        token: String,
        topic: String,
        environment: ApnsEnvironment,
    },
    /// Android with Play Services: an FCM token for Vernam's own sender, and the package name.
    Fcm { token: String, app_id: String },
    /// Android with a UnifiedPush distributor: its endpoint goes to MollySocket directly, with
    /// no gateway.
    UnifiedPush { endpoint: String },
}

impl PushProvider {
    /// True for the providers that go through push-gateway (APNs and FCM).
    pub fn uses_gateway(&self) -> bool {
        !matches!(self, PushProvider::UnifiedPush { .. })
    }
}

/// One push-gateway registration: what was registered and the answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GatewayRegistration {
    pub gateway_url: String,
    /// `https://<gateway>/push/<id>`: what MollySocket posts to.
    pub endpoint: String,
    pub delete_token: String,
    pub provider: PushProvider,
}

impl GatewayRegistration {
    /// The `<id>` of the endpoint, for `DELETE /v1/register/<id>`.
    pub fn id(&self) -> &str {
        self.endpoint
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or_default()
    }
}

#[derive(Serialize)]
struct ApnsBody<'a> {
    apns_token: &'a str,
    topic: &'a str,
    environment: &'a str,
}

#[derive(Serialize)]
struct FcmBody<'a> {
    fcm_token: &'a str,
    app_id: &'a str,
}

/// `POST <gateway>/v1/register` with `{apns_token, topic, environment}` or
/// `{fcm_token, app_id}`. A UnifiedPush provider has no gateway: `NotConfigured`.
pub fn gateway_register_request(
    gateway_url: &str,
    provider: &PushProvider,
) -> Result<PushRequest, PushError> {
    let req = PushRequest::new(HttpMethod::Post, join(gateway_url, "/v1/register"));
    Ok(match provider {
        PushProvider::Apns {
            token,
            topic,
            environment,
        } => req.json(&ApnsBody {
            apns_token: token,
            topic,
            environment: environment.as_str(),
        }),
        PushProvider::Fcm { token, app_id } => req.json(&FcmBody {
            fcm_token: token,
            app_id,
        }),
        PushProvider::UnifiedPush { .. } => {
            return Err(PushError::NotConfigured {
                what: "a push gateway (UnifiedPush posts to the distributor directly)".into(),
            })
        }
    })
}

#[derive(Deserialize)]
struct RegisterAnswer {
    endpoint: String,
    delete_token: String,
}

/// The `/push/<id>` endpoint is on the gateway's own scheme and host: it is what MollySocket
/// will post to, and MollySocket's `allowed_endpoints` names that origin.
fn endpoint_ok(endpoint: &str, gateway_url: &str) -> bool {
    let (Ok(e), Ok(g)) = (Url::parse(endpoint), Url::parse(gateway_url)) else {
        return false;
    };
    let mut segs: Vec<&str> = e.path_segments().map(|s| s.collect()).unwrap_or_default();
    if segs.last() == Some(&"") {
        segs.pop();
    }
    e.scheme() == g.scheme()
        && e.host_str().map(str::to_ascii_lowercase) == g.host_str().map(str::to_ascii_lowercase)
        && segs.len() >= 2
        && segs[segs.len() - 2] == "push"
        && !segs[segs.len() - 1].is_empty()
}

/// 200 or 201 `{endpoint, delete_token}` gives the registration; 429 `RateLimited`; any
/// other status `Http`; an unreadable answer or a foreign endpoint `BadResponse`.
pub fn parse_gateway_register(
    gateway_url: &str,
    provider: &PushProvider,
    status: u16,
    body: &[u8],
) -> Result<GatewayRegistration, PushError> {
    let service = Service::Gateway;
    match status {
        200 | 201 => {
            let answer: RegisterAnswer =
                serde_json::from_slice(body).map_err(|_| PushError::BadResponse { service })?;
            if !endpoint_ok(&answer.endpoint, gateway_url) || answer.delete_token.is_empty() {
                return Err(PushError::BadResponse { service });
            }
            Ok(GatewayRegistration {
                gateway_url: gateway_url.into(),
                endpoint: answer.endpoint,
                delete_token: answer.delete_token,
                provider: provider.clone(),
            })
        }
        429 => Err(PushError::RateLimited { service }),
        _ => Err(PushError::Http { service, status }),
    }
}

/// `DELETE <gateway>/v1/register/<id>` with `Authorization: Bearer <delete_token>`.
pub fn gateway_delete_request(registration: &GatewayRegistration) -> PushRequest {
    PushRequest::new(
        HttpMethod::Delete,
        join(
            &registration.gateway_url,
            &format!("/v1/register/{}", registration.id()),
        ),
    )
    .header(
        "Authorization",
        format!("Bearer {}", registration.delete_token),
    )
}

/// 200 or 204 deleted; 404 and 410 mean it is already gone, which is the goal too.
pub fn parse_gateway_delete(status: u16) -> Result<(), PushError> {
    let service = Service::Gateway;
    match status {
        200 | 204 | 404 | 410 => Ok(()),
        429 => Err(PushError::RateLimited { service }),
        _ => Err(PushError::Http { service, status }),
    }
}
