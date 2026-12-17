// SPDX-License-Identifier: AGPL-3.0-only
//! Errors. The `Display` text is short and safe to show; it is the iOS `VernamPushError`
//! description word for word.

use serde::{Deserialize, Serialize};
use std::fmt;

/// The server an error came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Service {
    Gateway,
    MollySocket,
}

impl fmt::Display for Service {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Service::Gateway => "Push gateway",
            Service::MollySocket => "MollySocket",
        })
    }
}

/// Why a push step failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PushError {
    /// A setting the step needs is missing (a gateway URL, the hosted consent...).
    NotConfigured {
        what: String,
    },
    InvalidUrl {
        url: String,
    },
    /// An HTTP status the step does not accept.
    Http {
        service: Service,
        status: u16,
    },
    /// An answer that is not the documented JSON.
    BadResponse {
        service: Service,
    },
    RateLimited {
        service: Service,
    },
    /// MollySocket answered a status other than `ok` (after the one relink for `forbidden`).
    MollySocket {
        status: String,
    },
    /// Only the primary can create the MollySocket device (reported by the app).
    NotPrimary,
    /// Creating the MollySocket device failed (reported by the app).
    LinkFailed {
        reason: String,
    },
    /// The request did not complete: no network, TLS, timeout (reported by the app).
    Transport {
        reason: String,
    },
    /// The app fed an event the machine was not waiting for.
    Unexpected {
        event: String,
    },
    /// A stored push state that does not parse.
    BadState {
        reason: String,
    },
}

impl fmt::Display for PushError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PushError::NotConfigured { what } => write!(f, "Not configured: {what}"),
            PushError::InvalidUrl { url } => write!(f, "Invalid URL: {url}"),
            PushError::Http { service, status } => write!(f, "{service} answered HTTP {status}"),
            PushError::BadResponse { service } => {
                write!(f, "{service} sent an answer Vernam cannot read")
            }
            PushError::RateLimited { service } => {
                write!(f, "{service} is rate limiting; try again later")
            }
            PushError::MollySocket { status } => {
                write!(f, "MollySocket refused the connection: {status}")
            }
            PushError::NotPrimary => f.write_str(
                "Only the primary device can create the MollySocket device. Link MollySocket \
                 from your primary device.",
            ),
            PushError::LinkFailed { reason } => {
                write!(f, "Could not create the MollySocket device: {reason}")
            }
            PushError::Transport { reason } => write!(f, "Network error: {reason}"),
            PushError::Unexpected { event } => write!(f, "Unexpected push event: {event}"),
            PushError::BadState { reason } => write!(f, "Stored push state unreadable: {reason}"),
        }
    }
}

impl std::error::Error for PushError {}

/// A server URL or VAPID key the user typed or scanned is not usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    /// Not an absolute URL with a host, or it has a user, password, query or fragment.
    BadUrl,
    /// Not `https` (MollySocket receives the linked-device password over it).
    NotHttps,
    /// Not an 87-character base64url P-256 public key.
    BadVapid,
}

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            InputError::BadUrl => "not a valid server URL",
            InputError::NotHttps => "the server URL must start with https://",
            InputError::BadVapid => "not a valid VAPID public key",
        })
    }
}

impl std::error::Error for InputError {}
