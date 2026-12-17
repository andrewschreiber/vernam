// SPDX-License-Identifier: AGPL-3.0-only
//! Push (SPEC-v0 section 6, research 15), over `vernam-push`: the one push contract both apps
//! share. Nothing here does I/O. The app sends each [`PushRequest`] (URLSession, OkHttp; no
//! redirects, no cookies), creates and removes the MollySocket linked device with libsignal,
//! and feeds the outcome to [`PushMachine::handle`].
//!
//! * [`PushMachine`]: the state machine. Save `state_json()` after every `handle` call.
//! * Builders and parsers for each request, for tests and for screens that need one call
//!   (`gateway_register_request`, `parse_mollysocket_status`, ...).
//! * [`hosted_consent_text`]: `deploy/hosted/CONSENT.md`, byte for byte.

use std::sync::{Arc, Mutex};

use vernam_push as vp;

/// A server URL or VAPID key the user typed or scanned is not usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Error)]
pub enum PushInputError {
    /// Not an absolute URL with a host, or it has a user, password, query or fragment.
    BadUrl,
    /// Not `https`.
    NotHttps,
    /// Not an 87-character base64url P-256 public key.
    BadVapid,
}

impl std::fmt::Display for PushInputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for PushInputError {}

impl From<vp::InputError> for PushInputError {
    fn from(e: vp::InputError) -> Self {
        match e {
            vp::InputError::BadUrl => Self::BadUrl,
            vp::InputError::NotHttps => Self::NotHttps,
            vp::InputError::BadVapid => Self::BadVapid,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PushService {
    Gateway,
    MollySocket,
}

/// Why a push step failed. `push_error_message(error)` gives the text to show.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum PushError {
    NotConfigured { what: String },
    InvalidUrl { url: String },
    Http { service: PushService, status: u16 },
    BadResponse { service: PushService },
    RateLimited { service: PushService },
    MollySocket { status: String },
    NotPrimary,
    LinkFailed { reason: String },
    Transport { reason: String },
    Unexpected { event: String },
    BadState { reason: String },
}

impl std::fmt::Display for PushError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        vp::PushError::from(self.clone()).fmt(f)
    }
}

impl std::error::Error for PushError {}

fn service_in(s: vp::Service) -> PushService {
    match s {
        vp::Service::Gateway => PushService::Gateway,
        vp::Service::MollySocket => PushService::MollySocket,
    }
}

fn service_out(s: PushService) -> vp::Service {
    match s {
        PushService::Gateway => vp::Service::Gateway,
        PushService::MollySocket => vp::Service::MollySocket,
    }
}

impl From<vp::PushError> for PushError {
    fn from(e: vp::PushError) -> Self {
        use vp::PushError as E;
        match e {
            E::NotConfigured { what } => Self::NotConfigured { what },
            E::InvalidUrl { url } => Self::InvalidUrl { url },
            E::Http { service, status } => Self::Http {
                service: service_in(service),
                status,
            },
            E::BadResponse { service } => Self::BadResponse {
                service: service_in(service),
            },
            E::RateLimited { service } => Self::RateLimited {
                service: service_in(service),
            },
            E::MollySocket { status } => Self::MollySocket { status },
            E::NotPrimary => Self::NotPrimary,
            E::LinkFailed { reason } => Self::LinkFailed { reason },
            E::Transport { reason } => Self::Transport { reason },
            E::Unexpected { event } => Self::Unexpected { event },
            E::BadState { reason } => Self::BadState { reason },
        }
    }
}

