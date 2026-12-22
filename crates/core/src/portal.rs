//! The portal API: organizations, people, domains, the git connection, usage, invoices,
//! and the approvals of changes that raise the bill.
//!
//! Its token is a panel token (`rcp_`, `rco_`) or a Keycloak token for audience `remixcloud-api`.
//! Routes that are not live yet answer `Error::NotAvailable` with the panel page that does it.
//! Which routes are live comes from the API's own OpenAPI document, read once per client.

use std::collections::HashSet;

use reqwest::{Method, Response};
use serde_json::Value;
use tokio::sync::OnceCell;
use url::Url;

use crate::Error;
use crate::names::{address, check_host, check_organization};
use crate::plan::check_approval;

/// A client of the portal API.
#[derive(Debug)]
pub struct PortalClient {
    http: reqwest::Client,
    base: Url,
    panel: String,
    token: Option<String>,
    routes: OnceCell<HashSet<String>>,
}

/// Routes the portal opened to tokens first, live whether or not the OpenAPI document is.
const LIVE: [&str; 3] = ["GET tokens/current", "GET orgs", "GET orgs/{}/people"];

impl PortalClient {
    /// A client for the API at `base` (ending in `/api/`), with links into `panel`.
    pub fn new(http: reqwest::Client, base: Url, panel: String, token: Option<String>) -> Self {
        Self {
            http,
            base,
            panel,
            token,
            routes: OnceCell::new(),
        }
    }

    /// The address of a panel page, for a person to open.
    pub fn panel_link(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.panel.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }

    /// The panel token this client holds, when it holds one.
    pub async fn current_token(&self) -> Result<Value, Error> {
        self.read(
            &["tokens", "current"],
            "the token's details",
            "settings/tokens",
        )
        .await
    }

    /// The organizations this person or token reaches.
    pub async fn organizations(&self) -> Result<Value, Error> {
        self.read(&["orgs"], "organizations", "").await
    }

    /// The people of one organization and their roles.
    pub async fn people(&self, organization: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/people");
        self.read(
            &["orgs", organization, "people"],
            "the list of people",
            &panel,
        )
        .await
    }

    /// The connected repo, branch and folder, the last deployed commit and the encryption key.
    pub async fn git(&self, organization: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/tenant/github");
        self.read(&["orgs", organization, "github"], "deploy status", &panel)
            .await
    }

