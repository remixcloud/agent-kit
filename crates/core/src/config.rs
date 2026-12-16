//! Where the platform answers. Production by default, every address replaceable for tests.

use serde::{Deserialize, Serialize};

/// The addresses the toolkit talks to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Endpoints {
    /// The Keycloak realm agents sign in at.
    pub issuer: String,
    /// The API server that serves the CozyStack apps API.
    pub cluster: String,
    /// The portal API, with its `/api` prefix.
    pub portal: String,
    /// The panel, for links a person opens in the browser.
    pub panel: String,
    /// The public client the CLI signs in with.
    pub client: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            issuer: "https://keycloak.remixcloud.com/realms/cozy".into(),
            cluster: "https://api.remixcloud.com:6443".into(),
            portal: "https://app.remixcloud.com/api".into(),
            panel: "https://app.remixcloud.com".into(),
            client: "remixcloud-cli".into(),
        }
    }
}

/// The audience the cluster accepts.
pub const CLUSTER_AUDIENCE: &str = "kubernetes";

/// The audience the portal API accepts for Keycloak tokens.
pub const PORTAL_AUDIENCE: &str = "remixcloud-api";

/// The label that records which path manages an app.
pub const SOURCE_LABEL: &str = "remixcloud.com/source";

/// The label Flux sets on everything it applies.
pub const FLUX_LABEL: &str = "kustomize.toolkit.fluxcd.io/name";

/// The folder Connect GitHub reads by default.
pub const DEPLOY_FOLDER: &str = "deploy";
