// SPDX-License-Identifier: AGPL-3.0-only
//! The push state machine, shared by both apps (iOS `VernamPush.connect`, generalized to FCM
//! and UnifiedPush).
//!
//! The app feeds [`PushEvent`]s to [`Machine::handle`] and does what each [`PushAction`] says:
//! send an HTTP request, create or remove the MollySocket linked device, or stop. After
//! **every** `handle` call it saves [`Machine::state`] (for example as [`PushState::to_json`]
//! in the Keychain or `SignalStore`): each registration and device is in the state from the
//! moment it exists, so a crash never loses one. Calls are sequential: one run at a time, and
//! a trigger event (`Enable`, `Sync`, `Disable`) during a run abandons that run.
//!
//! A connect run:
//! 1. `GET <MollySocket>/discover` (is it a MollySocket at all?).
//! 2. `POST <gateway>/v1/register`, unless the stored registration has the same gateway and
//!    provider (none for UnifiedPush: the distributor's endpoint is the endpoint).
//! 3. The linked device: reused if it was given to this MollySocket; otherwise the replaced
//!    devices are removed first (so a MollySocket that keeps saying `forbidden` cannot fill
//!    the account's device limit), then a new one is created.
//! 4. `POST <MollySocket>/ {uuid, device_id, password, endpoint, ping: true}`.
//!    `forbidden` once: a new registration and a new device, then 4 again.
//! 5. Only after `ok`: delete the replaced gateway registrations (earlier, MollySocket would see
//!    404 and drop the account) and remove the replaced devices. Failures stay listed and are
//!    retried at the next run.

use crate::error::PushError;
use crate::gateway::{
    gateway_delete_request, gateway_register_request, parse_gateway_delete, parse_gateway_register,
    GatewayRegistration, PushProvider,
};
use crate::http::PushRequest;
use crate::mollysocket::{
    mollysocket_connection_request, mollysocket_discover_request, parse_mollysocket_discover,
    parse_mollysocket_status, MollySocketDevice, MollySocketStatus,
};
use serde::{Deserialize, Serialize};

/// A `Sync` re-checks MollySocket at most this often while everything is fine, to learn
/// whether MollySocket dropped the connection (`forbidden` after the endpoint answered 404/410).
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;

/// The servers and token source the user chose.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTarget {
    /// Vernam's hosted MollySocket (only after the consent screen) or the user's own.
    pub hosted: bool,
    pub mollysocket_url: String,
    /// The push-gateway; required for APNs and FCM, unused for UnifiedPush.
    pub gateway_url: Option<String>,
    pub provider: PushProvider,
}

/// Everything the app stores. Push is off when `target` is `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PushState {
    pub target: Option<PushTarget>,
    /// Unix seconds when the user accepted the hosted-push consent screen.
    pub hosted_consent_at: Option<u64>,
    pub registration: Option<GatewayRegistration>,
    pub device: Option<MollySocketDevice>,
    /// Replaced registrations, deleted once MollySocket has the new endpoint.
    pub stale_registrations: Vec<GatewayRegistration>,
    /// Replaced linked devices, removed before the next link and after the next success.
    pub stale_devices: Vec<MollySocketDevice>,
    /// `ok`, or the text of the last error.
    pub last_status: Option<String>,
    /// Unix seconds of the last run's end.
    pub last_check: Option<u64>,
    pub mollysocket_version: Option<String>,
}

