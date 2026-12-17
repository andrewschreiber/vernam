// SPDX-License-Identifier: AGPL-3.0-only
//! The state machine table: each test feeds the events an app would feed and checks every
//! action, against the iOS `VernamPush.connect` / `apnsTokenDidSync` / `disable` behaviour.

use serde_json::{json, Value};
use vernam_push::*;

const MS: &str = "https://molly.example.org";
const MS2: &str = "https://molly2.example.org";
const GW: &str = "https://push.example.org";
const ACI: &str = "9d0652a3-dcc3-4d11-975f-74d61598733f";
const T0: u64 = 1_800_000_000;

fn apns(token: &str) -> PushProvider {
    PushProvider::Apns {
        token: token.repeat(32),
        topic: "chat.vernam.signal".into(),
        environment: ApnsEnvironment::Sandbox,
    }
}

fn target(provider: PushProvider) -> PushTarget {
    PushTarget {
        hosted: false,
        mollysocket_url: MS.into(),
        gateway_url: provider.uses_gateway().then(|| GW.into()),
        provider,
    }
}

fn http(status: u16, body: Value) -> PushEvent {
    PushEvent::HttpResponse {
        status,
        body: body.to_string().into_bytes(),
    }
}

fn discovered() -> PushEvent {
    http(200, json!({"mollysocket": {"version": "1.7.1"}}))
}

fn registered(id: &str) -> PushEvent {
    http(
        201,
        json!({"endpoint": format!("{GW}/push/{id}"), "delete_token": format!("del-{id}")}),
    )
}

fn status(s: &str) -> PushEvent {
    http(
        200,
        json!({"mollysocket": {"status": s, "version": "1.7.1"}}),
    )
}

fn linked(id: u32) -> PushEvent {
    PushEvent::DeviceLinked {
        device: LinkedDevice {
            aci: ACI.into(),
            device_id: id,
            password: format!("pw{id}"),
        },
    }
}

/// The request of an `Http` action, checked against method and URL.
#[track_caller]
fn req(a: PushAction, method: &str, url: &str) -> PushRequest {
    match a {
        PushAction::Http { request } => {
            assert_eq!(
                (request.method.as_str(), request.url.as_str()),
                (method, url)
            );
            request
        }
        other => panic!("expected {method} {url}, got {other:?}"),
    }
}

fn body(r: &PushRequest) -> Value {
    serde_json::from_str(r.body.as_deref().unwrap()).unwrap()
}

#[track_caller]
fn link(a: PushAction, url: &str) {
    assert_eq!(
        a,
        PushAction::LinkDevice {
            mollysocket_url: url.into()
        }
    );
}

#[track_caller]
fn unlink(a: PushAction, id: u32) {
    match a {
        PushAction::UnlinkDevice { device } => assert_eq!(device.device_id, id),
        other => panic!("expected unlink {id}, got {other:?}"),
    }
}

#[track_caller]
fn connected(a: PushAction) {
    assert_eq!(
        a,
        PushAction::Connected {
            version: "1.7.1".into()
        }
    );
}

/// A fresh enable through to `Connected`: registration `r1`, device 2.
fn enabled() -> Machine {
    let mut m = Machine::default();
    let a = m.handle(PushEvent::Enable {
        target: target(apns("a")),
        now: T0,
    });
    req(a, "GET", "https://molly.example.org/discover");
    let r = req(
        m.handle(discovered()),
        "POST",
        "https://push.example.org/v1/register",
    );
    assert_eq!(body(&r)["apns_token"], "a".repeat(32));
    link(m.handle(registered("r1")), MS);
    let r = req(m.handle(linked(2)), "POST", "https://molly.example.org/");
    assert_eq!(
        body(&r),
        json!({"uuid": ACI, "device_id": 2, "password": "pw2",
            "endpoint": "https://push.example.org/push/r1", "ping": true})
    );
    connected(m.handle(status("ok")));
    let s = m.state();
    assert!(s.connected());
    assert_eq!(s.last_check, Some(T0));
    assert_eq!(s.mollysocket_version.as_deref(), Some("1.7.1"));
    assert!(s.device.as_ref().unwrap().created_here);
    assert!(!m.busy());
    m
}

