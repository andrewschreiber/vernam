// SPDX-License-Identifier: AGPL-3.0-only
//! Every builder and parser against the golden vectors in `tests/vectors/push.json`, which
//! were taken from today's iOS client and Android code (see the file's `source`). The apps'
//! FFI tests can read the same file.

use serde_json::{json, Value};
use vernam_push::*;

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/push.json")).unwrap()
}

fn cases(name: &str) -> Vec<Value> {
    let v = vectors()[name].as_array().cloned().unwrap();
    assert!(!v.is_empty(), "{name}");
    v
}

fn s<'a>(c: &'a Value, k: &str) -> &'a str {
    c[k].as_str().unwrap_or_else(|| panic!("{k} in {c}"))
}

fn input_err(e: InputError) -> Value {
    json!(format!("{e:?}"))
}

fn push_err(e: &PushError) -> Value {
    serde_json::to_value(e).unwrap()
}

/// A request as the vectors write it; the body compares as a JSON value.
fn request(r: &PushRequest) -> Value {
    json!({
        "method": r.method.as_str(),
        "url": r.url,
        "headers": r.headers.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "body": r.body.as_deref().map(|b| serde_json::from_str::<Value>(b).unwrap()),
    })
}

fn provider(c: &Value) -> PushProvider {
    serde_json::from_value(c["provider"].clone()).unwrap()
}

#[test]
fn server_url() {
    for c in cases("server_url") {
        let got = parse_server_url(s(&c, "input"), c["allow_insecure_localhost"] == true);
        match got {
            Ok(u) => assert_eq!(json!(u), c["ok"], "{c}"),
            Err(e) => assert_eq!(input_err(e), c["err"], "{c}"),
        }
    }
}

#[test]
fn hosted_host_compare() {
    for c in cases("is_hosted") {
        assert_eq!(
            json!(is_hosted(s(&c, "url"), s(&c, "hosted"))),
            c["expect"],
            "{c}"
        );
    }
    assert!(is_placeholder("https://molly.vernam.example"));
    assert!(is_placeholder("not a url"));
    assert!(!is_placeholder("https://molly.vernam.chat"));
}

#[test]
fn mollysocket_link_build_and_parse() {
    for c in cases("link_build") {
        match mollysocket_link(s(&c, "url"), s(&c, "vapid")) {
            Ok(l) => assert_eq!(json!(l), c["ok"], "{c}"),
            Err(e) => assert_eq!(input_err(e), c["err"], "{c}"),
        }
    }
    for c in cases("link_parse") {
        let got = match parse_mollysocket_link(s(&c, "text")) {
            None => Value::Null,
            Some(MollySocketLink::WebServer { vapid, url }) => {
                json!({"type": "webserver", "vapid": vapid, "url": url})
            }
            Some(MollySocketLink::AirGapped { vapid }) => {
                json!({"type": "airgapped", "vapid": vapid})
            }
        };
        assert_eq!(got, c["expect"], "{c}");
    }
    // What the builder makes, the parser reads back.
    let v = "B".repeat(87);
    let link = mollysocket_link("https://molly.example.org/a b", &v);
    assert_eq!(link, Err(InputError::BadUrl));
    let link = mollysocket_link("https://molly.example.org/ms", &v).unwrap();
    assert_eq!(
        parse_mollysocket_link(&link),
        Some(MollySocketLink::WebServer {
            vapid: v,
            url: "https://molly.example.org/ms".into()
        })
    );
}

