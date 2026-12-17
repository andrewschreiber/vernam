// SPDX-License-Identifier: AGPL-3.0-only
//! Live test of the hosted push gateway (deploy/cloudflare/README.md, "Live tests").
//!
//! Every gateway request is built and every answer parsed by `crates/vernam-push`, the code
//! both apps call through `vernam-ffi`, so this checks the deployed server against the shared
//! contract, not against a copy of it. Only the MollySocket-style wake (`POST /push/<id>`) is
//! built here, from MollySocket's own headers: a self-hosted MollySocket sends it.
//!
//! cargo run --release -- [--gateway https://push.vernam.chat]
//!
//! Registers throwaway random tokens (the gateway runs dry-run: nothing reaches Apple or
//! Google). Deletes them at the end. Vernam runs no hosted MollySocket (2026-12-11), so there
//! is no MollySocket to test here.

use std::time::{Duration, Instant};
use vernam_push::{
    gateway_delete_request, gateway_register_request, parse_gateway_delete,
    parse_gateway_register, ApnsEnvironment, GatewayRegistration, HttpMethod, PushProvider,
    PushRequest,
};

struct Run {
    client: reqwest::blocking::Client,
    passed: u32,
    failed: u32,
}

struct Answer {
    status: u16,
    body: Vec<u8>,
    ms: f64,
}

fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::getrandom(&mut b).expect("os random");
    b
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Run {
    fn send(&self, req: &PushRequest) -> Answer {
        let method = match req.method {
            HttpMethod::Get => reqwest::Method::GET,
            HttpMethod::Post => reqwest::Method::POST,
            HttpMethod::Delete => reqwest::Method::DELETE,
        };
        let mut b = self.client.request(method, &req.url);
        for (k, v) in &req.headers {
            b = b.header(k, v);
        }
        if let Some(body) = &req.body {
            b = b.body(body.clone());
        }
        self.exec(b)
    }

    fn exec(&self, b: reqwest::blocking::RequestBuilder) -> Answer {
        let t = Instant::now();
        match b.send() {
            Ok(r) => {
                let status = r.status().as_u16();
                let body = r.bytes().map(|b| b.to_vec()).unwrap_or_default();
                Answer { status, body, ms: t.elapsed().as_secs_f64() * 1000.0 }
            }
            Err(e) => {
                eprintln!("  transport error: {e}");
                Answer { status: 0, body: Vec::new(), ms: t.elapsed().as_secs_f64() * 1000.0 }
            }
        }
    }

    fn check(&mut self, name: &str, ok: bool, detail: String) {
        if ok {
            self.passed += 1;
            println!("PASS {name}: {detail}");
        } else {
            self.failed += 1;
            println!("FAIL {name}: {detail}");
        }
    }

    /// What MollySocket sends to an endpoint (README of push-gateway, "What MollySocket sends").
    fn wake(&self, endpoint: &str, body: &str, topic: &str) -> Answer {
        self.exec(
            self.client
                .post(endpoint)
                .header("content-type", "application/json")
                .header("TTL", "2592000")
                .header("Content-Encoding", "aes128gcm")
                .header("Urgency", "high")
                .header("Topic", topic)
                .body(body.to_string()),
        )
    }
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).chars().take(300).collect()
}

