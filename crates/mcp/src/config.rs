//! The server's settings, from flags or `REMIX_MCP_*` environment variables.

use std::net::SocketAddr;
use std::path::PathBuf;

use clap::Parser;
use url::Url;

/// Where the server listens, whom it trusts, and where it reaches the cluster and the portal.
///
/// Every default is a public address. A deployment inside the cluster sets the cluster
/// and portal addresses to their in-cluster ones. Secrets come only from files, never
/// from flags or environment values, and the server never logs them.
#[derive(Debug, Clone, Parser)]
#[command(
    name = "remix-mcp",
    version,
    about = "The RemixCloud remote MCP server"
)]
pub struct Config {
    /// The address to listen on.
    #[arg(long, env = "REMIX_MCP_LISTEN", default_value = "0.0.0.0:8080")]
    pub listen: SocketAddr,

    /// The address agents reach this server at, without the `/mcp` path.
    #[arg(
        long = "public-url",
        env = "REMIX_MCP_PUBLIC_URL",
        default_value = "https://mcp.remixcloud.com"
    )]
    pub public: Url,

    /// The Keycloak realm that signs callers' tokens, exactly as their `iss` claim names it.
    #[arg(
        long,
        env = "REMIX_MCP_ISSUER",
        default_value = "https://keycloak.remixcloud.com/realms/cozy"
    )]
    pub issuer: String,

    /// The audience a caller's token must carry.
    #[arg(long, env = "REMIX_MCP_AUDIENCE", default_value = "remixcloud-mcp")]
    pub audience: String,

    /// The confidential client the server exchanges tokens as.
    #[arg(
        long = "client-id",
        env = "REMIX_MCP_CLIENT_ID",
        default_value = "remixcloud-mcp"
    )]
    pub client: String,

    /// The file holding that client's secret.
    #[arg(
        long = "client-secret-file",
        env = "REMIX_MCP_CLIENT_SECRET_FILE",
        default_value = "/etc/remixcloud-mcp/client-secret"
    )]
    pub secret_file: PathBuf,

    /// The file holding the 32-byte key plan IDs are signed with, as base64 or 64 hex digits.
    #[arg(
        long = "plan-key-file",
        env = "REMIX_MCP_PLAN_KEY_FILE",
        default_value = "/etc/remixcloud-mcp/plan-key"
    )]
    pub key_file: PathBuf,

    /// The API server the server calls. Inside the cluster, its in-cluster address.
    #[arg(
        long = "cluster-url",
        env = "REMIX_MCP_CLUSTER_URL",
        default_value = "https://api.remixcloud.com:6443"
    )]
    pub cluster: Url,

    /// The PEM file of the API server's certificate authority.
    #[arg(
        long = "cluster-ca-file",
        env = "REMIX_MCP_CLUSTER_CA_FILE",
        default_value = "/etc/remixcloud-mcp/ca/ca.crt"
    )]
    pub cluster_ca: PathBuf,

    /// The API server's public address, for the CLI's discovery document.
    #[arg(
        long = "public-cluster-url",
        env = "REMIX_MCP_PUBLIC_CLUSTER_URL",
        default_value = "https://api.remixcloud.com:6443"
    )]
    pub public_cluster: String,

    /// The portal API the server calls, with its `/api/` prefix. Inside the cluster, its service address.
    #[arg(
        long = "portal-url",
        env = "REMIX_MCP_PORTAL_URL",
        default_value = "https://app.remixcloud.com/api/"
    )]
    pub portal: Url,

    /// The portal API's public address, for the CLI's discovery document.
    #[arg(
        long = "public-portal-url",
        env = "REMIX_MCP_PUBLIC_PORTAL_URL",
        default_value = "https://app.remixcloud.com/api"
    )]
    pub public_portal: String,

    /// The panel, for links a person opens in the browser.
    #[arg(
        long = "panel-url",
        env = "REMIX_MCP_PANEL_URL",
        default_value = "https://app.remixcloud.com"
    )]
    pub panel: String,
}

impl Config {
    /// This server's MCP address, the `resource` its tokens are for.
    pub fn resource(&self) -> String {
        format!("{}/mcp", self.origin())
    }

    /// The address of the protected resource metadata for `/mcp`.
    pub fn metadata(&self) -> String {
        format!("{}/.well-known/oauth-protected-resource/mcp", self.origin())
    }

    /// The public address without a trailing slash.
    fn origin(&self) -> &str {
        self.public.as_str().trim_end_matches('/')
    }
}