    /// The organization's projects.
    pub async fn projects(&self, organization: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}");
        self.read(&["orgs", organization, "projects"], "projects", &panel)
            .await
    }

    /// Creates a project.
    pub async fn create_project(&self, organization: &str, body: &Value) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}");
        let path = ["orgs", organization, "projects"];
        self.send(Method::POST, &path, Some(body), "creating projects", &panel)
            .await
    }

    /// The organization's domains with their targets, records and proof.
    pub async fn domains(&self, organization: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/domains");
        self.read(&["orgs", organization, "domains"], "domains", &panel)
            .await
    }

    /// Asks for a domain and returns the records to set.
    pub async fn add_domain(&self, organization: &str, body: &Value) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/domains");
        let path = ["orgs", organization, "domains"];
        self.send(Method::POST, &path, Some(body), "adding domains", &panel)
            .await
    }

    /// Drops a domain.
    pub async fn remove_domain(&self, organization: &str, host: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        check_host(host)?;
        let panel = format!("orgs/{organization}/domains");
        let path = ["orgs", organization, "domains", host];
        self.send(Method::DELETE, &path, None, "removing domains", &panel)
            .await
    }

    /// The month so far, per app, against the limits.
    pub async fn usage(&self, organization: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/usage");
        self.read(&["orgs", organization, "usage"], "usage", &panel)
            .await
    }

    /// Invoices and the next charge.
    pub async fn invoices(&self, organization: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/billing");
        self.read(&["orgs", organization, "invoices"], "invoices", &panel)
            .await
    }

    /// Keeps a planned change that raises the bill until an owner or an admin approves it,
    /// and answers with its ID and the portal page where they do.
    pub async fn ask_change(&self, body: &Value) -> Result<Value, Error> {
        let path = ["changes"];
        self.send(Method::POST, &path, Some(body), "approving changes", "")
            .await
    }

    /// Where a planned change stands: waiting, approved, declined, expired or used.
    pub async fn change(&self, id: &str) -> Result<Value, Error> {
        check_approval(id)?;
        self.read(&["changes", id], "approving changes", "").await
    }

    /// Marks an approved change used, right before it applies. An approval is good for one change.
    pub async fn use_change(&self, id: &str) -> Result<Value, Error> {
        check_approval(id)?;
        let path = ["changes", id, "use"];
        self.send(Method::POST, &path, None, "approving changes", "")
            .await
    }

    /// A GET that answers `NotAvailable` for a route that is not live.
    async fn read(&self, segments: &[&str], what: &str, panel: &str) -> Result<Value, Error> {
        self.send(Method::GET, segments, None, what, panel).await
    }

    /// Sends a request to checked path segments. A route the API does not serve yet,
    /// or no token at all, answers `NotAvailable`.
    async fn send(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<&Value>,
        what: &str,
        panel: &str,
    ) -> Result<Value, Error> {
        let not_available = || Error::NotAvailable {
            what: what.to_string(),
            panel: self.panel_link(panel),
        };
        let Some(token) = &self.token else {
            return Err(not_available());
        };
        if !self.serves(&method, segments).await {
            return Err(not_available());
        }
        let mut request = self
            .http
            .request(method, address(&self.base, segments)?)
            .bearer_auth(token)
            .header("Accept", "application/json");
        if let Some(body) = body {
            request = request.json(body);
        }
        checked(request.send().await?).await
    }

    /// True when the API serves `method` on these segments, by its OpenAPI document or the list above.
    async fn serves(&self, method: &Method, segments: &[&str]) -> bool {
        let route = format!("{method} {}", template(&segments.join("/")));
        if LIVE.contains(&route.as_str()) {
            return true;
        }
        let routes = self.routes.get_or_init(|| self.read_routes()).await;
        routes.contains(&route)
    }

    /// Reads `openapi.json` into `METHOD template` lines, or nothing when it is not served.
    async fn read_routes(&self) -> HashSet<String> {
        let Ok(url) = address(&self.base, &["openapi.json"]) else {
            return HashSet::new();
        };
        let Ok(response) = self.http.get(url).send().await else {
            return HashSet::new();
        };
        let Ok(document) = response.json::<Value>().await else {
            return HashSet::new();
        };
        let Some(paths) = document.get("paths").and_then(Value::as_object) else {
            return HashSet::new();
        };
        let mut routes = HashSet::new();
        for (path, operations) in paths {
            let path = path.trim_start_matches('/').trim_start_matches("api/");
            for method in operations
                .as_object()
                .map(|operations| operations.keys())
                .into_iter()
                .flatten()
            {
                routes.insert(format!("{} {}", method.to_uppercase(), template(path)));
            }
        }
        routes
    }
}

/// A path with each parameter, `{id}` or a concrete id after a collection name, replaced by `{}`.
fn template(path: &str) -> String {
    const COLLECTIONS: [&str; 5] = ["orgs", "domains", "tokens", "projects", "changes"];
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    let mut out = Vec::with_capacity(parts.len());
    for (index, part) in parts.iter().enumerate() {
        let after_collection =
            index > 0 && COLLECTIONS.contains(&parts[index - 1]) && *part != "current";
        if part.starts_with('{') || part.starts_with(':') || after_collection {
            out.push("{}");
        } else {
            out.push(part);
        }
    }
    out.join("/")
}

/// Reads a JSON answer, or turns an error answer into `Error::Api`.
async fn checked(response: Response) -> Result<Value, Error> {
    let status = response.status();
    let text = response.text().await?;
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if status.is_success() {
        return Ok(body);
    }
    let reason = body
        .get("error")
        .and_then(Value::as_str)
        .unwrap_or("error")
        .to_string();
    let message = match reason.as_str() {
        "invalid_token" => {
            "the portal token is unknown, revoked or expired; sign in again".to_string()
        }
        "insufficient_scope" => "the portal token lacks the `resources` scope for this".to_string(),
        "rate_limited" => "too many requests; wait a minute".to_string(),
        other => other.replace('_', " "),
    };
    Err(Error::Api {
        service: "the portal API",
        status: status.as_u16(),
        reason,
        message,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_paths() {
        assert_eq!(template("orgs/0b1c/people"), "orgs/{}/people");
        assert_eq!(
            template("/api/orgs/{id}/domains/{host}".trim_start_matches("/api/")),
            "orgs/{}/domains/{}"
        );
        assert_eq!(
            template("orgs/:id/domains/example.com"),
            "orgs/{}/domains/{}"
        );
        assert_eq!(template("tokens/current"), "tokens/current");
        assert_eq!(template("changes"), "changes");
        assert_eq!(
            template("changes/{change}/approve"),
            template("changes/7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e01/approve")
        );
    }
}