#[test]
fn enable_registers_links_and_posts_once() {
    enabled();
}

#[test]
fn sync_is_idle_until_the_daily_check_or_a_token_change() {
    let mut m = enabled();
    let sync = |now| PushEvent::Sync {
        provider: apns("a"),
        now,
    };
    assert_eq!(m.handle(sync(T0 + 60)), PushAction::Idle);
    assert_eq!(m.handle(sync(T0 + CHECK_INTERVAL_SECS)), PushAction::Idle);

    // The daily check re-posts the same connection: no new registration, no new device.
    req(
        m.handle(sync(T0 + CHECK_INTERVAL_SECS + 1)),
        "GET",
        "https://molly.example.org/discover",
    );
    let r = req(m.handle(discovered()), "POST", "https://molly.example.org/");
    assert_eq!(body(&r)["endpoint"], "https://push.example.org/push/r1");
    connected(m.handle(status("ok")));

    // A new token: a new registration, posted before the old one is deleted (note 11 of the
    // gateway README: deleting first would make MollySocket see 404 and drop the account).
    let now = T0 + CHECK_INTERVAL_SECS + 2;
    req(
        m.handle(PushEvent::Sync {
            provider: apns("b"),
            now,
        }),
        "GET",
        "https://molly.example.org/discover",
    );
    let r = req(
        m.handle(discovered()),
        "POST",
        "https://push.example.org/v1/register",
    );
    assert_eq!(body(&r)["apns_token"], "b".repeat(32));
    let r = req(
        m.handle(registered("r2")),
        "POST",
        "https://molly.example.org/",
    );
    assert_eq!(body(&r)["endpoint"], "https://push.example.org/push/r2");
    assert_eq!(
        m.state().stale_registrations.len(),
        1,
        "old row kept until ok"
    );
    let r = req(
        m.handle(status("ok")),
        "DELETE",
        "https://push.example.org/v1/register/r1",
    );
    assert_eq!(
        r.headers,
        [("Authorization".into(), "Bearer del-r1".into())]
    );
    connected(m.handle(http(204, Value::Null)));
    assert!(m.state().stale_registrations.is_empty());
    assert_eq!(m.state().registration.as_ref().unwrap().id(), "r2");
}

#[test]
fn forbidden_relinks_once_with_a_new_registration_and_device() {
    let mut m = enabled();
    let now = T0 + CHECK_INTERVAL_SECS + 1;
    req(
        m.handle(PushEvent::Sync {
            provider: apns("a"),
            now,
        }),
        "GET",
        "https://molly.example.org/discover",
    );
    req(m.handle(discovered()), "POST", "https://molly.example.org/");
    // forbidden: new registration, then the old device goes before the new link.
    req(
        m.handle(status("forbidden")),
        "POST",
        "https://push.example.org/v1/register",
    );
    unlink(m.handle(registered("r2")), 2);
    link(m.handle(PushEvent::DeviceUnlinked), MS);
    let r = req(m.handle(linked(3)), "POST", "https://molly.example.org/");
    assert_eq!(body(&r)["device_id"], 3);
    assert_eq!(body(&r)["endpoint"], "https://push.example.org/push/r2");
    req(
        m.handle(status("ok")),
        "DELETE",
        "https://push.example.org/v1/register/r1",
    );
    connected(m.handle(http(404, Value::Null)));
    let s = m.state();
    assert!(s.stale_devices.is_empty() && s.stale_registrations.is_empty());
    assert_eq!(s.device.as_ref().unwrap().device_id, 3);
}

