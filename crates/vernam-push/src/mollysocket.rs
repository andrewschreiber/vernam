// SPDX-License-Identifier: AGPL-3.0-only
//! MollySocket's web API (`mollyim/mollysocket` `src/server/web.rs`): `GET /discover` and
//! `POST /` with the linked device's credentials and the push endpoint.

use crate::error::{PushError, Service};
use crate::http::{join, HttpMethod, PushRequest};
use serde::{Deserialize, Serialize};

/// MollySocket's answer to a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MollySocketStatus {
    Ok,
    /// MollySocket dropped this connection for good: the endpoint answered 403/404/410, or
    /// Signal refused the device password. Needs a new endpoint and a new linked device.
    Forbidden,
    InternalError,
    /// The account is not in MollySocket's `allowed_uuids`.
    InvalidUuid,
    /// The endpoint is not in MollySocket's `allowed_endpoints`.
    InvalidEndpoint,
}

impl MollySocketStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MollySocketStatus::Ok => "ok",
            MollySocketStatus::Forbidden => "forbidden",
            MollySocketStatus::InternalError => "internal_error",
            MollySocketStatus::InvalidUuid => "invalid_uuid",
            MollySocketStatus::InvalidEndpoint => "invalid_endpoint",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "ok" => Self::Ok,
            "forbidden" => Self::Forbidden,
            "internal_error" => Self::InternalError,
            "invalid_uuid" => Self::InvalidUuid,
            "invalid_endpoint" => Self::InvalidEndpoint,
            _ => return None,
        })
    }
}

/// The MollySocket linked device's credentials, and the MollySocket they were given to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MollySocketDevice {
    /// The account's ACI (the `uuid` MollySocket logs in with).
    pub aci: String,
    pub device_id: u32,
    pub password: String,
    pub mollysocket_url: String,
    /// True when this phone (the primary) created the device and may unlink it.
    pub created_here: bool,
}

/// `GET <url>/discover`: JSON for every User-Agent (`GET /` answers HTML unless the agent
/// says Signal-Android).
pub fn mollysocket_discover_request(url: &str) -> PushRequest {
    PushRequest::new(HttpMethod::Get, join(url, "/discover"))
}

#[derive(Deserialize)]
struct Answer {
    mollysocket: Inner,
}

#[derive(Deserialize)]
struct Inner {
    status: Option<String>,
    version: Option<String>,
}

/// 200 `{"mollysocket":{"version":...}}` gives the version.
pub fn parse_mollysocket_discover(status: u16, body: &[u8]) -> Result<String, PushError> {
    let service = Service::MollySocket;
    if status != 200 {
        return Err(PushError::Http { service, status });
    }
    serde_json::from_slice::<Answer>(body)
        .ok()
        .and_then(|a| a.mollysocket.version)
        .ok_or(PushError::BadResponse { service })
}

/// MollySocket's `ConnectionData`.
#[derive(Serialize)]
struct ConnectionBody<'a> {
    uuid: &'a str,
    device_id: u32,
    password: &'a str,
    endpoint: &'a str,
    ping: bool,
}

/// `POST <url>/` `{uuid, device_id, password, endpoint, ping}`. `ping: true` makes MollySocket
/// post `{"test":true}` to the endpoint (the gateway shows nothing for it).
pub fn mollysocket_connection_request(
    url: &str,
    device: &MollySocketDevice,
    endpoint: &str,
    ping: bool,
) -> PushRequest {
    PushRequest::new(HttpMethod::Post, join(url, "/")).json(&ConnectionBody {
        uuid: &device.aci,
        device_id: device.device_id,
        password: &device.password,
        endpoint,
        ping,
    })
}

/// The status in `{"mollysocket":{"status":...}}`, whatever the HTTP status. No readable
/// status: `Http` for a non-200 answer, else `BadResponse`. An unknown status: `MollySocket`.
pub fn parse_mollysocket_status(status: u16, body: &[u8]) -> Result<MollySocketStatus, PushError> {
    let service = Service::MollySocket;
    let Some(raw) = serde_json::from_slice::<Answer>(body)
        .ok()
        .and_then(|a| a.mollysocket.status)
    else {
        return Err(if status != 200 {
            PushError::Http { service, status }
        } else {
            PushError::BadResponse { service }
        });
    };
    MollySocketStatus::parse(&raw).ok_or(PushError::MollySocket { status: raw })
}
