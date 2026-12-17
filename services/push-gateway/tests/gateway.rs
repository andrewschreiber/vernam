// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end: MollySocket-shaped requests -> gateway -> a mock APNs server over real HTTP.

use axum::{
    body::{Body, Bytes},
    extract::{Path, State},
    http::{HeaderMap, Request, StatusCode},
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use http_body_util::BodyExt;
use p256::ecdsa::SigningKey;
use p256::pkcs8::{EncodePrivateKey, LineEnding};
use push_gateway::{config::Config, jwt::verify_es256, router, AppState};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const LIVE: &str = "aa00000000000000000000000000000000000000000000000000000000000001";
const UNREGISTERED: &str = "ff00000000000000000000000000000000000000000000000000000000000002";
const BAD_TOKEN: &str = "ee00000000000000000000000000000000000000000000000000000000000003";
const STALE_JWT_ONCE: &str = "dd00000000000000000000000000000000000000000000000000000000000004";
const OTHER_DEVICE: &str = "bb00000000000000000000000000000000000000000000000000000000000006";
const UNAVAILABLE_ONCE: &str = "cc00000000000000000000000000000000000000000000000000000000000005";

#[derive(Default)]
struct Mock {
    seen: Mutex<Vec<(String, HeaderMap, Bytes)>>,
    stale_jwt_served: Mutex<bool>,
    unavailable_served: Mutex<bool>,
}

async fn mock_apns(
    State(m): State<Arc<Mock>>,
    Path(token): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    m.seen.lock().unwrap().push((token.clone(), headers, body));
    let reason = |r: &str| Json(serde_json::json!({ "reason": r }));
    match token.as_str() {
        UNREGISTERED => (StatusCode::GONE, reason("Unregistered")).into_response(),
        BAD_TOKEN => (StatusCode::BAD_REQUEST, reason("BadDeviceToken")).into_response(),
        STALE_JWT_ONCE if !std::mem::replace(&mut *m.stale_jwt_served.lock().unwrap(), true) => {
            (StatusCode::FORBIDDEN, reason("ExpiredProviderToken")).into_response()
        }
        UNAVAILABLE_ONCE
            if !std::mem::replace(&mut *m.unavailable_served.lock().unwrap(), true) =>
        {
            (StatusCode::SERVICE_UNAVAILABLE, reason("Shutdown")).into_response()
        }
        _ => StatusCode::OK.into_response(),
    }
}

struct Harness {
    app: Router,
    mock: Arc<Mock>,
    key: SigningKey,
}

async fn harness() -> Harness {
    harness_with(|_| {}).await
}

fn test_config(addr: std::net::SocketAddr, p8: &std::path::Path) -> Config {
    Config {
        public_url: "https://push.example.org/".into(),
        db: ":memory:".into(),
        apns_key_file: Some(p8.to_string_lossy().into()),
        apns_key_id: Some("KEY1234567".into()),
        apns_team_id: Some("TEAM123456".into()),
        apns_production_url: format!("http://{addr}"),
        apns_sandbox_url: format!("http://{addr}"),
        allowed_topics: vec!["org.vernam.app".into()],
        ..Config::default()
    }
}

async fn harness_with(tweak: impl FnOnce(&mut Config)) -> Harness {
    let mock = Arc::new(Mock::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mock_app = Router::new()
        .route("/3/device/{token}", post(mock_apns))
        .with_state(mock.clone());
    tokio::spawn(async move { axum::serve(listener, mock_app).await.unwrap() });

    let key = SigningKey::from_slice(&[0x42; 32]).unwrap();
    let p8 = std::env::temp_dir().join(format!(
        "apns-gw-test-{}-{}.p8",
        std::process::id(),
        addr.port()
    ));
    std::fs::write(&p8, key.to_pkcs8_pem(LineEnding::LF).unwrap().as_bytes()).unwrap();

    let mut cfg = test_config(addr, &p8);
    tweak(&mut cfg);
    let state = AppState::from_config(&cfg);
    // Regression: a blank APNS_TOPIC in compose became `[""]`, i.e. "any topic", and the
    // gateway pushed to any app of the team. Outside dry-run it must refuse to start.
    let blank = Config {
        allowed_topics: vec![String::new()],
        ..test_config(addr, &p8)
    };
    let refused = AppState::from_config(&blank).err().unwrap_or_default();
    assert!(refused.contains("allowed_topics"), "{refused}");
    std::fs::remove_file(&p8).unwrap();
    let state = state.unwrap();
    Harness {
        app: router(Arc::new(state)),
        mock,
        key,
    }
}

async fn call(app: &Router, req: Request<Body>) -> (StatusCode, serde_json::Value) {
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null),
    )
}

