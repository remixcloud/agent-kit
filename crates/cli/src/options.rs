//! The command line: the global flags, the commands and their options.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::settings::Assignment;
use crate::target::AppName;

/// Run your RemixCloud apps from a terminal.
///
/// With no command, `remix` opens a live screen of your tenant. Each command prints JSON when its
/// output is not a terminal, or with --json, so agents with a shell can use it too.
#[derive(Debug, Parser)]
#[command(name = "remix", version)]
pub struct Options {
    /// Print JSON, as when the output is not a terminal.
    #[arg(long, global = true)]
    pub json: bool,

    /// The tenant to work in, when you reach several.
    #[arg(long, global = true, value_name = "NAME")]
    pub tenant: Option<String>,

    /// The organization to work in, when you belong to several.
    #[arg(long, global = true, value_name = "ID")]
    pub organization: Option<String>,

    /// The project to work in, from `remix projects`. Leave it out for your first project.
    #[arg(long, global = true, value_name = "NAME")]
    pub project: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

/// The commands, one per tool, plus signing in and out and `remix mcp`.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Sign in with your browser, or with a code on a machine without one.
    Login(LoginOptions),

    /// Sign out and forget the sign-in on this machine.
    Logout,

    /// Show who you are, your tenants and roles, and your organizations.
    Whoami,

    /// List your projects, or create one.
    Projects {
        #[command(subcommand)]
        action: Option<ProjectAction>,
    },

    /// List the kinds of app your tenant can create.
    Kinds,

    /// Show a kind's settings, defaults and price, such as `remix kind Postgres`.
    Kind {
        /// The kind, such as Postgres, VMInstance or Bucket.
        kind: String,
        /// Also print the kind's full settings schema.
        #[arg(long)]
        full: bool,
    },

    /// List every app with its state, how it is managed and its monthly estimate.
    Apps {
        /// Only apps of this kind.
        #[arg(long, value_name = "KIND")]
        kind: Option<String>,
    },

    /// Show one app: settings, state, addresses and the names of its Secrets.
    App {
        /// The app as <kind>/<name>, such as postgres/main.
        app: AppName,
    },

    /// Check a new app or a change without making it, and price it.
    Plan {
        /// The app as <kind>/<name>, such as postgres/main.
        app: AppName,
        #[command(flatten)]
        settings: SettingsOptions,
    },

    /// Apply a planned change. On a terminal without --plan, it plans first and asks.
    Apply {
        /// The app as <kind>/<name>, such as postgres/main.
        app: AppName,
        #[command(flatten)]
        settings: SettingsOptions,
        /// The plan ID `remix plan` printed for the same settings.
        #[arg(long, value_name = "ID")]
        plan: Option<String>,
    },

    /// Delete an app and its data. Only nightly backups stay, for 30 days.
    Delete {
        /// The app as <kind>/<name>, such as postgres/main.
        app: AppName,
        /// The app's name again, to confirm.
        #[arg(long, value_name = "NAME")]
        confirm: Option<String>,
    },

    /// Write the app's file into your repo's deploy folder, checked and priced.
    Write {
        /// The app as <kind>/<name>, such as postgres/main.
        app: AppName,
        #[command(flatten)]
        settings: SettingsOptions,
        /// The folder your repo deploys from, `deploy` unless you chose another.
        #[arg(long, value_name = "DIR")]
        folder: Option<String>,
        /// Overwrite the file when it exists.
        #[arg(long)]
        replace: bool,
    },

    /// Start, stop or restart a server.
    Server {
        /// What to do.
        #[arg(value_enum)]
        action: Power,
        /// The server's name.
        name: String,
    },

    /// Show the connected repo, branch and folder, the last deploy and your encryption key.
    Deploys,

    /// Show the link where you connect GitHub in your browser.
    Connect,

    /// List your domains, or add or remove one.
    Domains {
        #[command(subcommand)]
        action: Option<DomainAction>,
    },

    /// List the people in your organization and their roles.
    People,

    /// Show the month so far, per app, against your limits.
    Usage,

    /// List your invoices and the next charge.
    Invoices,

    /// Serve the same tools to a local agent over stdio, as an MCP server.
    Mcp,
}

/// How `remix login` signs in.
#[derive(Debug, Args)]
pub struct LoginOptions {
    /// Sign in with a code on another device, for a machine without a browser.
    #[arg(long)]
    pub device: bool,

    /// A kubeconfig downloaded from the dashboard, to read the cluster's address and certificate from.
    #[arg(long, value_name = "FILE")]
    pub kubeconfig: Option<PathBuf>,

    /// Write the sign-in to this file for a CI secret, instead of keeping it on this machine.
    #[arg(long, value_name = "FILE")]
    pub save_to: Option<PathBuf>,
}

