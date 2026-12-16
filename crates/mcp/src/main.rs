//! `remix-mcp`: the RemixCloud remote MCP server.

use std::future::pending;

use anyhow::Result;
use clap::Parser;
use remix_mcp::{Config, Server, router};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing_subscriber::filter::{EnvFilter, LevelFilter};
use tracing_subscriber::fmt;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

#[tokio::main]
async fn main() -> Result<()> {
    start_logging();
    let config = Config::parse();
    let server = Server::load(&config)?;
    server.warm();
    let listener = TcpListener::bind(config.listen).await?;
    tracing::info!(
        address = %config.listen,
        public = %config.public,
        issuer = %config.issuer,
        "listening"
    );
    axum::serve(listener, router(&config, &server))
        .with_graceful_shutdown(watch_signals(server.shutdown()))
        .await?;
    tracing::info!("stopped");
    Ok(())
}

/// Logs JSON lines to stdout at info or quieter. `RUST_LOG` may lower
/// the level but never raise it, since dependencies log request bodies
/// and headers at debug, and those can hold tokens and the person's values.
fn start_logging() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(LevelFilter::INFO)
        .with(filter)
        .with(fmt::layer().json().with_current_span(false))
        .init();
}

/// Waits for SIGTERM or Ctrl-C, then closes open MCP streams so the server can drain.
async fn watch_signals(shutdown: CancellationToken) {
    tokio::select! {
        () = watch_sigterm() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    tracing::info!("stopping");
    shutdown.cancel();
}

#[cfg(unix)]
async fn watch_sigterm() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut terminate) => {
            terminate.recv().await;
        }
        Err(error) => {
            tracing::warn!(%error, "cannot listen for SIGTERM");
            pending::<()>().await;
        }
    }
}

#[cfg(not(unix))]
async fn watch_sigterm() {
    pending::<()>().await;
}
