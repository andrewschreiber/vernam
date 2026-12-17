// SPDX-License-Identifier: AGPL-3.0-only
//! End-to-end FCM: MollySocket-shaped requests -> gateway -> a mock Google token endpoint and
//! a mock FCM HTTP v1 server over real HTTP. No real Firebase project is involved.

use axum::{
    body::{Body, Bytes},
    extract::{Path, State},
    http::{HeaderMap, Request, StatusCode},
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use http_body_util::BodyExt;
use push_gateway::{config::Config, router, AppState};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

/// A throwaway RSA key made for these tests (see the file's first lines).
const TEST_KEY: &str = include_str!("fixtures/fcm-test-key.pem");
const PROJECT: &str = "vernam-test";
const APP_ID: &str = "chat.vernam.android";
const EMAIL: &str = "push@vernam-test.iam.gserviceaccount.com";

// FCM tokens are opaque; the mock picks its answer by prefix.
fn tok(kind: &str) -> String {
    format!("{kind}:APA91b{}", "x".repeat(140))
}

#[derive(Default)]
struct Mock {
    /// Form bodies of token requests.
    token_requests: Mutex<Vec<String>>,
    /// `expires_in` the token endpoint answers.
    expires_in: Mutex<u64>,
    /// `(project, authorization, body)` of each send.
    sends: Mutex<Vec<(String, String, serde_json::Value)>>,
    served_once: Mutex<Vec<String>>,
}

async fn mock_token(State(m): State<Arc<Mock>>, body: Bytes) -> impl IntoResponse {
    let mut reqs = m.token_requests.lock().unwrap();
    reqs.push(String::from_utf8(body.to_vec()).unwrap());
    let expires_in = *m.expires_in.lock().unwrap();
    Json(serde_json::json!({
        "access_token": format!("at-{}", reqs.len()),
        "expires_in": expires_in,
        "token_type": "Bearer",
    }))
}

fn fcm_error(
    status: StatusCode,
    code: &str,
    extra: Option<serde_json::Value>,
) -> axum::response::Response {
    let mut details = vec![serde_json::json!({
        "@type": "type.googleapis.com/google.firebase.fcm.v1.FcmError",
        "errorCode": code,
    })];
    details.extend(extra);
    (
        status,
        Json(
            serde_json::json!({"error": {"code": status.as_u16(), "message": "mock",
            "status": code, "details": details}}),
        ),
    )
        .into_response()
}

async fn mock_send(
    State(m): State<Arc<Mock>>,
    Path(project): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let auth = headers["authorization"].to_str().unwrap().to_string();
    m.sends
        .lock()
        .unwrap()
        .push((project.clone(), auth, v.clone()));
    let token = v["message"]["token"].as_str().unwrap().to_string();
    let kind = token.split(':').next().unwrap().to_string();
    let first = {
        let mut once = m.served_once.lock().unwrap();
        let first = !once.contains(&kind);
        once.push(kind.clone());
        first
    };
    match kind.as_str() {
        "unregistered" => fcm_error(StatusCode::NOT_FOUND, "UNREGISTERED", None),
        "badtoken" => fcm_error(
            StatusCode::BAD_REQUEST,
            "INVALID_ARGUMENT",
            Some(
                serde_json::json!({"@type": "type.googleapis.com/google.rpc.BadRequest",
                "fieldViolations": [{"field": "message.token", "description": "Invalid"}]}),
            ),
        ),
        "sender" => fcm_error(StatusCode::FORBIDDEN, "SENDER_ID_MISMATCH", None),
        "unavailable" if first => fcm_error(StatusCode::SERVICE_UNAVAILABLE, "UNAVAILABLE", None),
        "unauth" if first => (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({"error": {"code": 401, "status": "UNAUTHENTICATED"}})),
        )
            .into_response(),
        _ => Json(serde_json::json!({"name": format!("projects/{project}/messages/1")}))
            .into_response(),
    }
}

struct Harness {
    app: Router,
    mock: Arc<Mock>,
}