/// An app's settings: a file, then single settings over it.
#[derive(Debug, Args)]
pub struct SettingsOptions {
    /// A YAML or JSON file of settings, or `-` for standard input.
    #[arg(short = 'f', long = "file", value_name = "FILE")]
    pub file: Option<PathBuf>,

    /// One setting by its dotted path, such as `--set storage.size=20Gi`. A value that reads as
    /// JSON (a number, true, false, null, an object) is JSON, anything else is text. Applies over
    /// --file and may repeat.
    #[arg(long = "set", value_name = "PATH=VALUE")]
    pub assignments: Vec<Assignment>,
}

/// What a server's power button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Power {
    Start,
    Stop,
    Restart,
}

impl Power {
    /// The word the tool takes.
    pub fn word(self) -> &'static str {
        match self {
            Power::Start => "start",
            Power::Stop => "stop",
            Power::Restart => "restart",
        }
    }
}

/// Creating a project.
#[derive(Debug, Subcommand)]
pub enum ProjectAction {
    /// Create a project, for example to keep a staging copy apart from production.
    Create {
        /// The project's name: 3 to 20 lower case letters and digits, starting with a letter. It can't change later.
        name: String,
        /// The most vCPU it may run. Leave each limit out to start with a quarter of your organization's.
        #[arg(long)]
        cpu: Option<u32>,
        /// The most memory it may run, in GB.
        #[arg(long, value_name = "GB")]
        memory: Option<u32>,
        /// The most disk it may hold, in GB.
        #[arg(long, value_name = "GB")]
        disk: Option<u32>,
        /// Leave room for its own Kubernetes cluster.
        #[arg(long)]
        cluster: bool,
    },
}

/// Adding or removing a domain.
#[derive(Debug, Subcommand)]
pub enum DomainAction {
    /// Add a domain and get the DNS records to set.
    Add {
        /// The domain, such as shop.example.com.
        host: String,
        /// What it points at. Leave it out for a domain that has only DNS records.
        #[arg(long, value_enum, requires = "to")]
        target: Option<DomainTarget>,
        /// The app, server or cluster it opens, or the address a redirect goes to.
        #[arg(long, value_name = "NAME", requires = "target")]
        to: Option<String>,
        /// The port a server answers on.
        #[arg(long, requires = "target")]
        port: Option<u16>,
        /// For a redirect that may change later. Browsers remember a permanent one.
        #[arg(long, requires = "target")]
        temporary: bool,
        /// How you connect it: with records at your DNS, unless you say otherwise.
        #[arg(long, value_enum)]
        way: Option<DomainWay>,
    },

    /// Remove a domain, or one address under it, so it stops serving.
    Remove {
        /// The domain or the address.
        host: String,
        /// The domain again, to confirm.
        #[arg(long, value_name = "HOST")]
        confirm: Option<String>,
    },
}

/// Where a domain points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DomainTarget {
    /// A static site or a container server.
    App,
    /// A virtual server, at the port in --port.
    Server,
    /// Your Kubernetes cluster.
    Cluster,
    /// Another address. Visitors keep the path they asked for.
    Redirect,
}

impl DomainTarget {
    /// The word the tool takes.
    pub fn word(self) -> &'static str {
        match self {
            DomainTarget::App => "app",
            DomainTarget::Server => "server",
            DomainTarget::Cluster => "cluster",
            DomainTarget::Redirect => "redirect",
        }
    }
}

/// How a domain is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum DomainWay {
    /// Records you set at your DNS provider.
    #[value(alias = "record")]
    Records,
    /// Our nameservers run the whole domain.
    Nameservers,
}

impl DomainWay {
    /// The word the tool takes.
    pub fn word(self) -> &'static str {
        match self {
            DomainWay::Records => "records",
            DomainWay::Nameservers => "nameservers",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn the_command_line_is_consistent() {
        Options::command().debug_assert();
    }

    #[test]
    fn reads_a_plan_with_settings() {
        let options = Options::try_parse_from([
            "remix",
            "plan",
            "Postgres/main",
            "-f",
            "main.yaml",
            "--set",
            "size=20Gi",
            "--set",
            "replicas=2",
            "--json",
        ])
        .unwrap();
        let Some(Command::Plan { app, settings }) = options.command else {
            panic!("not a plan");
        };
        assert_eq!(app.kind, "Postgres");
        assert_eq!(settings.assignments.len(), 2);
        assert!(options.json);
    }

    #[test]
    fn refuses_a_bad_app_name() {
        assert!(Options::try_parse_from(["remix", "app", "postgres"]).is_err());
        assert!(
            Options::try_parse_from(["remix", "plan", "postgres/main", "--set", "size"]).is_err()
        );
    }
}
