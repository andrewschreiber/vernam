// SPDX-License-Identifier: AGPL-3.0-only
//! vernam-push: the push client contract, written once for the iOS and Android apps
//! (docs/research/15-push-architecture-2026-12-09.md, section 4 item 4).
//!
//! ```text
//! Signal server <-wss- MollySocket --POST <endpoint>--> push-gateway --> APNs | FCM
//!                                                  \--> UnifiedPush distributor (Android)
//! ```
//!
//! The crate builds and parses every request the apps make for push, and decides what to do
//! next. It does no I/O: the app sends each [`PushRequest`] with its own HTTP stack
//! (URLSession, OkHttp), creates and removes the MollySocket linked device with libsignal, and
//! feeds the outcome back.
//!
//! * [`urls`]: the https-only server URL check and the hosted-host compare.
//! * [`link`]: `mollysocket://link?...` (MollySocket's QR code) build and parse.
//! * [`gateway`]: push-gateway `POST /v1/register` (APNs or FCM) and `DELETE /v1/register/<id>`.
//! * [`mollysocket`]: MollySocket `GET /discover` and `POST /` (the connection).
//! * [`machine`]: the state machine (off, self-hosted, hosted; forbidden then relink).
//! * [`consent`]: the hosted-push consent text, `deploy/hosted/CONSENT.md`, byte for byte.
//!
//! The behaviour matches the iOS client as of `vernam-ios` branch `vernam` 2026-12-09
//! (`SignalServiceKit/Vernam/Push/`), with the differences listed in the README.

pub mod consent;
pub mod error;
pub mod gateway;
pub mod http;
pub mod link;
pub mod machine;
pub mod mollysocket;
pub mod urls;

pub use consent::{hosted_consent_sha256, HOSTED_CONSENT};
pub use error::{InputError, PushError, Service};
pub use gateway::{
    gateway_delete_request, gateway_register_request, parse_gateway_delete, parse_gateway_register,
    ApnsEnvironment, GatewayRegistration, PushProvider,
};
pub use http::{HttpMethod, PushRequest};
pub use link::{mollysocket_link, parse_mollysocket_link, MollySocketLink};
pub use machine::{
    LinkedDevice, Machine, PushAction, PushEvent, PushState, PushTarget, CHECK_INTERVAL_SECS,
};
pub use mollysocket::{
    mollysocket_connection_request, mollysocket_discover_request, parse_mollysocket_discover,
    parse_mollysocket_status, MollySocketDevice, MollySocketStatus,
};
pub use urls::{is_hosted, is_placeholder, parse_server_url};
