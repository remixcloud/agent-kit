//! The RemixCloud agent kit's core.
//!
//! Everything the CLI, `remix mcp` and the remote MCP server share: sign-in with Keycloak,
//! the clients for the CozyStack apps API and the portal API, price estimates, signed plans,
//! the files of the repo path, and the one list of tools all three serve.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used))]

pub mod app;
pub mod apps;
pub mod config;
pub mod error;
pub mod identity;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod names;
pub mod oidc;
pub mod plan;
pub mod portal;
pub mod price;
pub mod quantity;
pub mod repo;
pub mod tools;

pub use error::Error;
