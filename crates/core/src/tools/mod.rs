//! The one list of tools, served by the CLI, `remix mcp` and the remote MCP server alike.
//!
//! Each tool has a name, a description written for an agent, a JSON schema for its input and
//! hints about what it changes. `call` runs one against a `Session`, the signed-in person's view.

mod access;
mod apps;
mod domains;
mod portal;
mod projects;
mod specs;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{Value, json};
use url::Url;

use crate::Error;
use crate::apps::AppsClient;
use crate::identity::{Holding, Person, Role};
use crate::plan::PlanKey;
use crate::portal::PortalClient;

pub use specs::{ToolSpec, specs};

/// Where the tools run, which decides what `write_app_file` does.
#[derive(Debug, Clone)]
pub enum Place {
    /// On the person's machine, in a checkout: files are written.
    Local { root: Option<PathBuf> },
    /// On the remote server: files are returned for the agent to commit.
    Remote,
}

/// How the tools reach the cluster: the address and the person's token for it.
#[derive(Debug, Clone)]
pub struct Cluster {
    pub http: reqwest::Client,
    pub base: Url,
    pub token: String,
}

/// The signed-in person's view of the platform, for one call or one CLI run.
#[derive(Debug)]
pub struct Session {
    pub person: Person,
    pub cluster: Cluster,
    pub portal: PortalClient,
    pub plans: PlanKey,
    pub place: Place,
    /// The tenant to use when a call names none and the person has several.
    pub tenant: Option<String>,
    /// The organization to use when a call names none and the person has several.
    pub organization: Option<String>,
    clients: Mutex<HashMap<String, Arc<AppsClient>>>,
}

impl Session {
    /// A session for `person`.
    pub fn new(
        person: Person,
        cluster: Cluster,
        portal: PortalClient,
        plans: PlanKey,
        place: Place,
    ) -> Self {
        Self {
            person,
            cluster,
            portal,
            plans,
            place,
            tenant: None,
            organization: None,
            clients: Mutex::new(HashMap::new()),
        }
    }

    /// What the person holds in the organization a call works in.
    pub fn holding(&self, tenant: Option<&str>) -> Result<Holding, Error> {
        self.person.pick(tenant.or(self.tenant.as_deref()))
    }

    /// The organization and the project a call works in, with the person's role there.
    pub fn scope(&self, tenant: Option<&str>, project: Option<&str>) -> Result<Scope, Error> {
        Scope::new(&self.holding(tenant)?, project)
    }

    /// The apps client for a namespace, made once per namespace.
    pub fn apps_at(&self, namespace: &str) -> Arc<AppsClient> {
        let mut clients = self.clients.lock();
        clients
            .entry(namespace.to_string())
            .or_insert_with(|| {
                Arc::new(AppsClient::new(
                    self.cluster.http.clone(),
                    self.cluster.base.clone(),
                    self.cluster.token.clone(),
                    namespace.to_string(),
                ))
            })
            .clone()
    }
}

/// A project a person reaches: the organization's tenant itself, or one of its sub-tenants.
#[derive(Debug, Clone)]
pub struct Scope {
    /// The organization's name, which is its first project's too.
    pub tenant: String,
    pub project: String,
    pub namespace: String,
    /// What the person may do in this project.
    pub role: Role,
}

impl Scope {
    /// The project named, or the one to work in when none is: the first, or the only one the person holds.
    fn new(held: &Holding, project: Option<&str>) -> Result<Self, Error> {
        let named = project.map(str::trim).filter(|name| !name.is_empty());
        let wanted = match named {
            Some(name) => Some(name).filter(|name| *name != held.name && *name != held.namespace),
            None => held.default_project()?,
        };
        let Some(name) = wanted else {
            return Ok(Self {
                tenant: held.name.clone(),
                project: held.name.clone(),
                namespace: held.namespace.clone(),
                role: held.role_in(None).ok_or_else(|| held.refuse(&held.name))?,
            });
        };
        let name = name
            .strip_prefix(&format!("{}-", held.namespace))
            .unwrap_or(name);
        let fine = name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && name.starts_with(|c: char| c.is_ascii_lowercase());
        if !fine {
            return Err(Error::Input(format!(
                "`{name}` is not a project name; list_projects names them"
            )));
        }
        Ok(Self {
            tenant: held.name.clone(),
            project: name.to_string(),
            namespace: format!("{}-{name}", held.namespace),
            role: held.role_in(Some(name)).ok_or_else(|| held.refuse(name))?,
        })
    }
}

/// What a tool call gives back: its JSON, and whether it failed.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub value: Value,
    pub failed: bool,
}

/// Runs one tool by name.
pub async fn call(session: &Session, name: &str, input: Value) -> Outcome {
    let input = if input.is_null() { json!({}) } else { input };
    let result = match name {
        "whoami" => portal::whoami(session).await,
        "list_projects" => projects::list_projects(session, input).await,
        "create_project" => projects::create_project(session, input).await,
        "list_kinds" => apps::list_kinds(session, input).await,
        "describe_kind" => apps::describe_kind(session, input).await,
        "list_apps" => apps::list_apps(session, input).await,
        "get_app" => apps::get_app(session, input).await,
        "plan_app" => apps::plan_app(session, input).await,
        "apply_app" => apps::apply_app(session, input).await,
        "delete_app" => apps::delete_app(session, input).await,
        "write_app_file" => apps::write_app_file(session, input).await,
        "power_server" => apps::power_server(session, input).await,
        "deploy_status" => portal::deploy_status(session, input).await,
        "connect_repo" => portal::connect_repo(session, input).await,
        "list_domains" => domains::list_domains(session, input).await,
        "add_domain" => domains::add_domain(session, input).await,
        "remove_domain" => domains::remove_domain(session, input).await,
        "list_people" => portal::list_people(session, input).await,
        "usage" => portal::usage(session, input).await,
        "list_invoices" => portal::list_invoices(session, input).await,
        other => Err(Error::Input(format!("there is no tool `{other}`"))),
    };
    outcome(result)
}

/// Turns a result into an outcome. A route that is not live yet is an answer, not a failure.
pub fn outcome(result: Result<Value, Error>) -> Outcome {
    match result {
        Ok(value) => Outcome {
            value,
            failed: false,
        },
        Err(Error::NotAvailable { what, panel }) => Outcome {
            value: json!({
                "available": false,
                "message": format!("{what} is not available to agents yet."),
                "panel": panel,
                "next": "Tell the person, in plain words, to open the panel link to do this in the browser.",
            }),
            failed: false,
        },
        Err(error) => {
            let reason = match &error {
                Error::Api { reason, .. } => reason.clone(),
                Error::Refused(_) => "refused".into(),
                Error::Input(_) => "invalid_input".into(),
                Error::SignedOut | Error::SignIn(_) => "sign_in".into(),
                Error::Account(_) => "account".into(),
                _ => "error".into(),
            };
            Outcome {
                value: json!({ "error": reason, "message": error.to_string() }),
                failed: true,
            }
        }
    }
}

/// Reads a tool's input into its argument type.
fn parse<T: serde::de::DeserializeOwned>(input: Value) -> Result<T, Error> {
    serde_json::from_value(input).map_err(|error| Error::Input(error.to_string()))
}
