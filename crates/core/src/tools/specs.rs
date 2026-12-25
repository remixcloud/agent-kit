//! The tools' names, descriptions, input schemas and hints.

use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::apps::Power;

/// One tool as an MCP server lists it.
#[derive(Debug, Clone, Serialize)]
pub struct ToolSpec {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
    /// It only reads.
    pub read_only: bool,
    /// It can lose data or stop service.
    pub destructive: bool,
    /// Calling it twice does what calling it once does.
    pub idempotent: bool,
}

/// No input.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nothing {}

/// Picks a tenant when the person reaches several.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct InTenant {
    /// The tenant's short name, such as `acme`. Leave it out when the person has one tenant.
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

/// Picks an organization when the person belongs to several.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct InOrganization {
    /// The organization's ID from `whoami`. Leave it out when the person has one.
    pub organization: Option<String>,
}

/// Picks a project of an organization.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct InProject {
    /// The organization's ID from `whoami`. Leave it out when the person has one.
    pub organization: Option<String>,
    /// The first project's name, such as `acme`, to pick its organization without the ID.
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

/// Picks the organization whose projects to list.
#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct ListProjects {
    /// The organization's ID from `whoami`. Leave it out when the person has one.
    pub organization: Option<String>,
    /// The first project's name, such as `acme`, to pick its organization without the ID.
    pub tenant: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NewProject {
    /// The project's name: lower case letters and digits, starting with a letter, 3 to 20 long. It can't change later.
    pub name: String,
    /// The most vCPU it may run. Leave each limit out to start with a quarter of the organization's.
    pub cpu: Option<u32>,
    /// The most memory it may run, in GB.
    pub memory_gb: Option<u32>,
    /// The most disk it may hold, in GB.
    pub disk_gb: Option<u32>,
    /// True when it will run its own Kubernetes cluster. The organization's limits must include one that no other project uses.
    pub cluster: Option<bool>,
    /// The organization's ID from `whoami`. Leave it out when the person has one.
    pub organization: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DescribeKind {
    /// The kind, such as `Postgres`, `VMInstance` or `Bucket`.
    pub kind: String,
    /// True for the full JSON schema as well as the summary of top-level settings.
    #[serde(default)]
    pub full: bool,
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListApps {
    /// Only apps of this kind.
    pub kind: Option<String>,
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct OneApp {
    /// The app's kind, such as `Postgres`.
    pub kind: String,
    /// The app's name.
    pub name: String,
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Change {
    /// The app's kind, such as `Postgres`.
    pub kind: String,
    /// The app's name: lower case letters, digits and dashes.
    pub name: String,
    /// The settings. For a new app, everything you want to set; the rest takes its default.
    /// For an existing app, only what changes, as a JSON merge patch: `null` removes a setting.
    pub values: Map<String, Value>,
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Apply {
    /// The app's kind, the same as in `plan_app`.
    pub kind: String,
    /// The app's name, the same as in `plan_app`.
    pub name: String,
    /// The same values you passed to `plan_app`.
    pub values: Map<String, Value>,
    /// The `plan_id` that `plan_app` returned. One that waits for an approval in the panel holds for an hour, any other for 15 minutes.
    pub plan_id: String,
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct Delete {
    /// The app's kind.
    pub kind: String,
    /// The app's name.
    pub name: String,
    /// The app's name again, exactly, to confirm the person wants it and its data gone.
    pub confirm_name: String,
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WriteFile {
    /// The app's kind, such as `Postgres`.
    pub kind: String,
    /// The app's name.
    pub name: String,
    /// The app's full settings; anything left out takes its default.
    pub values: Map<String, Value>,
    /// The folder your repo deploys from. `deploy` unless the person chose another.
    pub folder: Option<String>,
    /// True to overwrite the file when it exists.
    #[serde(default)]
    pub replace: bool,
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PowerServer {
    /// The VMInstance app's name.
    pub name: String,
    /// What to do.
    pub action: Power,
    pub tenant: Option<String>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
}

/// Where a domain points.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    /// A static site or a container server.
    App,
    /// A virtual server, at one of its ports.
    Server,
    /// The person's Kubernetes cluster.
    Cluster,
    /// Another address, with the path and the query kept.
    Redirect,
}

/// How the person connects the domain.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Way {
    /// Records at the person's DNS: a TXT record as proof, and one record for each address.
    #[serde(alias = "record")]
    Records,
    /// RemixCloud runs the DNS of the whole domain. Simplest for people who do not manage DNS.
    Nameservers,
}

/// The two kinds of app a domain can point at.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub enum SiteKind {
    StaticSite,
    ContainerServer,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddDomain {
    /// The domain, such as `shop.example.com` or `example.com`. A name under a domain that is there already becomes an address of it.
    pub host: String,
    /// What it points at. Leave it out, and `to` too, for a domain that has only DNS records.
    pub target: Option<Target>,
    /// The name of the app, server or cluster, or the address a redirect goes to.
    pub to: Option<String>,
    /// The port a server answers on. Only for the target `server`, which needs it.
    pub port: Option<u16>,
    /// The kind of app, when a static site and a container server have the same name.
    pub kind: Option<SiteKind>,
    /// False for a redirect that may change later. Browsers remember a permanent one, the default.
    pub permanent: Option<bool>,
    /// How the person connects a new domain. `records` when left out. `nameservers` takes a whole domain only, such as `example.com`.
    pub way: Option<Way>,
    /// The project's name from `list_projects`. Leave it out for the organization's first project.
    pub project: Option<String>,
    /// The organization's ID from `whoami`. Leave it out when the person has one.
    pub organization: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RemoveDomain {
    /// The domain, or one address under it, such as `www.example.com`.
    pub host: String,
    /// The same again, exactly, to confirm.
    pub confirm_host: String,
    /// The project's name, when two projects have this domain.
    pub project: Option<String>,
    /// The organization's ID from `whoami`. Leave it out when the person has one.
    pub organization: Option<String>,
}

/// A JSON schema object for an argument type.
fn schema<T: JsonSchema>() -> Value {
    let mut value = serde_json::to_value(schema_for!(T)).unwrap_or_default();
    if let Some(object) = value.as_object_mut() {
        object.remove("$schema");
        object.remove("title");
        object
            .entry("properties")
            .or_insert_with(|| Value::Object(Map::new()));
    }
    value
}

/// A tool spec, with hints.
fn spec(
    name: &'static str,
    title: &'static str,
    description: &'static str,
    input_schema: Value,
    hints: (bool, bool, bool),
) -> ToolSpec {
    let (read_only, destructive, idempotent) = hints;
    ToolSpec {
        name,
        title,
        description,
        input_schema,
        read_only,
        destructive,
        idempotent,
    }
}

const READ: (bool, bool, bool) = (true, false, true);
const WRITE: (bool, bool, bool) = (false, false, false);
const DESTROY: (bool, bool, bool) = (false, true, false);

/// Every tool, in the order an agent should learn them.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        spec(
            "whoami",
            "Who am I",
            "Who is signed in: the person, their tenants and roles, and their organizations. Call it first in a conversation. A role of `view` or `use` reads only; `admin` and `super-admin` can change apps.",
            schema::<Nothing>(),
            READ,
        ),
        spec(
            "list_projects",
            "List projects",
            "The organization's projects, each with its address, its limits and whether it is ready. The first one is the organization's main project. For an owner or an admin, `new_project` says what is left for another, or why none can be made now. Pass a project's name as `project` to the app tools.",
            schema::<ListProjects>(),
            READ,
        ),
        spec(
            "create_project",
            "Create a project",
            "Creates a project, for example to keep a staging copy apart from production. It costs nothing by itself, and its limits are set aside from the organization's. Ask the person for the name first: it can't change later. Only an owner or an admin may do it. Returns its address, its limits and what is left.",
            schema::<NewProject>(),
            WRITE,
        ),
        spec(
            "list_kinds",
            "Kinds of app",
            "The kinds of app this tenant can create, such as VMInstance (a virtual server), VMDisk (its disk), Postgres, MariaDB, Redis, NATS, Bucket and Kubernetes. Use it to pick what fits what the person wants.",
            schema::<InTenant>(),
            READ,
        ),
        spec(
            "describe_kind",
            "Describe a kind",
            "A kind's settings: each top-level setting with its type, default and meaning, and how the kind is priced. Read it before planning a new app. Pass full=true for the whole JSON schema.",
            schema::<DescribeKind>(),
            READ,
        ),
        spec(
            "list_apps",
            "List apps",
            "Every app in the tenant with its state, the path that manages it (repo, direct or dashboard) and its estimated monthly price.",
            schema::<ListApps>(),
            READ,
        ),
        spec(
            "get_app",
            "Get an app",
            "One app: its settings, its conditions (read these when it is not ready), how other apps in the tenant connect to it, and the names of its Secrets. Secret values are never returned; they stay in the dashboard.",
            schema::<OneApp>(),
            READ,
        ),
        spec(
            "plan_app",
            "Plan a change",
            "Checks a new app or a change with the platform without making it, and prices it. Returns what changes, the monthly price before and after, and a plan_id. Always show the person the price change in plain words. A change that raises the monthly price, such as a new app or a bigger size, also returns an approval link: give it to the person, an owner or an admin of the organization approves it there in the panel with a code from their authenticator app, and call apply_app once they say they did. Any other change needs the person's yes in the chat before apply_app. For an app the repo manages it prices the change and names the file to edit instead of giving a plan_id. A part of another app, such as a container server's disk, is refused: plan the change on that app.",
            schema::<Change>(),
            READ,
        ),
        spec(
            "apply_app",
            "Apply a planned change",
            "Makes a change that plan_app priced, directly in the tenant. Pass the same kind, name and values, and the plan_id. A change that raises the monthly price applies only once it is approved in the panel, at the link plan_app gave, and an approval is good for one change. Any other change applies only after the person said yes to the price in the chat. Prefer the repo path (write_app_file) when the person has a connected repo and a checkout.",
            schema::<Apply>(),
            WRITE,
        ),
        spec(
            "delete_app",
            "Delete an app",
            "Deletes an app and its data. Only nightly backups stay, for 30 days. Ask the person first and repeat the app's exact name in confirm_name. An app managed by the repo is deleted by removing its file in a pull request instead.",
            schema::<Delete>(),
            DESTROY,
        ),
        spec(
            "write_app_file",
            "Write an app's repo file",
            "The repo path, the default for people with a connected repo: writes the app as a file in the deploy folder, checked and priced by the platform. With a local checkout the file is written; otherwise its path and text are returned for you to commit. Then commit and push, or open a pull request the person merges, and the platform applies it.",
            schema::<WriteFile>(),
            WRITE,
        ),
        spec(
            "power_server",
            "Start, stop or restart a server",
            "Starts, stops or restarts a virtual server (a VMInstance app). A restart drops what the server holds in memory and takes about a minute. Tell the person before you do it.",
            schema::<PowerServer>(),
            WRITE,
        ),
        spec(
            "deploy_status",
            "Deploy status",
            "The repo, branch and folder the platform deploys a project from, whether the last push runs, the commit that does, what is wrong with which file when it does not, and the encryption key to encrypt secrets for with SOPS. Each project has its own repo connection and its own key, so pass `project` for any but the first.",
            schema::<InProject>(),
            READ,
        ),
        spec(
            "connect_repo",
            "Connect a repo",
            "The panel link where the person connects their GitHub repo to a project. It needs their browser, so give them the link and explain they pick the repo, the branch and the folder. Several projects can deploy from one repo, each from a different folder.",
            schema::<InProject>(),
            READ,
        ),
        spec(
            "list_domains",
            "List domains",
            "The organization's domains: how each connects, whether it is proven, the DNS records or nameservers to set, and what its addresses point at. `next` says what to do now, and `link` is the domain's page in the panel, where the person manages its DNS records and mail.",
            schema::<InOrganization>(),
            READ,
        ),
        spec(
            "add_domain",
            "Add a domain",
            "Adds a domain, or an address under one, for an app, a server, a cluster or a redirect, and answers what the person sets where they bought the domain or at their DNS. Follow `next`, give one step at a time in plain words, and suggest nameservers to people who do not manage DNS. Ask first whether the domain has mail.",
            schema::<AddDomain>(),
            WRITE,
        ),
        spec(
            "remove_domain",
            "Remove a domain",
            "Removes a domain with its addresses and DNS records, or one address under it, so it stops serving. With RemixCloud's nameservers its mail stops too, so the person changes the nameservers first. Ask them, and repeat the domain exactly in confirm_host.",
            schema::<RemoveDomain>(),
            DESTROY,
        ),
        spec(
            "list_people",
            "List people",
            "The organization's people and their roles.",
            schema::<InOrganization>(),
            READ,
        ),
        spec(
            "usage",
            "Usage this month",
            "What the organization used this month so far, per app, and how close it is to its limits.",
            schema::<InOrganization>(),
            READ,
        ),
        spec(
            "list_invoices",
            "Invoices",
            "The organization's invoices and its next charge.",
            schema::<InOrganization>(),
            READ,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_has_an_object_schema_and_a_unique_name() {
        let specs = specs();
        let mut names: Vec<&str> = specs.iter().map(|spec| spec.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), specs.len());
        for spec in &specs {
            assert_eq!(spec.input_schema["type"], "object", "{}", spec.name);
            assert!(spec.description.len() > 20, "{}", spec.name);
            assert!(
                !spec.description.contains('\u{2014}'),
                "{} has an em-dash",
                spec.name
            );
        }
    }

    #[test]
    fn only_deletes_are_destructive() {
        let destructive: Vec<&str> = specs()
            .iter()
            .filter(|spec| spec.destructive)
            .map(|spec| spec.name)
            .collect();
        assert_eq!(destructive, vec!["delete_app", "remove_domain"]);
    }
}