impl From<PushError> for vp::PushError {
    fn from(e: PushError) -> Self {
        use PushError as E;
        match e {
            E::NotConfigured { what } => Self::NotConfigured { what },
            E::InvalidUrl { url } => Self::InvalidUrl { url },
            E::Http { service, status } => Self::Http {
                service: service_out(service),
                status,
            },
            E::BadResponse { service } => Self::BadResponse {
                service: service_out(service),
            },
            E::RateLimited { service } => Self::RateLimited {
                service: service_out(service),
            },
            E::MollySocket { status } => Self::MollySocket { status },
            E::NotPrimary => Self::NotPrimary,
            E::LinkFailed { reason } => Self::LinkFailed { reason },
            E::Transport { reason } => Self::Transport { reason },
            E::Unexpected { event } => Self::Unexpected { event },
            E::BadState { reason } => Self::BadState { reason },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PushHttpMethod {
    Get,
    Post,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PushHeader {
    pub name: String,
    pub value: String,
}

/// A request for the app to send: no redirects, no cookies, no cache.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PushRequest {
    pub method: PushHttpMethod,
    pub url: String,
    pub headers: Vec<PushHeader>,
    /// A JSON text, or none.
    pub body: Option<String>,
}

impl From<vp::PushRequest> for PushRequest {
    fn from(r: vp::PushRequest) -> Self {
        Self {
            method: match r.method {
                vp::HttpMethod::Get => PushHttpMethod::Get,
                vp::HttpMethod::Post => PushHttpMethod::Post,
                vp::HttpMethod::Delete => PushHttpMethod::Delete,
            },
            url: r.url,
            headers: r
                .headers
                .into_iter()
                .map(|(name, value)| PushHeader { name, value })
                .collect(),
            body: r.body,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ApnsEnvironment {
    Production,
    Sandbox,
}

/// Where this phone's wake-ups go.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PushProvider {
    /// iOS: the APNs device token (hex), the bundle id, the signing environment.
    Apns {
        token: String,
        topic: String,
        environment: ApnsEnvironment,
    },
    /// Android with Play Services: an FCM token for Vernam's sender, and the package name.
    Fcm { token: String, app_id: String },
    /// Android with a UnifiedPush distributor: its endpoint, with no gateway.
    UnifiedPush { endpoint: String },
}

impl From<PushProvider> for vp::PushProvider {
    fn from(p: PushProvider) -> Self {
        match p {
            PushProvider::Apns {
                token,
                topic,
                environment,
            } => Self::Apns {
                token,
                topic,
                environment: match environment {
                    ApnsEnvironment::Production => vp::ApnsEnvironment::Production,
                    ApnsEnvironment::Sandbox => vp::ApnsEnvironment::Sandbox,
                },
            },
            PushProvider::Fcm { token, app_id } => Self::Fcm { token, app_id },
            PushProvider::UnifiedPush { endpoint } => Self::UnifiedPush { endpoint },
        }
    }
}

impl From<vp::PushProvider> for PushProvider {
    fn from(p: vp::PushProvider) -> Self {
        match p {
            vp::PushProvider::Apns {
                token,
                topic,
                environment,
            } => Self::Apns {
                token,
                topic,
                environment: match environment {
                    vp::ApnsEnvironment::Production => ApnsEnvironment::Production,
                    vp::ApnsEnvironment::Sandbox => ApnsEnvironment::Sandbox,
                },
            },
            vp::PushProvider::Fcm { token, app_id } => Self::Fcm { token, app_id },
            vp::PushProvider::UnifiedPush { endpoint } => Self::UnifiedPush { endpoint },
        }
    }
}

/// One push-gateway registration.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GatewayRegistration {
    pub gateway_url: String,
    /// `https://<gateway>/push/<id>`: what MollySocket posts to.
    pub endpoint: String,
    pub delete_token: String,
    pub provider: PushProvider,
}

impl From<vp::GatewayRegistration> for GatewayRegistration {
    fn from(r: vp::GatewayRegistration) -> Self {
        Self {
            gateway_url: r.gateway_url,
            endpoint: r.endpoint,
            delete_token: r.delete_token,
            provider: r.provider.into(),
        }
    }
}

impl From<GatewayRegistration> for vp::GatewayRegistration {
    fn from(r: GatewayRegistration) -> Self {
        Self {
            gateway_url: r.gateway_url,
            endpoint: r.endpoint,
            delete_token: r.delete_token,
            provider: r.provider.into(),
        }
    }
}

/// The MollySocket linked device's credentials, and the MollySocket they were given to.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MollySocketDevice {
    pub aci: String,
    pub device_id: u32,
    pub password: String,
    pub mollysocket_url: String,
    /// True when this phone (the primary) created the device and may unlink it.
    pub created_here: bool,
}

impl From<vp::MollySocketDevice> for MollySocketDevice {
    fn from(d: vp::MollySocketDevice) -> Self {
        Self {
            aci: d.aci,
            device_id: d.device_id,
            password: d.password,
            mollysocket_url: d.mollysocket_url,
            created_here: d.created_here,
        }
    }
}

impl From<MollySocketDevice> for vp::MollySocketDevice {
    fn from(d: MollySocketDevice) -> Self {
        Self {
            aci: d.aci,
            device_id: d.device_id,
            password: d.password,
            mollysocket_url: d.mollysocket_url,
            created_here: d.created_here,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MollySocketStatus {
    Ok,
    Forbidden,
    InternalError,
    InvalidUuid,
    InvalidEndpoint,
}

impl From<vp::MollySocketStatus> for MollySocketStatus {
    fn from(s: vp::MollySocketStatus) -> Self {
        match s {
            vp::MollySocketStatus::Ok => Self::Ok,
            vp::MollySocketStatus::Forbidden => Self::Forbidden,
            vp::MollySocketStatus::InternalError => Self::InternalError,
            vp::MollySocketStatus::InvalidUuid => Self::InvalidUuid,
            vp::MollySocketStatus::InvalidEndpoint => Self::InvalidEndpoint,
        }
    }
}

/// A scanned `mollysocket://link?...`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MollySocketLink {
    WebServer { vapid: String, url: String },
    AirGapped { vapid: String },
}

/// The servers and token source the user chose.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PushTarget {
    /// Vernam's hosted MollySocket (only after the consent screen) or the user's own.
    pub hosted: bool,
    pub mollysocket_url: String,
    /// Required for APNs and FCM, unused for UnifiedPush.
    pub gateway_url: Option<String>,
    pub provider: PushProvider,
}

impl From<PushTarget> for vp::PushTarget {
    fn from(t: PushTarget) -> Self {
        Self {
            hosted: t.hosted,
            mollysocket_url: t.mollysocket_url,
            gateway_url: t.gateway_url,
            provider: t.provider.into(),
        }
    }
}

impl From<vp::PushTarget> for PushTarget {
    fn from(t: vp::PushTarget) -> Self {
        Self {
            hosted: t.hosted,
            mollysocket_url: t.mollysocket_url,
            gateway_url: t.gateway_url,
            provider: t.provider.into(),
        }
    }
}

/// A read-only view of the stored state, for the settings screen. Persist `state_json()`, not
/// this.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PushState {
    /// `None`: push is off.
    pub target: Option<PushTarget>,
    pub hosted_consent_at: Option<u64>,
    pub registration: Option<GatewayRegistration>,
    pub device: Option<MollySocketDevice>,
    pub stale_registrations: Vec<GatewayRegistration>,
    pub stale_devices: Vec<MollySocketDevice>,
    /// `ok`, or the text of the last error.
    pub last_status: Option<String>,
    pub last_check: Option<u64>,
    pub mollysocket_version: Option<String>,
    /// The last run ended with MollySocket's `ok`.
    pub connected: bool,
}

impl From<&vp::PushState> for PushState {
    fn from(s: &vp::PushState) -> Self {
        Self {
            target: s.target.clone().map(Into::into),
            hosted_consent_at: s.hosted_consent_at,
            registration: s.registration.clone().map(Into::into),
            device: s.device.clone().map(Into::into),
            stale_registrations: s
                .stale_registrations
                .iter()
                .cloned()
                .map(Into::into)
                .collect(),
            stale_devices: s.stale_devices.iter().cloned().map(Into::into).collect(),
            last_status: s.last_status.clone(),
            last_check: s.last_check,
            mollysocket_version: s.mollysocket_version.clone(),
            connected: s.connected(),
        }
    }
}

/// The credentials of the linked device the app just created.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MollySocketCredentials {
    pub aci: String,
    pub device_id: u32,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PushEvent {
    /// The user turned push on or changed servers. Always runs.
    Enable {
        target: PushTarget,
        now: u64,
    },
    /// The token source reported its token or endpoint (at launch and on every change).
    Sync {
        provider: PushProvider,
        now: u64,
    },
    /// The user turned push off.
    Disable,
    HttpResponse {
        status: u16,
        body: Vec<u8>,
    },
    HttpFailed {
        reason: String,
    },
    DeviceLinked {
        device: MollySocketCredentials,
    },
    DeviceLinkFailed {
        not_primary: bool,
        reason: String,
    },
    DeviceUnlinked,
    DeviceUnlinkFailed {
        reason: String,
    },
}

impl From<PushEvent> for vp::PushEvent {
    fn from(e: PushEvent) -> Self {
        match e {
            PushEvent::Enable { target, now } => Self::Enable {
                target: target.into(),
                now,
            },
            PushEvent::Sync { provider, now } => Self::Sync {
                provider: provider.into(),
                now,
            },
            PushEvent::Disable => Self::Disable,
            PushEvent::HttpResponse { status, body } => Self::HttpResponse { status, body },
            PushEvent::HttpFailed { reason } => Self::HttpFailed { reason },
            PushEvent::DeviceLinked { device } => Self::DeviceLinked {
                device: vp::LinkedDevice {
                    aci: device.aci,
                    device_id: device.device_id,
                    password: device.password,
                },
            },
            PushEvent::DeviceLinkFailed {
                not_primary,
                reason,
            } => Self::DeviceLinkFailed {
                not_primary,
                reason,
            },
            PushEvent::DeviceUnlinked => Self::DeviceUnlinked,
            PushEvent::DeviceUnlinkFailed { reason } => Self::DeviceUnlinkFailed { reason },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PushAction {
    /// Send it, then feed `HttpResponse` or `HttpFailed`.
    Http {
        request: PushRequest,
    },
    /// Create the MollySocket linked device, then feed `DeviceLinked` or `DeviceLinkFailed`.
    LinkDevice {
        mollysocket_url: String,
    },
    /// Remove this linked device, then feed `DeviceUnlinked` or `DeviceUnlinkFailed`.
    UnlinkDevice {
        device: MollySocketDevice,
    },
    Idle,
    Connected {
        version: String,
    },
    Disabled,
    Stopped {
        error: PushError,
    },
}

impl From<vp::PushAction> for PushAction {
    fn from(a: vp::PushAction) -> Self {
        match a {
            vp::PushAction::Http { request } => Self::Http {
                request: request.into(),
            },
            vp::PushAction::LinkDevice { mollysocket_url } => Self::LinkDevice { mollysocket_url },
            vp::PushAction::UnlinkDevice { device } => Self::UnlinkDevice {
                device: device.into(),
            },
            vp::PushAction::Idle => Self::Idle,
            vp::PushAction::Connected { version } => Self::Connected { version },
            vp::PushAction::Disabled => Self::Disabled,
            vp::PushAction::Stopped { error } => Self::Stopped {
                error: error.into(),
            },
        }
    }
}

/// The push state machine (`vernam_push::Machine`). Feed events with `handle`, do what each
/// action says, and save `state_json()` after every call. One run at a time.
#[derive(uniffi::Object)]
pub struct PushMachine {
    inner: Mutex<vp::Machine>,
}

#[uniffi::export]
impl PushMachine {
    /// Opens the machine on a stored state (`state_json()` of an earlier run); `None` or an
    /// empty text starts with push off.
    #[uniffi::constructor]
    pub fn new(state_json: Option<String>) -> Result<Arc<Self>, PushError> {
        let state = match state_json.as_deref().map(str::trim) {
            None | Some("") => vp::PushState::default(),
            Some(json) => vp::PushState::from_json(json)?,
        };
        Ok(Arc::new(Self {
            inner: Mutex::new(vp::Machine::new(state)),
        }))
    }

    pub fn handle(&self, event: PushEvent) -> PushAction {
        match self.inner.lock() {
            Ok(mut m) => m.handle(event.into()).into(),
            Err(_) => PushAction::Stopped {
                error: PushError::Unexpected {
                    event: "a previous call panicked; reopen the machine".into(),
                },
            },
        }
    }

    /// The user tapped "I understand, turn on hosted push" (Unix seconds).
    pub fn record_hosted_consent(&self, now: u64) {
        if let Ok(mut m) = self.inner.lock() {
            m.record_hosted_consent(now);
        }
    }

    pub fn state(&self) -> PushState {
        match self.inner.lock() {
            Ok(m) => m.state().into(),
            Err(e) => e.into_inner().state().into(),
        }
    }

    /// The state to store (it holds the linked device's password: Keychain or encrypted store
    /// only, never backed up).
    pub fn state_json(&self) -> String {
        match self.inner.lock() {
            Ok(m) => m.state().to_json(),
            Err(e) => e.into_inner().state().to_json(),
        }
    }

    /// True while a run waits for the outcome of an action.
    pub fn is_busy(&self) -> bool {
        self.inner.lock().map(|m| m.busy()).unwrap_or(false)
    }
}

/// The text to show for a push error (the iOS client's wording).
#[uniffi::export]
pub fn push_error_message(error: PushError) -> String {
    error.to_string()
}

/// A `Sync` re-checks MollySocket at most this often while everything is fine.
#[uniffi::export]
pub fn push_check_interval_secs() -> u64 {
    vp::CHECK_INTERVAL_SECS
}

/// Checks a typed or scanned server URL and returns it trimmed, without one trailing `/`.
/// `allow_insecure_localhost`: also `http://localhost` and `http://127.0.0.1` (debug builds).
#[uniffi::export]
pub fn push_parse_server_url(
    text: String,
    allow_insecure_localhost: bool,
) -> Result<String, PushInputError> {
    Ok(vp::parse_server_url(&text, allow_insecure_localhost)?)
}

/// True when `mollysocket_url` names the hosted MollySocket's host (any spelling).
#[uniffi::export]
pub fn push_is_hosted(mollysocket_url: String, hosted_url: String) -> bool {
    vp::is_hosted(&mollysocket_url, &hosted_url)
}

/// True for an unparsable URL or a reserved `.example` host (a placeholder hosted URL).
#[uniffi::export]
pub fn push_is_placeholder(url: String) -> bool {
    vp::is_placeholder(&url)
}

/// `mollysocket://link?vapid=..&type=webserver&url=..` for a typed URL and VAPID key.
#[uniffi::export]
pub fn mollysocket_link(url: String, vapid: String) -> Result<String, PushInputError> {
    Ok(vp::mollysocket_link(&url, &vapid)?)
}

/// Parses a scanned MollySocket link; `None` when it is not a valid one.
#[uniffi::export]
pub fn parse_mollysocket_link(text: String) -> Option<MollySocketLink> {
    vp::parse_mollysocket_link(&text).map(|l| match l {
        vp::MollySocketLink::WebServer { vapid, url } => MollySocketLink::WebServer { vapid, url },
        vp::MollySocketLink::AirGapped { vapid } => MollySocketLink::AirGapped { vapid },
    })
}

/// The hosted-push consent text, `deploy/hosted/CONSENT.md` byte for byte. Show the part
/// after the first `---` line; the last line gives the three buttons.
#[uniffi::export]
pub fn hosted_consent_text() -> String {
    vp::HOSTED_CONSENT.to_string()
}

/// Lowercase hex SHA-256 of [`hosted_consent_text`].
#[uniffi::export]
pub fn hosted_consent_sha256() -> String {
    vp::hosted_consent_sha256()
}

/// `POST <gateway>/v1/register` for an APNs or FCM provider.
#[uniffi::export]
pub fn gateway_register_request(
    gateway_url: String,
    provider: PushProvider,
) -> Result<PushRequest, PushError> {
    Ok(vp::gateway_register_request(&gateway_url, &provider.into())?.into())
}

/// Reads the answer to `gateway_register_request`.
#[uniffi::export]
pub fn parse_gateway_register(
    gateway_url: String,
    provider: PushProvider,
    status: u16,
    body: Vec<u8>,
) -> Result<GatewayRegistration, PushError> {
    Ok(vp::parse_gateway_register(&gateway_url, &provider.into(), status, &body)?.into())
}

/// `DELETE <gateway>/v1/register/<id>` with the delete token.
#[uniffi::export]
pub fn gateway_delete_request(registration: GatewayRegistration) -> PushRequest {
    vp::gateway_delete_request(&registration.into()).into()
}

/// 200/204 deleted, 404/410 already gone: all fine.
#[uniffi::export]
pub fn parse_gateway_delete(status: u16) -> Result<(), PushError> {
    Ok(vp::parse_gateway_delete(status)?)
}

/// `GET <MollySocket>/discover`.
#[uniffi::export]
pub fn mollysocket_discover_request(url: String) -> PushRequest {
    vp::mollysocket_discover_request(&url).into()
}

/// The MollySocket version in a `/discover` answer.
#[uniffi::export]
pub fn parse_mollysocket_discover(status: u16, body: Vec<u8>) -> Result<String, PushError> {
    Ok(vp::parse_mollysocket_discover(status, &body)?)
}

/// `POST <MollySocket>/ {uuid, device_id, password, endpoint, ping}`.
#[uniffi::export]
pub fn mollysocket_connection_request(
    url: String,
    device: MollySocketDevice,
    endpoint: String,
    ping: bool,
) -> PushRequest {
    vp::mollysocket_connection_request(&url, &device.into(), &endpoint, ping).into()
}

/// The status in MollySocket's answer to a connection.
#[uniffi::export]
pub fn parse_mollysocket_status(
    status: u16,
    body: Vec<u8>,
) -> Result<MollySocketStatus, PushError> {
    Ok(vp::parse_mollysocket_status(status, &body)?.into())
}