async fn start_mock() -> (Arc<Mock>, std::net::SocketAddr) {
    let mock = Arc::new(Mock {
        expires_in: Mutex::new(3599),
        ..Mock::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new()
        .route("/token", post(mock_token))
        .route("/v1/projects/{project}/messages:send", post(mock_send))
        .route("/", get(|| async { "mock" }))
        .with_state(mock.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (mock, addr)
}

fn key_file(addr: std::net::SocketAddr) -> std::path::PathBuf {
    let json = serde_json::json!({
        "type": "service_account",
        "project_id": PROJECT,
        "private_key_id": "kid-0123",
        "private_key": TEST_KEY,
        "client_email": EMAIL,
        "token_uri": format!("http://{addr}/token"),
    });
    let path = std::env::temp_dir().join(format!(
        "push-gw-fcm-{}-{}.json",
        std::process::id(),
        addr.port()
    ));
    std::fs::write(&path, json.to_string()).unwrap();
    path
}

fn fcm_config(addr: std::net::SocketAddr, key: &std::path::Path) -> Config {
    Config {
        public_url: "https://push.example.org".into(),
        db: ":memory:".into(),
        fcm_service_account_file: Some(key.to_string_lossy().into()),
        fcm_url: format!("http://{addr}"),
        allowed_app_ids: vec![APP_ID.into()],
        source_url: "https://example.org/vernam".into(),
        source_commit: "0123abc".into(),
        ..Config::default()
    }
}

async fn harness() -> Harness {
    let (mock, addr) = start_mock().await;
    let key = key_file(addr);
    let state = AppState::from_config(&fcm_config(addr, &key));
    // FCM on, but no package allowed: it must refuse to start (a Firebase project can hold
    // several apps).
    let open = Config {
        allowed_app_ids: vec![String::new()],
        ..fcm_config(addr, &key)
    };
    let refused = AppState::from_config(&open).err().unwrap_or_default();
    assert!(refused.contains("allowed_app_ids"), "{refused}");
    std::fs::remove_file(&key).unwrap();
    Harness {
        app: router(Arc::new(state.unwrap())),
        mock,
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

fn post_json(path: &str, body: serde_json::Value) -> Request<Body> {
    Request::post(path)
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

async fn register(app: &Router, token: &str) -> String {
    let (st, v) = call(
        app,
        post_json(
            "/v1/register",
            serde_json::json!({"fcm_token": token, "app_id": APP_ID}),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    assert!(!v["delete_token"].as_str().unwrap().is_empty());
    v["endpoint"]
        .as_str()
        .unwrap()
        .strip_prefix("https://push.example.org")
        .unwrap()
        .to_string()
}

/// What MollySocket's `post_allowed` sends (no VAPID key configured).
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

const URGENT: &str = r#"{"urgent":true}"#;

#[tokio::test]
async fn fcm_push_sends_the_exact_v1_message_with_an_oauth_bearer() {
    let h = harness().await;
    let token = tok("live");
    let path = register(&h.app, &token).await;

    // MollySocket's registration ping and delivery check: 201 and nothing sent to Google.
    for body in [r#"{"test":true}"#, r#"{"code":4409}"#] {
        assert_eq!(
            call(&h.app, molly_push(&path, body)).await.0,
            StatusCode::CREATED
        );
    }
    assert!(h.mock.sends.lock().unwrap().is_empty());
    assert!(h.mock.token_requests.lock().unwrap().is_empty());

    for _ in 0..2 {
        assert_eq!(
            call(&h.app, molly_push(&path, URGENT)).await.0,
            StatusCode::CREATED
        );
    }
    let sends = h.mock.sends.lock().unwrap();
    assert_eq!(sends.len(), 2);
    let (project, auth, body) = &sends[0];
    assert_eq!(project, PROJECT);
    assert_eq!(auth, "Bearer at-1");
    assert_eq!(
        body,
        &serde_json::json!({"message": {
            "token": token,
            "android": {"priority": "HIGH", "ttl": "3600s", "collapse_key": "incoming-message",
                "restricted_package_name": APP_ID},
            "data": {"w": "1"},
        }})
    );
    // The access token is cached: two pushes, one token request.
    assert_eq!(sends[1].1, "Bearer at-1");
    let reqs = h.mock.token_requests.lock().unwrap();
    assert_eq!(reqs.len(), 1);

    // The token request is a JWT-bearer grant signed by the service account's key.
    let form: std::collections::HashMap<_, _> = reqs[0]
        .split('&')
        .map(|kv| kv.split_once('=').unwrap())
        .collect();
    assert_eq!(
        form["grant_type"],
        "urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer"
    );
    let jwt = form["assertion"];
    let parts: Vec<&str> = jwt.split('.').collect();
    assert_eq!(parts.len(), 3);
    let account = push_gateway::fcm::ServiceAccount::from_json(
        &serde_json::json!({"private_key": TEST_KEY, "client_email": EMAIL}).to_string(),
    )
    .unwrap();
    UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, account.public_key_der())
        .verify(
            &jwt.as_bytes()[..parts[0].len() + 1 + parts[1].len()],
            &URL_SAFE_NO_PAD.decode(parts[2]).unwrap(),
        )
        .expect("assertion signed by the service account key");
    let decode = |s: &str| -> serde_json::Value {
        serde_json::from_slice(&URL_SAFE_NO_PAD.decode(s).unwrap()).unwrap()
    };
    let header = decode(parts[0]);
    assert_eq!(header["alg"], "RS256");
    assert_eq!(header["kid"], "kid-0123");
    let claims = decode(parts[1]);
    assert_eq!(claims["iss"], EMAIL);
    assert_eq!(
        claims["scope"],
        "https://www.googleapis.com/auth/firebase.messaging"
    );
    assert!(claims["aud"].as_str().unwrap().ends_with("/token"));
    let (iat, exp) = (
        claims["iat"].as_u64().unwrap(),
        claims["exp"].as_u64().unwrap(),
    );
    assert!(iat > 1_700_000_000);
    assert_eq!(exp - iat, 3600);
}

#[tokio::test]
async fn token_verdicts_delete_the_row_and_gateway_errors_do_not() {
    let h = harness().await;
    for kind in ["unregistered", "badtoken"] {
        let path = register(&h.app, &tok(kind)).await;
        assert_eq!(
            call(&h.app, molly_push(&path, URGENT)).await.0,
            StatusCode::GONE
        );
        // The row is gone: MollySocket's next check sees 404 and asks the app to relink.
        assert_eq!(
            call(&h.app, molly_push(&path, r#"{"code":4409}"#)).await.0,
            StatusCode::NOT_FOUND
        );
    }
    // SENDER_ID_MISMATCH would hit every row of a misconfigured gateway: 502, the row stays.
    let path = register(&h.app, &tok("sender")).await;
    assert_eq!(
        call(&h.app, molly_push(&path, URGENT)).await.0,
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(
        call(&h.app, molly_push(&path, r#"{"code":4409}"#)).await.0,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn retries_token_refresh_and_a_young_rejected_token() {
    let h = harness().await;
    // 503 once: retried, delivered (MollySocket never resends).
    let path = register(&h.app, &tok("unavailable")).await;
    assert_eq!(
        call(&h.app, molly_push(&path, URGENT)).await.0,
        StatusCode::CREATED
    );
    assert_eq!(h.mock.sends.lock().unwrap().len(), 2);
    assert_eq!(h.mock.token_requests.lock().unwrap().len(), 1);

    // 401 for a token fetched a moment ago: a new token would not help, so no refetch, 502.
    let path = register(&h.app, &tok("unauth")).await;
    assert_eq!(
        call(&h.app, molly_push(&path, URGENT)).await.0,
        StatusCode::BAD_GATEWAY
    );
    assert_eq!(h.mock.token_requests.lock().unwrap().len(), 1);
    assert_eq!(h.mock.sends.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn short_lived_tokens_are_refreshed() {
    let (mock, addr) = start_mock().await;
    *mock.expires_in.lock().unwrap() = 60; // inside the 300 s margin: never reused
    let key = key_file(addr);
    let state = AppState::from_config(&fcm_config(addr, &key)).unwrap();
    std::fs::remove_file(&key).unwrap();
    let app = router(Arc::new(state));
    let path = register(&app, &tok("live")).await;
    for _ in 0..3 {
        assert_eq!(
            call(&app, molly_push(&path, URGENT)).await.0,
            StatusCode::CREATED
        );
    }
    assert_eq!(mock.token_requests.lock().unwrap().len(), 3);
    let auths: Vec<String> = mock
        .sends
        .lock()
        .unwrap()
        .iter()
        .map(|s| s.1.clone())
        .collect();
    assert_eq!(auths, ["Bearer at-1", "Bearer at-2", "Bearer at-3"]);
}

#[tokio::test]
async fn registration_rules_source_and_health() {
    let h = harness().await;
    let bad = [
        // APNs is not configured on this gateway.
        serde_json::json!({"apns_token": "aa".repeat(32), "topic": "chat.vernam.signal",
            "environment": "sandbox"}),
        serde_json::json!({"fcm_token": tok("live"), "app_id": "org.other.app"}),
        serde_json::json!({"fcm_token": "short", "app_id": APP_ID}),
        serde_json::json!({"fcm_token": tok("live"), "apns_token": "aa".repeat(32),
            "app_id": APP_ID}),
        serde_json::json!({}),
    ];
    for body in bad {
        let (st, v) = call(&h.app, post_json("/v1/register", body.clone())).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{body} -> {v}");
    }

    let (st, v) = call(&h.app, Request::get("/source").body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["name"], "push-gateway");
    assert_eq!(v["license"], "AGPL-3.0-only");
    assert_eq!(v["repository"], "https://example.org/vernam");
    assert_eq!(v["commit"], "0123abc");

    let (st, v) = call(&h.app, Request::get("/health").body(Body::empty()).unwrap()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(v["mode"], "fcm");
    assert_eq!(v["providers"], serde_json::json!(["fcm"]));
}