#[test]
fn forbidden_twice_stops_and_keeps_what_it_made() {
    let mut m = enabled();
    let now = T0 + CHECK_INTERVAL_SECS + 1;
    m.handle(PushEvent::Sync {
        provider: apns("a"),
        now,
    });
    m.handle(discovered());
    m.handle(status("forbidden"));
    m.handle(registered("r2"));
    // The old device cannot be removed now: kept, and the link goes ahead.
    link(
        m.handle(PushEvent::DeviceUnlinkFailed {
            reason: "offline".into(),
        }),
        MS,
    );
    m.handle(linked(3));
    let a = m.handle(status("forbidden"));
    assert_eq!(
        a,
        PushAction::Stopped {
            error: PushError::MollySocket {
                status: "forbidden".into()
            }
        }
    );
    let s = m.state();
    assert_eq!(
        s.last_status.as_deref(),
        Some("MollySocket refused the connection: forbidden")
    );
    assert_eq!(s.registration.as_ref().unwrap().id(), "r2");
    assert_eq!(s.device.as_ref().unwrap().device_id, 3);
    assert_eq!(s.stale_registrations.len(), 1);
    assert_eq!(s.stale_devices.len(), 1);

    // The next sync runs (the last run failed) and retries the leftovers after `ok`.
    req(
        m.handle(PushEvent::Sync {
            provider: apns("a"),
            now: now + 1,
        }),
        "GET",
        "https://molly.example.org/discover",
    );
    req(m.handle(discovered()), "POST", "https://molly.example.org/");
    req(
        m.handle(status("ok")),
        "DELETE",
        "https://push.example.org/v1/register/r1",
    );
    // A failed delete stays listed; the stale device is retried after it.
    unlink(
        m.handle(PushEvent::HttpFailed {
            reason: "timeout".into(),
        }),
        2,
    );
    connected(m.handle(PushEvent::DeviceUnlinked));
    assert_eq!(m.state().stale_registrations.len(), 1);
    assert!(m.state().stale_devices.is_empty());
    // Leftovers make the next sync run even inside the daily interval.
    assert!(matches!(
        m.handle(PushEvent::Sync {
            provider: apns("a"),
            now: now + 2
        }),
        PushAction::Http { .. }
    ));
}

#[test]
fn a_new_mollysocket_gets_a_new_device_and_the_old_one_goes_first() {
    let mut m = enabled();
    let mut t = target(apns("a"));
    t.mollysocket_url = MS2.into();
    req(
        m.handle(PushEvent::Enable {
            target: t,
            now: T0 + 5,
        }),
        "GET",
        "https://molly2.example.org/discover",
    );
    // Same gateway and token: the registration is kept; the device is not.
    unlink(m.handle(discovered()), 2);
    link(m.handle(PushEvent::DeviceUnlinked), MS2);
    let r = req(m.handle(linked(4)), "POST", "https://molly2.example.org/");
    assert_eq!(body(&r)["endpoint"], "https://push.example.org/push/r1");
    connected(m.handle(status("ok")));
}

#[test]
fn errors_stop_the_run_and_are_recorded() {
    let mut m = Machine::default();
    m.handle(PushEvent::Enable {
        target: target(apns("a")),
        now: T0,
    });
    let a = m.handle(PushEvent::HttpFailed {
        reason: "offline".into(),
    });
    assert_eq!(
        a,
        PushAction::Stopped {
            error: PushError::Transport {
                reason: "offline".into()
            }
        }
    );
    assert_eq!(
        m.state().last_status.as_deref(),
        Some("Network error: offline")
    );
    assert!(
        m.state().target.is_some(),
        "a failed enable is retried at the next sync"
    );

    m.handle(PushEvent::Sync {
        provider: apns("a"),
        now: T0 + 1,
    });
    m.handle(discovered());
    let a = m.handle(http(429, json!({"error": "rate limited"})));
    assert_eq!(
        a,
        PushAction::Stopped {
            error: PushError::RateLimited {
                service: Service::Gateway
            }
        }
    );
    m.handle(PushEvent::Sync {
        provider: apns("a"),
        now: T0 + 2,
    });
    m.handle(discovered());
    m.handle(registered("r1"));
    let a = m.handle(PushEvent::DeviceLinkFailed {
        not_primary: true,
        reason: String::new(),
    });
    assert_eq!(
        a,
        PushAction::Stopped {
            error: PushError::NotPrimary
        }
    );
    // An outcome nobody asked for.
    assert!(matches!(
        m.handle(PushEvent::DeviceUnlinked),
        PushAction::Stopped {
            error: PushError::Unexpected { .. }
        }
    ));
}