#[test]
fn gateway_requests_and_answers() {
    for c in cases("gateway_register_request") {
        match gateway_register_request(s(&c, "gateway_url"), &provider(&c)) {
            Ok(r) => assert_eq!(request(&r), c["request"], "{c}"),
            Err(e) => assert_eq!(push_err(&e), c["err"], "{c}"),
        }
    }
    for c in cases("gateway_register_parse") {
        let got = parse_gateway_register(
            s(&c, "gateway_url"),
            &provider(&c),
            c["status"].as_u64().unwrap() as u16,
            s(&c, "body").as_bytes(),
        );
        match got {
            Ok(r) => {
                assert_eq!(
                    json!({"endpoint": r.endpoint, "delete_token": r.delete_token, "id": r.id()}),
                    c["ok"],
                    "{c}"
                );
                assert_eq!(r.gateway_url, s(&c, "gateway_url"));
                assert_eq!(r.provider, provider(&c));
            }
            Err(e) => assert_eq!(push_err(&e), c["err"], "{c}"),
        }
    }
    for c in cases("gateway_delete_request") {
        let reg = GatewayRegistration {
            gateway_url: s(&c, "gateway_url").into(),
            endpoint: s(&c, "endpoint").into(),
            delete_token: s(&c, "delete_token").into(),
            provider: PushProvider::UnifiedPush {
                endpoint: String::new(),
            },
        };
        assert_eq!(request(&gateway_delete_request(&reg)), c["request"], "{c}");
    }
    for c in cases("gateway_delete_parse") {
        match parse_gateway_delete(c["status"].as_u64().unwrap() as u16) {
            Ok(()) => assert_eq!(c["ok"], true, "{c}"),
            Err(e) => assert_eq!(push_err(&e), c["err"], "{c}"),
        }
    }
}

#[test]
fn mollysocket_requests_and_answers() {
    for c in cases("mollysocket_discover_request") {
        assert_eq!(
            request(&mollysocket_discover_request(s(&c, "url"))),
            c["request"],
            "{c}"
        );
    }
    for c in cases("mollysocket_discover_parse") {
        let got = parse_mollysocket_discover(
            c["status"].as_u64().unwrap() as u16,
            s(&c, "body").as_bytes(),
        );
        match got {
            Ok(v) => assert_eq!(json!(v), c["ok"], "{c}"),
            Err(e) => assert_eq!(push_err(&e), c["err"], "{c}"),
        }
    }
    for c in cases("mollysocket_connection_request") {
        let device: MollySocketDevice = serde_json::from_value(c["device"].clone()).unwrap();
        let r = mollysocket_connection_request(
            s(&c, "url"),
            &device,
            s(&c, "endpoint"),
            c["ping"] == true,
        );
        assert_eq!(request(&r), c["request"], "{c}");
    }
    for c in cases("mollysocket_status_parse") {
        let got = parse_mollysocket_status(
            c["status"].as_u64().unwrap() as u16,
            s(&c, "body").as_bytes(),
        );
        match got {
            Ok(st) => assert_eq!(json!(st.as_str()), c["ok"], "{c}"),
            Err(e) => assert_eq!(push_err(&e), c["err"], "{c}"),
        }
    }
}

#[test]
fn error_text_is_the_ios_text() {
    let cases = [
        (
            PushError::Http {
                service: Service::Gateway,
                status: 500,
            },
            "Push gateway answered HTTP 500",
        ),
        (
            PushError::BadResponse {
                service: Service::MollySocket,
            },
            "MollySocket sent an answer Vernam cannot read",
        ),
        (
            PushError::RateLimited {
                service: Service::Gateway,
            },
            "Push gateway is rate limiting; try again later",
        ),
        (
            PushError::MollySocket {
                status: "forbidden".into(),
            },
            "MollySocket refused the connection: forbidden",
        ),
        (
            PushError::NotConfigured {
                what: "push gateway URL".into(),
            },
            "Not configured: push gateway URL",
        ),
        (
            PushError::NotPrimary,
            "Only the primary device can create the MollySocket device. Link MollySocket from \
             your primary device.",
        ),
        (
            PushError::LinkFailed { reason: "x".into() },
            "Could not create the MollySocket device: x",
        ),
    ];
    for (e, text) in cases {
        assert_eq!(e.to_string(), text);
    }
}
