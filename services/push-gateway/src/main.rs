// SPDX-License-Identifier: AGPL-3.0-only
use push_gateway::{config::Config, router, AppState};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

const USAGE: &str = "push-gateway [--config <file.toml>] [--dry-run]

Config: defaults, then the TOML file (--config or PUSH_GATEWAY_CONFIG), then
PUSH_GATEWAY_* environment variables (e.g. PUSH_GATEWAY_PUBLIC_URL).";

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let mut file = std::env::var_os("PUSH_GATEWAY_CONFIG").map(PathBuf::from);
    let mut dry_run = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--config" | "-c" => file = args.next().map(PathBuf::from),
            "--dry-run" => dry_run = true,
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("unknown argument {other}\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }

    let mut cfg = match Config::load(file.as_deref()) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("config error: {e}");
            return ExitCode::from(2);
        }
    };
    cfg.dry_run |= dry_run;
    if !cfg.public_url.starts_with("https://") {
        tracing::warn!(public_url = %cfg.public_url, "public_url is not https");
    }

    let state = match AppState::from_config(&cfg) {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("startup error: {e}");
            return ExitCode::from(1);
        }
    };
    let listener = match tokio::net::TcpListener::bind(&cfg.listen).await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("bind {}: {e}", cfg.listen);
            return ExitCode::from(1);
        }
    };
    if cfg.retention_days > 0 {
        let st = state.clone();
        let max_idle = (cfg.retention_days * 86_400) as i64;
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(3600));
            loop {
                tick.tick().await;
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                match st.store.purge_idle(now - max_idle) {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(n, "purged idle registrations"),
                    Err(e) => tracing::error!(error = %e, "purge failed"),
                }
            }
        });
    }
    tracing::info!(
        listen = %cfg.listen,
        providers = %state.providers.mode().join("+"),
        "push-gateway started"
    );
    let served = axum::serve(listener, router(state.clone()))
        .with_graceful_shutdown(shutdown())
        .await;
    match served {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("server error: {e}");
            ExitCode::from(1)
        }
    }
}

async fn shutdown() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}
