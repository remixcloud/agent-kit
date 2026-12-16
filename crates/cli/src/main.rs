//! `remix`: RemixCloud from a terminal.
//!
//! Commands for people and agents, each running one tool of the core with JSON in and out, a live
//! screen with no command, and `remix mcp`, which serves the same tools to a local agent over stdio.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]

mod callback;
mod commands;
mod exit;
mod kubeconfig;
mod login;
mod options;
mod output;
mod realm;
mod serve;
mod session;
mod settings;
mod store;
mod target;
mod tui;

use std::process::ExitCode;

use clap::Parser;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    let options = options::Options::parse();
    start_logs();
    match commands::run(options).await {
        Ok(exit) => exit.into(),
        Err(error) => {
            output::print_error(&error);
            exit::classify(&error).into()
        }
    }
}

/// Sends logs to standard error, warnings and worse unless `REMIX_LOG` asks for more.
fn start_logs() {
    let filter = EnvFilter::try_from_env("REMIX_LOG").unwrap_or_else(|_| EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .init();
}
