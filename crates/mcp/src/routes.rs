//! The routes: `/mcp` behind the token check, the public discovery documents, and `/healthz`.

use std::sync::Arc;

use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router, middleware};
use remix_core::config::Endpoints;
use remix_core::mcp::ToolServer;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use serde_json::{Value, json};
use url::Url;

use crate::auth::{SCOPES, authenticate};
use crate::config::Config;
use crate::logged::Logged;
use crate::server::Server;

/// The public documents, built once.
struct Documents {
    /// RFC 9728 protected resource metadata for `/mcp`.
    resource: Value,
    /// Where the CLI signs in and what it talks to.
    discovery: Value,
}

/// Every route of the server.
pub fn build(config: &Config, server: &Server) -> Router {
    let documents = Arc::new(Documents {
        resource: describe_resource(config),
        discovery: describe_platform(config, &server.cluster_ca),
    });
    let public = Router::new()
        .route("/.well-known/oauth-protected-resource", get(serve_resource))
        .route(
            "/.well-known/oauth-protected-resource/mcp",
            get(serve_resource),
        )
        .route("/.well-known/remixcloud", get(serve_discovery))
        .with_state(documents)
        .route("/healthz", get(|| async { "ok" }));
    let protected = Router::new()
        .route_service("/mcp", build_service(config, server))
        .route_layer(middleware::from_fn_with_state(
            server.gate.clone(),
            authenticate,
        ));
    public.merge(protected)
}

/// The MCP service: stateless, so any replica answers any request, and JSON answers where it can.
fn build_service(
    config: &Config,
    server: &Server,
) -> StreamableHttpService<Logged, NeverSessionManager> {
    let tools = Logged::new(ToolServer::new(server.sessions.clone()));
    let settings = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts(list_hosts(&config.public))
        .with_cancellation_token(server.shutdown.child_token());
    StreamableHttpService::new(move || Ok(tools.clone()), Arc::default(), settings)
}

/// The `Host` values `/mcp` accepts: the public host, with its port when it names one.
fn list_hosts(public: &Url) -> Vec<String> {
    match (public.host_str(), public.port()) {
        (Some(host), Some(port)) => vec![format!("{host}:{port}")],
        (Some(host), None) => vec![host.to_string()],
        (None, _) => vec!["localhost".to_string()],
    }
}

fn describe_resource(config: &Config) -> Value {
    json!({
        "resource": config.resource(),
        "authorization_servers": [config.issuer],
        "scopes_supported": SCOPES,
        "bearer_methods_supported": ["header"],
        "resource_name": "RemixCloud",
    })
}

fn describe_platform(config: &Config, cluster_ca: &str) -> Value {
    json!({
        "issuer": config.issuer,
        "cluster": config.public_cluster,
        "cluster_ca": cluster_ca,
        "portal": config.public_portal,
        "panel": config.panel,
        "client": Endpoints::default().client,
        "mcp": config.resource(),
    })
}

async fn serve_resource(State(documents): State<Arc<Documents>>) -> Json<Value> {
    Json(documents.resource.clone())
}

async fn serve_discovery(State(documents): State<Arc<Documents>>) -> Json<Value> {
    Json(documents.discovery.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_the_public_host() {
        let host = |text: &str| list_hosts(&Url::parse(text).unwrap());
        assert_eq!(
            host("https://mcp.remixcloud.com"),
            vec!["mcp.remixcloud.com"]
        );
        assert_eq!(host("http://127.0.0.1:8080"), vec!["127.0.0.1:8080"]);
    }
}
