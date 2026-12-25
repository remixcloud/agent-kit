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
use crate::names::{address, check_host, check_organization, check_project};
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

/// What the portal says of a planned change.
#[derive(Debug)]
pub enum Answer {
    /// It raises the bill, and waits for its approval on the page this names.
    Kept(Value),
    /// It doesn't raise the bill, so a yes in the chat is enough.
    NoRaise,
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

    /// The first project's connected repo, branch and folder, the last deployed commit and the encryption key.
    pub async fn git(&self, organization: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/tenant/github");
        self.read(&["orgs", organization, "github"], "deploy status", &panel)
            .await
    }

    /// The same for any project, by its ID from `projects`.
    pub async fn project_git(&self, organization: &str, project: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        check_project(project)?;
        let panel = format!("orgs/{organization}/projects/{project}/github");
        let path = ["orgs", organization, "projects", project, "github"];
        self.read(&path, "deploy status", &panel).await
    }

    /// The organization's projects.
    pub async fn projects(&self, organization: &str) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/projects");
        self.read(&["orgs", organization, "projects"], "projects", &panel)
            .await
    }

    /// Creates a project.
    pub async fn create_project(&self, organization: &str, body: &Value) -> Result<Value, Error> {
        check_organization(organization)?;
        let panel = format!("orgs/{organization}/projects/new");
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

    /// One domain, as the list has it.
    pub async fn domain(
        &self,
        organization: &str,
        host: &str,
        project: Option<&str>,
    ) -> Result<Value, Error> {
        check_organization(organization)?;
        check_host(host)?;
        let panel = format!("orgs/{organization}/domains");
        let path = ["orgs", organization, "domains", host];
        let query: Vec<(&str, &str)> = project.map(|name| ("project", name)).into_iter().collect();
        self.send_with(Method::GET, &path, &query, None, "domains", &panel)
            .await
    }

    /// Drops a domain, or one address under it. `project` names one of two projects that have it.
    pub async fn remove_domain(
        &self,
        organization: &str,
        host: &str,
        project: Option<&str>,
    ) -> Result<Value, Error> {
        check_organization(organization)?;
        check_host(host)?;
        let panel = format!("orgs/{organization}/domains");
        let path = ["orgs", organization, "domains", host];
        let query: Vec<(&str, &str)> = project.map(|name| ("project", name)).into_iter().collect();
        self.send_with(
            Method::DELETE,
            &path,
            &query,
            None,
            "removing domains",
            &panel,
        )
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

    /// Asks about a planned change. One that raises the bill is kept until an owner or an admin approves it,
    /// on the page the answer names. The portal goes by its own price list, so it alone says which do.
    pub async fn ask_change(&self, body: &Value) -> Result<Answer, Error> {
        let path = ["changes"];
        let answer = self.send(Method::POST, &path, Some(body), "approving changes", "");
        match answer.await {
            Ok(kept) => Ok(Answer::Kept(kept)),
            Err(error) if error.breaks("price_not_raised") => Ok(Answer::NoRaise),
            Err(error) => Err(error),
        }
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

    /// Sends a request to checked path segments.
    async fn send(
        &self,
        method: Method,
        segments: &[&str],
        body: Option<&Value>,
        what: &str,
        panel: &str,
    ) -> Result<Value, Error> {
        self.send_with(method, segments, &[], body, what, panel)
            .await
    }

    /// The same with query parameters. A route the API does not serve yet, or no
    /// token at all, answers `NotAvailable`.
    async fn send_with(
        &self,
        method: Method,
        segments: &[&str],
        query: &[(&str, &str)],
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
            .query(query)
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
        "above_room" => describe_left(&body["left"]),
        "invalid_request" => describe_invalid(&body),
        other => explain(other).map_or_else(|| other.replace('_', " "), str::to_string),
    };
    Err(Error::Api {
        service: "the portal API",
        status: status.as_u16(),
        reason,
        rule: body["rule"].as_str().map(str::to_string),
        message,
    })
}

/// Which field the API refused and why. The rule is a code such as `whole_domain_only`.
fn describe_invalid(body: &Value) -> String {
    let field = body["field"].as_str().unwrap_or("the request");
    let rule = body["rule"].as_str().unwrap_or("not valid");
    let words = explain_rule(rule).map_or_else(|| rule.replace('_', " "), str::to_string);
    format!("`{field}` was refused: {words}")
}

/// What a rule about a domain or an app's size means, or nothing for other rules.
pub(crate) fn explain_rule(rule: &str) -> Option<&'static str> {
    Some(match rule {
        "required" => "it is needed here, so pass it too",
        "not_a_host" => "write a domain, such as example.com",
        "reserved" => "that is a name of RemixCloud's; use a domain of the person's",
        "public_suffix" => {
            "that is an ending many people share, such as co.uk; use the domain the person bought"
        }
        "whole_domain_only" => {
            "our nameservers take a whole domain, such as example.com; connect a name inside one with records"
        }
        "wildcard_too_deep" => {
            "a star works only right in front of a domain, such as *.example.com"
        }
        "wildcard_needs_a_cluster" => "a star can point only at a cluster; use one name instead",
        "ambiguous" => "a static site and a container server have this name; pass `kind` too",
        "one_name_only" => {
            "under a project's free address only one word without a dot works, such as shop"
        }
        "has_its_own_name" => {
            "a cluster has a name of its project's free address already; choose an app or a server"
        }
        "ends_in_domain" => "the name repeats the domain at its end; write it once",
        "other_target" => "that kind doesn't fit the target; `kind` is only for an app",
        "not_an_app" => "a redirect goes to an address, so it takes no `kind`",
        "too_long" => "the name is too long for DNS; use a shorter one",
        "same_host" => "a redirect can't go to its own address",
        "loop" => "that address already redirects here, so visitors would go in circles",
        "not_a_server" => "only a server takes a port",
        "not_a_redirect" => "only a redirect is permanent or not",
        "prices_changed_update_remix" => {
            "our prices changed, and this version of the agent kit quotes the old ones; tell the person to update `remix`, then plan the change again"
        }
        "too_much_vcpu" => {
            "an app may have one vCPU for each GB of its memory, and always one; choose less vCPU or more memory"
        }
        _ => return None,
    })
}

/// What a refusal means, in words an agent can pass on, or nothing for other codes.
pub fn explain(reason: &str) -> Option<&'static str> {
    Some(match reason {
        "no_tenant" => {
            "the organization has no first project yet; an owner or an admin orders it in the panel"
        }
        "main_not_ready" => "the first project is not ready yet; try again in a minute",
        "project_name_taken" => "the organization has a project with this name; choose another",
        "project_name_in_use" => {
            "a cluster or an app in the first project has the address this name would get; choose another"
        }
        "too_many_projects" => "the organization has as many projects as it can have",
        "above_room" => {
            "nothing is left of the organization's limits; raise them in the panel, or lower a project's"
        }
        "usage_unknown" => "we can't tell what is left right now; try again in a few minutes",
        "billing_not_ready" => {
            "the organization has no card yet; someone who manages billing adds one in the panel"
        }
        "organization_suspended" => {
            "the organization is suspended; someone who manages billing pays the open invoice in the panel"
        }
        "organization_closed" => "the organization is closed",
        "organization_inactive" => {
            "the organization is suspended or closed, so nothing can change; an owner finds the reason on the billing page"
        }
        "already_added" => {
            "it is there already; list_domains shows it, and the person changes what it points at in the panel"
        }
        "zone_taken" => {
            "another account has this domain, or asked RemixCloud to run its DNS; add it with the way `records`, whose TXT record shows that it is the person's"
        }
        "zone_in_project" => {
            "another project of the organization has this domain; list_domains shows which. To move it, remove it there first and then add it here; it stops until then, so ask the person"
        }
        "zone_kept" => {
            "another account had this domain before, and it still uses RemixCloud's nameservers, so the name is kept for that account; its new owner sets other nameservers where they bought it and adds it a week later, or at once with the way `records`, or writes to hello@remixcloud.com"
        }
        "too_many_waiting" => {
            "too many of the organization's domains wait for their proof; finish or remove one first"
        }
        "too_many_addresses" => {
            "the domain has as many addresses as one can have; remove one first"
        }
        "target_unknown" => {
            "nothing in this project has that name; list_apps names them, and a new one can be used after about a minute"
        }
        "name_reserved" => {
            "an app, a project or a cluster of the organization uses that name; choose another"
        }
        "record_in_way" => {
            "the domain has a DNS record with that name already; the person removes it on the domain's page in the panel first"
        }
        "caa_blocks" => {
            "the domain's CAA records don't let us secure it; the person adds one on its page in the panel, with the tag issue and the value letsencrypt.org"
        }
        _ => return None,
    })
}

/// Why limits past what is left were refused, with the largest that fit when any do.
fn describe_left(left: &Value) -> String {
    match (
        left["cpu"].as_u64(),
        left["memoryGib"].as_u64(),
        left["storageGib"].as_u64(),
    ) {
        (Some(cpu), Some(memory), Some(disk)) => format!(
            "the limits are past what is left of the organization's; the largest that fit are {cpu} vCPU, {memory} GB of memory and {disk} GB of disk"
        ),
        _ => explain("above_room").unwrap_or_default().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_project_says_what_is_left() {
        let left = serde_json::json!({ "cpu": 4, "memoryGib": 6, "storageGib": 25 });
        assert!(
            describe_left(&left).ends_with("4 vCPU, 6 GB of memory and 25 GB of disk"),
            "{}",
            describe_left(&left)
        );
        assert!(describe_left(&Value::Null).starts_with("nothing is left"));
        assert_eq!(explain("not_found"), None);
    }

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
            template("orgs/0b1c/projects"),
            template("orgs/{id}/projects")
        );
        assert_eq!(
            template("changes/{change}/approve"),
            template("changes/7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e01/approve")
        );
    }
}