impl PushState {
    /// True when the last run ended with MollySocket's `ok`.
    pub fn connected(&self) -> bool {
        self.last_status.as_deref() == Some(MollySocketStatus::Ok.as_str())
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(json: &str) -> Result<Self, PushError> {
        serde_json::from_str(json).map_err(|e| PushError::BadState {
            reason: e.to_string(),
        })
    }
}

/// The credentials of a linked device the app just created (libsignal `PUT /v1/devices/link`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedDevice {
    pub aci: String,
    pub device_id: u32,
    pub password: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushEvent {
    /// The user turned push on, or changed servers. Always runs.
    Enable {
        target: PushTarget,
        now: u64,
    },
    /// The token source reported its token or endpoint (at launch and on every change). Runs
    /// when the token changed, something is left over, the last run failed, or the daily
    /// check is due; otherwise answers `Idle`.
    Sync {
        provider: PushProvider,
        now: u64,
    },
    /// The user turned push off: delete every registration, remove every device this phone
    /// created, clear the state (consent too). Best effort.
    Disable,
    /// The answer to the last `Http` action (any status).
    HttpResponse {
        status: u16,
        body: Vec<u8>,
    },
    /// The last `Http` action did not complete.
    HttpFailed {
        reason: String,
    },
    DeviceLinked {
        device: LinkedDevice,
    },
    /// `not_primary`: this install is a linked device and cannot create one.
    DeviceLinkFailed {
        not_primary: bool,
        reason: String,
    },
    DeviceUnlinked,
    DeviceUnlinkFailed {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PushAction {
    /// Send it (no redirects, no cookies), then feed `HttpResponse` or `HttpFailed`.
    Http { request: PushRequest },
    /// Create the MollySocket linked device from the primary (`fetchesMessages = true`, no
    /// push token, name "MollySocket"), then feed `DeviceLinked` or `DeviceLinkFailed`.
    LinkDevice { mollysocket_url: String },
    /// Remove this linked device (`DELETE /v1/devices/<id>`), then feed `DeviceUnlinked` or
    /// `DeviceUnlinkFailed`.
    UnlinkDevice { device: MollySocketDevice },
    /// Nothing to do.
    Idle,
    /// MollySocket has this phone's endpoint and device.
    Connected { version: String },
    /// Push is off and the state is cleared.
    Disabled,
    /// The run ended with this error; what it created is kept for the next run.
    Stopped { error: PushError },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Pending {
    Discover,
    Register,
    Link,
    Post,
    UnlinkStale(DeviceKey),
    DeleteStale(String),
    DisableDelete,
    DisableUnlink,
}

type DeviceKey = (u32, String);

fn key(d: &MollySocketDevice) -> DeviceKey {
    (d.device_id, d.mollysocket_url.clone())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Discover,
    Prepare,
    Cleanup,
}

#[derive(Debug)]
struct ConnectRun {
    target: PushTarget,
    now: u64,
    phase: Phase,
    version: String,
    relinked: bool,
    /// Stale devices already tried in the current unlink pass.
    tried_unlink: Vec<DeviceKey>,
    /// Stale registrations already tried in the cleanup.
    tried_delete: Vec<String>,
}

#[derive(Debug)]
struct DisableRun {
    registrations: Vec<GatewayRegistration>,
    devices: Vec<MollySocketDevice>,
}

#[derive(Debug)]
enum Run {
    Connect(ConnectRun),
    Disable(DisableRun),
}

#[derive(Debug, Default)]
pub struct Machine {
    state: PushState,
    run: Option<Run>,
    pending: Option<Pending>,
}

impl Machine {
    pub fn new(state: PushState) -> Self {
        Self {
            state,
            run: None,
            pending: None,
        }
    }

    pub fn state(&self) -> &PushState {
        &self.state
    }

    /// True while a run waits for the outcome of an action.
    pub fn busy(&self) -> bool {
        self.run.is_some()
    }

    /// The user tapped "I understand, turn on hosted push".
    pub fn record_hosted_consent(&mut self, now: u64) {
        self.state.hosted_consent_at = Some(now);
    }

    pub fn handle(&mut self, event: PushEvent) -> PushAction {
        match event {
            PushEvent::Enable { target, now } => {
                self.abandon();
                if target.hosted && self.state.hosted_consent_at.is_none() {
                    return PushAction::Stopped {
                        error: PushError::NotConfigured {
                            what: "hosted push consent".into(),
                        },
                    };
                }
                if target.provider.uses_gateway() && target.gateway_url.is_none() {
                    return PushAction::Stopped {
                        error: PushError::NotConfigured {
                            what: "push gateway URL".into(),
                        },
                    };
                }
                self.state.target = Some(target.clone());
                self.start_connect(target, now)
            }
            PushEvent::Sync { provider, now } => {
                self.abandon();
                let Some(mut target) = self.state.target.clone() else {
                    return PushAction::Idle;
                };
                if target.hosted && self.state.hosted_consent_at.is_none() {
                    return PushAction::Idle;
                }
                let registered = self.state.registration.as_ref().map(|r| &r.provider);
                let changed = target.provider != provider
                    || (provider.uses_gateway() && registered != Some(&provider));
                target.provider = provider;
                self.state.target = Some(target.clone());
                let due = self
                    .state
                    .last_check
                    .is_none_or(|t| now.saturating_sub(t) > CHECK_INTERVAL_SECS);
                if changed
                    || due
                    || !self.state.stale_registrations.is_empty()
                    || !self.state.stale_devices.is_empty()
                    || !self.state.connected()
                {
                    self.start_connect(target, now)
                } else {
                    PushAction::Idle
                }
            }
            PushEvent::Disable => {
                self.abandon();
                let s = &self.state;
                let registrations = s
                    .registration
                    .iter()
                    .chain(&s.stale_registrations)
                    .cloned()
                    .collect();
                // Only a device this phone created may be removed by it.
                let devices = s
                    .device
                    .iter()
                    .chain(&s.stale_devices)
                    .filter(|d| d.created_here)
                    .cloned()
                    .collect();
                self.run = Some(Run::Disable(DisableRun {
                    registrations,
                    devices,
                }));
                self.advance()
            }
            outcome => self.outcome(outcome),
        }
    }

    fn abandon(&mut self) {
        self.run = None;
        self.pending = None;
    }

    fn start_connect(&mut self, target: PushTarget, now: u64) -> PushAction {
        self.run = Some(Run::Connect(ConnectRun {
            target,
            now,
            phase: Phase::Discover,
            version: String::new(),
            relinked: false,
            tried_unlink: Vec::new(),
            tried_delete: Vec::new(),
        }));
        self.advance()
    }

    fn wait(&mut self, pending: Pending, action: PushAction) -> PushAction {
        self.pending = Some(pending);
        action
    }

    fn http(&mut self, pending: Pending, request: PushRequest) -> PushAction {
        self.wait(pending, PushAction::Http { request })
    }

    /// The next action of the current run.
    fn advance(&mut self) -> PushAction {
        match self.run.take() {
            None => PushAction::Idle,
            Some(Run::Disable(mut run)) => {
                let action = if let Some(reg) = run.registrations.pop() {
                    self.pending = Some(Pending::DisableDelete);
                    Some(PushAction::Http {
                        request: gateway_delete_request(&reg),
                    })
                } else if let Some(device) = run.devices.pop() {
                    self.pending = Some(Pending::DisableUnlink);
                    Some(PushAction::UnlinkDevice { device })
                } else {
                    None
                };
                match action {
                    Some(a) => {
                        self.run = Some(Run::Disable(run));
                        a
                    }
                    None => {
                        self.state = PushState::default();
                        self.pending = None;
                        PushAction::Disabled
                    }
                }
            }
            Some(Run::Connect(mut run)) => {
                let action = self.advance_connect(&mut run);
                if self.pending.is_some() {
                    self.run = Some(Run::Connect(run));
                }
                action
            }
        }
    }

    fn advance_connect(&mut self, run: &mut ConnectRun) -> PushAction {
        let target = run.target.clone();
        match run.phase {
            Phase::Discover => self.http(
                Pending::Discover,
                mollysocket_discover_request(&target.mollysocket_url),
            ),
            Phase::Prepare => {
                // 2. Gateway registration.
                if let Some(reg) = self.state.registration.take() {
                    let same = target.provider.uses_gateway()
                        && target.gateway_url.as_ref() == Some(&reg.gateway_url)
                        && reg.provider == target.provider;
                    if same {
                        self.state.registration = Some(reg);
                    } else {
                        self.state.stale_registrations.push(reg);
                    }
                }
                if let (true, None, Some(gateway)) = (
                    target.provider.uses_gateway(),
                    &self.state.registration,
                    &target.gateway_url,
                ) {
                    return match gateway_register_request(gateway, &target.provider) {
                        Ok(request) => self.http(Pending::Register, request),
                        Err(e) => self.stop(run, e),
                    };
                }
                // 3. Linked device, given to this MollySocket only.
                if let Some(d) = self.state.device.take() {
                    if d.mollysocket_url == target.mollysocket_url {
                        self.state.device = Some(d);
                    } else {
                        self.state.stale_devices.push(d);
                    }
                }
                let Some(device) = self.state.device.clone() else {
                    if let Some(a) = self.next_unlink(run) {
                        return a;
                    }
                    return self.wait(
                        Pending::Link,
                        PushAction::LinkDevice {
                            mollysocket_url: target.mollysocket_url,
                        },
                    );
                };
                // 4. Hand the credentials and endpoint to MollySocket.
                let endpoint = match (&target.provider, &self.state.registration) {
                    (PushProvider::UnifiedPush { endpoint }, _) => endpoint.clone(),
                    (_, Some(reg)) => reg.endpoint.clone(),
                    (_, None) => {
                        return self.stop(
                            run,
                            PushError::NotConfigured {
                                what: "push gateway registration".into(),
                            },
                        )
                    }
                };
                self.http(
                    Pending::Post,
                    mollysocket_connection_request(
                        &target.mollysocket_url,
                        &device,
                        &endpoint,
                        true,
                    ),
                )
            }
            Phase::Cleanup => {
                // 5. MollySocket has the new endpoint: clean up what it replaced.
                let next = self
                    .state
                    .stale_registrations
                    .iter()
                    .find(|r| !run.tried_delete.iter().any(|id| id == r.id()))
                    .cloned();
                if let Some(reg) = next {
                    run.tried_delete.push(reg.id().to_string());
                    return self.http(
                        Pending::DeleteStale(reg.id().to_string()),
                        gateway_delete_request(&reg),
                    );
                }
                if let Some(a) = self.next_unlink(run) {
                    return a;
                }
                self.pending = None;
                self.state.last_status = Some(MollySocketStatus::Ok.as_str().into());
                self.state.last_check = Some(run.now);
                self.state.mollysocket_version = Some(run.version.clone());
                PushAction::Connected {
                    version: run.version.clone(),
                }
            }
        }
    }

    /// The next replaced device to remove in this pass. A device another install created is
    /// dropped from the list without a call: this phone cannot remove it.
    fn next_unlink(&mut self, run: &mut ConnectRun) -> Option<PushAction> {
        self.state.stale_devices.retain(|d| d.created_here);
        let device = self
            .state
            .stale_devices
            .iter()
            .find(|d| !run.tried_unlink.contains(&key(d)))?
            .clone();
        run.tried_unlink.push(key(&device));
        Some(self.wait(
            Pending::UnlinkStale(key(&device)),
            PushAction::UnlinkDevice { device },
        ))
    }

    fn stop(&mut self, run: &ConnectRun, error: PushError) -> PushAction {
        self.pending = None;
        self.state.last_status = Some(error.to_string());
        self.state.last_check = Some(run.now);
        PushAction::Stopped { error }
    }

    fn outcome(&mut self, event: PushEvent) -> PushAction {
        let pending = self.pending.take();
        match self.run.take() {
            Some(Run::Disable(run)) => {
                self.run = Some(Run::Disable(run));
                match (pending, &event) {
                    // Best effort: every answer and every failure moves on (iOS `disable`).
                    (
                        Some(Pending::DisableDelete),
                        PushEvent::HttpResponse { .. } | PushEvent::HttpFailed { .. },
                    )
                    | (
                        Some(Pending::DisableUnlink),
                        PushEvent::DeviceUnlinked | PushEvent::DeviceUnlinkFailed { .. },
                    ) => self.advance(),
                    _ => self.unexpected(&event),
                }
            }
            Some(Run::Connect(mut run)) => {
                let action = self.connect_outcome(&mut run, pending, event);
                if self.pending.is_some() {
                    self.run = Some(Run::Connect(run));
                }
                action
            }
            None => self.unexpected(&event),
        }
    }

    fn unexpected(&mut self, event: &PushEvent) -> PushAction {
        self.abandon();
        let name = format!("{event:?}");
        let name = name.split([' ', '{', '(']).next().unwrap_or_default();
        PushAction::Stopped {
            error: PushError::Unexpected { event: name.into() },
        }
    }

    fn connect_outcome(
        &mut self,
        run: &mut ConnectRun,
        pending: Option<Pending>,
        event: PushEvent,
    ) -> PushAction {
        use PushEvent as E;
        let Some(pending) = pending else {
            return self.unexpected(&event);
        };
        match (pending, event) {
            (Pending::Discover, E::HttpResponse { status, body }) => {
                match parse_mollysocket_discover(status, &body) {
                    Ok(version) => {
                        run.version = version;
                        run.phase = Phase::Prepare;
                        self.advance_connect(run)
                    }
                    Err(e) => self.stop(run, e),
                }
            }
            (Pending::Register, E::HttpResponse { status, body }) => {
                let gateway = run.target.gateway_url.clone().unwrap_or_default();
                match parse_gateway_register(&gateway, &run.target.provider, status, &body) {
                    Ok(reg) => {
                        self.state.registration = Some(reg);
                        self.advance_connect(run)
                    }
                    Err(e) => self.stop(run, e),
                }
            }
            (Pending::Link, E::DeviceLinked { device }) => {
                self.state.device = Some(MollySocketDevice {
                    aci: device.aci,
                    device_id: device.device_id,
                    password: device.password,
                    mollysocket_url: run.target.mollysocket_url.clone(),
                    created_here: true,
                });
                self.advance_connect(run)
            }
            (
                Pending::Link,
                E::DeviceLinkFailed {
                    not_primary,
                    reason,
                },
            ) => {
                let e = if not_primary {
                    PushError::NotPrimary
                } else {
                    PushError::LinkFailed { reason }
                };
                self.stop(run, e)
            }
            (Pending::UnlinkStale(k), E::DeviceUnlinked) => {
                self.state.stale_devices.retain(|d| key(d) != k);
                self.advance_connect(run)
            }
            (Pending::UnlinkStale(_), E::DeviceUnlinkFailed { .. }) => self.advance_connect(run),
            (Pending::Post, E::HttpResponse { status, body }) => {
                match parse_mollysocket_status(status, &body) {
                    Ok(MollySocketStatus::Ok) => {
                        run.phase = Phase::Cleanup;
                        run.tried_unlink.clear();
                        self.advance_connect(run)
                    }
                    Ok(MollySocketStatus::Forbidden) if !run.relinked => {
                        // MollySocket dropped this connection for good (the endpoint answered
                        // 404/410, or Signal refused the password). Start over with a new
                        // registration and a new linked device.
                        run.relinked = true;
                        run.tried_unlink.clear();
                        if let Some(reg) = self.state.registration.take() {
                            self.state.stale_registrations.push(reg);
                        }
                        if let Some(d) = self.state.device.take() {
                            self.state.stale_devices.push(d);
                        }
                        self.advance_connect(run)
                    }
                    Ok(other) => self.stop(
                        run,
                        PushError::MollySocket {
                            status: other.as_str().into(),
                        },
                    ),
                    Err(e) => self.stop(run, e),
                }
            }
            (Pending::DeleteStale(id), E::HttpResponse { status, .. }) => {
                if parse_gateway_delete(status).is_ok() {
                    self.state.stale_registrations.retain(|r| r.id() != id);
                }
                self.advance_connect(run)
            }
            (Pending::DeleteStale(_), E::HttpFailed { .. }) => self.advance_connect(run),
            (Pending::Discover | Pending::Register | Pending::Post, E::HttpFailed { reason }) => {
                self.stop(run, PushError::Transport { reason })
            }
            (_, event) => self.unexpected(&event),
        }
    }
}
