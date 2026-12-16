//! The RemixCloud remote MCP server.
//!
//! It serves the agent kit's tools over Streamable HTTP at `/mcp`.
//! It is an OAuth protected resource: each call carries a Keycloak token
//! for audience `remixcloud-mcp`. The server checks it against the realm's keys,
//! exchanges it for the cluster and the portal, then runs the tool as that person.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

mod auth;
mod config;
mod error;
mod logged;
mod realm;
mod routes;
mod server;
mod sessions;

use axum::Router;

pub use auth::{Caller, SCOPES};
pub use config::Config;
pub use error::Error;
pub use server::Server;

/// The server's routes: `/mcp`, the discovery documents and `/healthz`.
pub fn router(config: &Config, server: &Server) -> Router {
    routes::build(config, server)
}