fn register_req(token: &str) -> Request<Body> {
    let body = serde_json::json!({"apns_token": token, "topic": "org.vernam.app", "environment": "sandbox"});
    Request::post("/v1/register")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn register(app: &Router, token: &str) -> (String, String) {
    let (st, v) = call(app, register_req(token)).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    let endpoint = v["endpoint"].as_str().unwrap().to_string();
    let path = endpoint
        .strip_prefix("https://push.example.org")
        .unwrap()
        .to_string();
    (path, v["delete_token"].as_str().unwrap().to_string())
}

/// Exactly what MollySocket's `post_allowed` sends (no VAPID key configured).
fn molly_push(path: &str, body: &str) -> Request<Body> {
    Request::post(path)
        .header("TTL", "2592000")
        .header("Content-Encoding", "aes128gcm")
        .header("Urgency", "high")
        .header("Topic", "mollysocket")
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

#[tokio::test]
async fn register_then_push_reaches_apns_with_content_free_alert() {
    let h = harness().await;
    let (path, _) = register(&h.app, LIVE).await;
    assert!(path.starts_with("/push/") && path.len() == "/push/".len() + 43);

    // MollySocket's registration ping and 4409 delivery check: 201, no APNs request.
    for body in [r#"{"test":true}"#, r#"{"code":4409}"#] {
        assert_eq!(
            call(&h.app, molly_push(&path, body)).await.0,
            StatusCode::CREATED
        );
    }
    assert!(h.mock.seen.lock().unwrap().is_empty());

    assert_eq!(
        call(&h.app, molly_push(&path, r#"{"urgent":true}"#))
            .await
            .0,
        StatusCode::CREATED
    );
    let seen = h.mock.seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    let (token, hd, body) = &seen[0];
    assert_eq!(token, LIVE);
    assert_eq!(hd["apns-topic"], "org.vernam.app");
    assert_eq!(hd["apns-push-type"], "alert");
    assert_eq!(hd["apns-priority"], "10");
    assert_eq!(hd["apns-collapse-id"], "incoming-message");
    let exp: u64 = hd["apns-expiration"].to_str().unwrap().parse().unwrap();
    assert!(exp > 1_700_000_000);
    assert_eq!(
        &body[..],
        br#"{"aps":{"alert":{"loc-key":"NEW_MESSAGE"},"mutable-content":1}}"#
    );
    let jwt = hd["authorization"]
        .to_str()
        .unwrap()
        .strip_prefix("bearer ")
        .unwrap();
    let claims = verify_es256(jwt, h.key.verifying_key()).expect("JWT signed by the .p8 key");
    assert_eq!(claims["iss"], "TEAM123456");
    let header: serde_json::Value = serde_json::from_slice(
        &base64::Engine::decode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            jwt.split('.').next().unwrap(),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(header["kid"], "KEY1234567");
}

#[tokio::test]
async fn dead_token_returns_410_and_deletes_the_row() {
    let h = harness().await;
    for token in [UNREGISTERED, BAD_TOKEN] {
        let (path, _) = register(&h.app, token).await;
        assert_eq!(
            call(&h.app, molly_push(&path, r#"{"urgent":true}"#))
                .await
                .0,
            StatusCode::GONE
        );
        // Row is gone: MollySocket's next delivery check sees 404.
        assert_eq!(
            call(&h.app, molly_push(&path, r#"{"code":4409}"#)).await.0,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn unknown_id_404_oversize_413_apns_retry_rules_and_delete_needs_token() {
    let h = harness().await;
    let fake = format!("/push/{}", "A".repeat(43));
    assert_eq!(
        call(&h.app, molly_push(&fake, r#"{"urgent":true}"#))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&h.app, molly_push("/push/short", "{}")).await.0,
        StatusCode::NOT_FOUND
    );

    let (path, delete_token) = register(&h.app, STALE_JWT_ONCE).await;
    let big = format!(r#"{{"urgent":true,"pad":"{}"}}"#, "x".repeat(4096));
    assert_eq!(
        call(&h.app, molly_push(&path, &big)).await.0,
        StatusCode::PAYLOAD_TOO_LARGE
    );

    // APNs answers ExpiredProviderToken for a token signed a moment ago: signing again
    // cannot help (and Apple refuses refreshes inside 20 min), so no retry, 502.
    assert_eq!(
        call(&h.app, molly_push(&path, r#"{"urgent":true}"#))
            .await
            .0,
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(h.mock.seen.lock().unwrap().len(), 1);

    // APNs answers 503 Shutdown once: retried, delivered (MollySocket never resends).
    let (flaky, _) = register(&h.app, UNAVAILABLE_ONCE).await;
    assert_eq!(
        call(&h.app, molly_push(&flaky, r#"{"urgent":true}"#))
            .await
            .0,
        StatusCode::CREATED
    );
    assert_eq!(h.mock.seen.lock().unwrap().len(), 3);

    let id = path.strip_prefix("/push/").unwrap();
    let del = |tok: &str| {
        Request::delete(format!("/v1/register/{id}"))
            .header("authorization", format!("Bearer {tok}"))
            .body(Body::empty())
            .unwrap()
    };
    assert_eq!(
        call(&h.app, del(&"B".repeat(43))).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&h.app, del(&delete_token)).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&h.app, molly_push(&path, r#"{"urgent":true}"#))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn limits_are_per_device_token_and_bad_requests_spend_nothing() {
    let h = harness_with(|c| {
        c.register_burst = 3;
        c.register_token_burst = 2;
        c.push_burst = 2;
    })
    .await;
    // Regression: one global bucket, spent before validation, let `-d '{}'` in a loop lock
    // every install out of registration.
    for _ in 0..20 {
        let junk = Request::post("/v1/register")
            .header("content-type", "application/json")
            .body(Body::from(
                r#"{"apns_token":"zz","topic":"org.vernam.app","environment":"sandbox"}"#,
            ))
            .unwrap();
        assert_eq!(call(&h.app, junk).await.0, StatusCode::BAD_REQUEST);
    }
    // One device token in a loop hits its own bucket, not everyone's.
    let (a, _) = register(&h.app, LIVE).await;
    let (b, _) = register(&h.app, LIVE).await;
    assert_eq!(
        call(&h.app, register_req(LIVE)).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    register(&h.app, OTHER_DEVICE).await;

    // Regression: the push budget was per endpoint, so N endpoints for one device token
    // gave N times the alerts. Both endpoints of LIVE now share one bucket of 2.
    let urgent = r#"{"urgent":true}"#;
    assert_eq!(
        call(&h.app, molly_push(&a, urgent)).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        call(&h.app, molly_push(&b, urgent)).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        call(&h.app, molly_push(&a, urgent)).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        call(&h.app, molly_push(&b, urgent)).await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
}