#[test]
fn hosted_needs_consent() {
    let mut m = Machine::default();
    let mut t = target(apns("a"));
    t.hosted = true;
    let a = m.handle(PushEvent::Enable {
        target: t.clone(),
        now: T0,
    });
    assert_eq!(
        a,
        PushAction::Stopped {
            error: PushError::NotConfigured {
                what: "hosted push consent".into()
            }
        }
    );
    assert_eq!(m.state().target, None);
    m.record_hosted_consent(T0);
    req(
        m.handle(PushEvent::Enable { target: t, now: T0 }),
        "GET",
        "https://molly.example.org/discover",
    );

    // A gateway provider with no gateway URL.
    let mut t = target(apns("a"));
    t.gateway_url = None;
    assert!(matches!(
        m.handle(PushEvent::Enable { target: t, now: T0 }),
        PushAction::Stopped {
            error: PushError::NotConfigured { .. }
        }
    ));
}

#[test]
fn unified_push_posts_the_distributor_endpoint_and_drops_the_gateway_row() {
    let mut m = enabled();
    let up = PushProvider::UnifiedPush {
        endpoint: "https://up.example.org/abc".into(),
    };
    req(
        m.handle(PushEvent::Enable {
            target: target(up),
            now: T0 + 5,
        }),
        "GET",
        "https://molly.example.org/discover",
    );
    let r = req(m.handle(discovered()), "POST", "https://molly.example.org/");
    assert_eq!(body(&r)["endpoint"], "https://up.example.org/abc");
    assert_eq!(body(&r)["device_id"], 2);
    req(
        m.handle(status("ok")),
        "DELETE",
        "https://push.example.org/v1/register/r1",
    );
    connected(m.handle(http(204, Value::Null)));
    assert!(m.state().registration.is_none());
}

#[test]
fn fcm_registers_with_fcm_token_and_app_id() {
    let mut m = Machine::default();
    let fcm = PushProvider::Fcm {
        token: "fcm:tok".into(),
        app_id: "chat.vernam.android".into(),
    };
    m.handle(PushEvent::Enable {
        target: target(fcm),
        now: T0,
    });
    let r = req(
        m.handle(discovered()),
        "POST",
        "https://push.example.org/v1/register",
    );
    assert_eq!(
        body(&r),
        json!({"fcm_token": "fcm:tok", "app_id": "chat.vernam.android"})
    );
}

#[test]
fn disable_deletes_unlinks_what_this_phone_made_and_clears() {
    let m = enabled();
    // Leftovers: a stale registration and two stale devices, one made by another install.
    let mut s = m.state().clone();
    let mut old = s.registration.clone().unwrap();
    old.endpoint = format!("{GW}/push/r0");
    s.stale_registrations.push(old);
    let mut foreign = s.device.clone().unwrap();
    foreign.device_id = 7;
    foreign.created_here = false;
    s.stale_devices.push(foreign);
    s.hosted_consent_at = Some(T0);
    let mut m = Machine::new(PushState::from_json(&s.to_json()).unwrap());
    assert_eq!(m.state(), &s, "the state survives JSON");

    let mut deleted = Vec::new();
    let mut a = m.handle(PushEvent::Disable);
    for _ in 0..2 {
        let r = match a {
            PushAction::Http { request } => request,
            other => panic!("{other:?}"),
        };
        assert_eq!(r.method, HttpMethod::Delete);
        deleted.push(r.url.rsplit('/').next().unwrap().to_string());
        // Best effort: a failure moves on too.
        a = m.handle(PushEvent::HttpFailed { reason: "x".into() });
    }
    deleted.sort();
    assert_eq!(deleted, ["r0", "r1"]);
    unlink(a, 2);
    assert_eq!(m.handle(PushEvent::DeviceUnlinked), PushAction::Disabled);
    assert_eq!(m.state(), &PushState::default());
    assert_eq!(
        m.handle(PushEvent::Sync {
            provider: apns("a"),
            now: T0
        }),
        PushAction::Idle
    );
}

#[test]
fn a_stored_state_that_does_not_parse_is_an_error() {
    assert!(matches!(
        PushState::from_json("{nope"),
        Err(PushError::BadState { .. })
    ));
    assert_eq!(PushState::from_json("{}").unwrap(), PushState::default());
}
