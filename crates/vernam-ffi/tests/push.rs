// SPDX-License-Identifier: AGPL-3.0-only
//! Push through the exported API, the way the apps call it: one machine run with the stored
//! state passed as JSON, the consent text, and a golden vector through the FFI types.

use vernam_ffi::push::*;

const GW: &str = "https://push.example.org";
const MS: &str = "https://molly.example.org";

fn ok(status: u16, body: serde_json::Value) -> PushEvent {
    PushEvent::HttpResponse {
        status,
        body: body.to_string().into_bytes(),
    }
}

fn http(a: PushAction) -> PushRequest {
    match a {
        PushAction::Http { request } => request,
        other => panic!("expected Http, got {other:?}"),
    }
}

#[test]
fn a_machine_run_survives_reopening_from_json() {
    let provider = PushProvider::Fcm {
        token: "fcm:tok".into(),
        app_id: "chat.vernam.android".into(),
    };
    let m = PushMachine::new(None).unwrap();
    let r = http(m.handle(PushEvent::Enable {
        target: PushTarget {
            hosted: false,
            mollysocket_url: MS.into(),
            gateway_url: Some(GW.into()),
            provider: provider.clone(),
        },
        now: 1_800_000_000,
    }));
    assert_eq!(
        (r.method, r.url.as_str()),
        (PushHttpMethod::Get, "https://molly.example.org/discover")
    );
    let r = http(m.handle(ok(
        200,
        serde_json::json!({"mollysocket": {"version": "1.7.1"}}),
    )));
    assert_eq!(r.url, "https://push.example.org/v1/register");
    assert_eq!(
        r.headers,
        [PushHeader {
            name: "Content-Type".into(),
            value: "application/json".into()
        }]
    );
    let a = m.handle(ok(
        201,
        serde_json::json!({"endpoint": format!("{GW}/push/abc"), "delete_token": "del"}),
    ));
    assert_eq!(
        a,
        PushAction::LinkDevice {
            mollysocket_url: MS.into()
        }
    );
    // The app saves the state after every call; a restart mid-run keeps the registration.
    let saved = m.state_json();
    let m = PushMachine::new(Some(saved)).unwrap();
    let st = m.state();
    assert_eq!(
        st.registration.as_ref().unwrap().endpoint,
        format!("{GW}/push/abc")
    );
    assert!(!st.connected && st.device.is_none());
    assert!(!m.is_busy());

    // The next sync picks up where it stopped: no new registration, a device, the post.
    http(m.handle(PushEvent::Sync {
        provider,
        now: 1_800_000_100,
    }));
    let a = m.handle(ok(
        200,
        serde_json::json!({"mollysocket": {"version": "1.7.1"}}),
    ));
    assert!(matches!(a, PushAction::LinkDevice { .. }));
    let r = http(m.handle(PushEvent::DeviceLinked {
        device: MollySocketCredentials {
            aci: "aci".into(),
            device_id: 2,
            password: "pw".into(),
        },
    }));
    let body: serde_json::Value = serde_json::from_str(r.body.as_deref().unwrap()).unwrap();
    assert_eq!(body["endpoint"], "https://push.example.org/push/abc");
    let a = m.handle(ok(
        200,
        serde_json::json!({"mollysocket": {"status": "ok", "version": "1.7.1"}}),
    ));
    assert_eq!(
        a,
        PushAction::Connected {
            version: "1.7.1".into()
        }
    );
    assert!(m.state().connected);

    assert!(matches!(
        PushMachine::new(Some("{oops".into())),
        Err(PushError::BadState { .. })
    ));
}

#[test]
fn builders_parsers_and_messages_through_the_ffi_types() {
    let reg = parse_gateway_register(
        GW.into(),
        PushProvider::Apns {
            token: "ab".repeat(32),
            topic: "chat.vernam.signal".into(),
            environment: ApnsEnvironment::Sandbox,
        },
        201,
        br#"{"endpoint":"https://push.example.org/push/xyz","delete_token":"d"}"#.to_vec(),
    )
    .unwrap();
    let del = gateway_delete_request(reg);
    assert_eq!(
        (del.method, del.url.as_str()),
        (
            PushHttpMethod::Delete,
            "https://push.example.org/v1/register/xyz"
        )
    );
    let e = parse_mollysocket_status(500, b"oops".to_vec()).unwrap_err();
    assert_eq!(push_error_message(e), "MollySocket answered HTTP 500");
    assert_eq!(
        parse_mollysocket_status(200, br#"{"mollysocket":{"status":"forbidden"}}"#.to_vec()),
        Ok(MollySocketStatus::Forbidden)
    );
    assert_eq!(
        push_parse_server_url("http://molly.example.org".into(), false),
        Err(PushInputError::NotHttps)
    );
    assert!(push_is_hosted(
        "MOLLY.vernam.chat.".into(),
        "https://molly.vernam.chat".into()
    ));
    let v = "B".repeat(87);
    let link = mollysocket_link("https://molly.example.org".into(), v.clone()).unwrap();
    assert_eq!(
        parse_mollysocket_link(link),
        Some(MollySocketLink::WebServer {
            vapid: v,
            url: "https://molly.example.org".into()
        })
    );
    assert!(hosted_consent_text().contains("## Turn on hosted push?"));
    assert_eq!(hosted_consent_sha256().len(), 64);
    assert_eq!(push_check_interval_secs(), 86_400);
}