fn main() {
    let mut gateway = "https://push.vernam.chat".to_string();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--gateway" => gateway = args.next().expect("--gateway <url>"),
            _ => panic!("unknown argument {a}"),
        }
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(60))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("client");
    let mut run = Run { client, passed: 0, failed: 0 };

    // 1. Gateway health and source.
    let mut lat = Vec::new();
    let mut last = None;
    for _ in 0..10 {
        let a = run.exec(run.client.get(format!("{gateway}/health")));
        lat.push(a.ms);
        last = Some(a);
    }
    let a = last.unwrap();
    let health: serde_json::Value = serde_json::from_slice(&a.body).unwrap_or_default();
    run.check(
        "gateway /health",
        a.status == 200 && health["status"] == "ok" && health["mode"] == "dry-run",
        format!("{} {} (median of 10: {:.0} ms)", a.status, text(&a.body), median(lat)),
    );
    let a = run.exec(run.client.get(format!("{gateway}/source")));
    let source: serde_json::Value = serde_json::from_slice(&a.body).unwrap_or_default();
    run.check(
        "gateway /source",
        a.status == 200
            && source["license"] == "AGPL-3.0-only"
            && source["commit"].as_str().is_some_and(|c| c.len() == 40),
        format!("{} {} ({:.0} ms)", a.status, text(&a.body), a.ms),
    );

    // 2. Registrations, built by vernam-push.
    let apns = PushProvider::Apns {
        token: hex(&random_bytes::<32>()),
        topic: "chat.vernam.signal".into(),
        environment: ApnsEnvironment::Sandbox,
    };
    let fcm_token = format!(
        "{}:APA91b{}",
        &hex(&random_bytes::<11>())[..22],
        hex(&random_bytes::<64>())
    );
    let fcm = PushProvider::Fcm { token: fcm_token, app_id: "chat.vernam.android".into() };
    let mut regs: Vec<(&str, GatewayRegistration)> = Vec::new();
    for (name, provider) in [("APNs", &apns), ("FCM", &fcm)] {
        let req = gateway_register_request(&gateway, provider).expect("builder");
        let a = run.send(&req);
        let parsed = parse_gateway_register(&gateway, provider, a.status, &a.body);
        let detail = match &parsed {
            Ok(r) => format!("{} endpoint {}/push/<43 chars> ({:.0} ms)", a.status, gateway, a.ms)
                + if r.id().len() == 43 { "" } else { " BAD ID LENGTH" },
            Err(e) => format!("{} {:?} {}", a.status, e, text(&a.body)),
        };
        run.check(&format!("register {name}"), parsed.is_ok(), detail);
        if let Ok(r) = parsed {
            regs.push((name, r));
        }
    }
    let bad = PushProvider::Apns {
        token: hex(&random_bytes::<32>()),
        topic: "org.example.other".into(),
        environment: ApnsEnvironment::Production,
    };
    let a = run.send(&gateway_register_request(&gateway, &bad).unwrap());
    let parsed = parse_gateway_register(&gateway, &bad, a.status, &a.body);
    run.check(
        "register refuses a topic not in allowed_topics",
        a.status == 400 && parsed.is_err(),
        format!("{} {:?} {}", a.status, parsed.err(), text(&a.body)),
    );

    // 3. MollySocket-style wakes to each endpoint: urgent pushes, test and 4409 do not.
    for (name, r) in &regs {
        for (body, topic) in [
            (r#"{"urgent":true}"#, "mollysocket"),
            (r#"{"test":true}"#, "test"),
            (r#"{"code":4409}"#, "4409"),
        ] {
            let a = run.wake(&r.endpoint, body, topic);
            run.check(
                &format!("wake {name} {body}"),
                a.status == 201,
                format!("{} ({:.0} ms)", a.status, a.ms),
            );
        }
    }
    let a = run.wake(&format!("{gateway}/push/{}", "A".repeat(43)), r#"{"urgent":true}"#, "mollysocket");
    run.check("wake unknown id", a.status == 404, format!("{} ({:.0} ms)", a.status, a.ms));

    // 4. Delete the registrations; a wake then gets 404 (MollySocket's "removed").
    for (name, r) in &regs {
        let a = run.send(&gateway_delete_request(r));
        run.check(
            &format!("delete {name}"),
            a.status == 204 && parse_gateway_delete(a.status).is_ok(),
            format!("{} ({:.0} ms)", a.status, a.ms),
        );
        let a = run.wake(&r.endpoint, r#"{"urgent":true}"#, "mollysocket");
        run.check(&format!("wake {name} after delete"), a.status == 404, format!("{}", a.status));
        let a = run.send(&gateway_delete_request(r));
        run.check(
            &format!("delete {name} again (404 counts as done)"),
            a.status == 404 && parse_gateway_delete(a.status).is_ok(),
            format!("{}", a.status),
        );
    }

    println!("\n{} passed, {} failed", run.passed, run.failed);
    std::process::exit(if run.failed == 0 { 0 } else { 1 });
}
