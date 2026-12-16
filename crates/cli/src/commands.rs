//! Runs a command: each one calls one core tool with its JSON input and prints the answer.

use std::io::{BufRead, IsTerminal, Write};
use std::sync::Arc;

use anyhow::bail;
use clap::CommandFactory;
use remix_core::tools::{self, Session};
use serde_json::{Map, Value, json};

use crate::exit::{Exit, reject};
use crate::login;
use crate::options::{Command, DomainAction, Options, ProjectAction, SettingsOptions};
use crate::output::{self, Format, Palette};
use crate::serve;
use crate::session::{Defaults, Source};
use crate::settings;
use crate::target::AppName;
use crate::tui;

/// The tools that work inside one project and take `project` in their input.
const PROJECT_TOOLS: [&str; 9] = [
    "list_kinds",
    "describe_kind",
    "list_apps",
    "get_app",
    "plan_app",
    "apply_app",
    "delete_app",
    "write_app_file",
    "power_server",
];

/// One tool call: the tool's name and its input.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub tool: &'static str,
    pub input: Value,
}

impl Request {
    /// Names the project in the input of a tool that works inside one.
    fn place_in(mut self, project: Option<&str>) -> Self {
        if let Some(project) = project
            && PROJECT_TOOLS.contains(&self.tool)
        {
            self.input["project"] = json!(project);
        }
        self
    }
}

/// Runs the command line.
pub async fn run(options: Options) -> anyhow::Result<Exit> {
    let format = Format::pick(options.json);
    let defaults = Defaults {
        tenant: options.tenant,
        organization: options.organization,
        project: options.project,
    };
    match options.command {
        None => open_screen(defaults, format).await,
        Some(Command::Login(login)) => login::sign_in(login, format).await,
        Some(Command::Logout) => login::sign_out(format).await,
        Some(Command::Mcp) => serve::run(Source::open(defaults)?).await,
        Some(command) => call(command, defaults, format).await,
    }
}

/// The live screen on a terminal, the help otherwise.
async fn open_screen(defaults: Defaults, format: Format) -> anyhow::Result<Exit> {
    if format == Format::Json || !std::io::stdin().is_terminal() {
        Options::command().print_help()?;
        return Ok(Exit::Usage);
    }
    let source = Arc::new(Source::open(defaults)?);
    open_session(&source).await?;
    tui::run(source).await
}

/// Runs a command that calls tools.
async fn call(command: Command, defaults: Defaults, format: Format) -> anyhow::Result<Exit> {
    let interactive = format == Format::Text && std::io::stdin().is_terminal();
    let command = complete(command, interactive)?;
    if let Command::Apply {
        app, plan: None, ..
    } = &command
        && !interactive
    {
        eprintln!(
            "`remix apply` needs a plan ID when it cannot ask you. Run `remix plan {app}` with the same settings, show the price, then pass `--plan <id>`."
        );
        return Ok(Exit::Unplanned);
    }
    let source = Source::open(defaults)?;
    let session = open_session(&source).await?;
    match command {
        Command::Apply {
            app,
            settings,
            plan: None,
        } => apply_interactively(&session, &app, &settings, source.project(), format).await,
        command => {
            let request = build_request(&command)?.place_in(source.project());
            let outcome = tools::call(&session, request.tool, request.input).await;
            Ok(output::show(format, request.tool, &outcome))
        }
    }
}

/// The session, or the hint to sign in.
async fn open_session(source: &Source) -> anyhow::Result<Arc<Session>> {
    if !source.has_credential().await {
        bail!("not signed in; run `remix login`");
    }
    Ok(source.session().await?)
}

/// Asks on a terminal for a confirmation the command left out.
fn complete(command: Command, interactive: bool) -> anyhow::Result<Command> {
    match command {
        Command::Delete { app, confirm: None } => {
            let confirm = ask_typed(
                interactive,
                &format!(
                    "This deletes {} {} and its data. Only nightly backups stay, for 30 days.\nType the app's name to delete it: ",
                    app.kind, app.name
                ),
                "pass --confirm <name> with the app's name to delete it",
            )?;
            Ok(Command::Delete {
                app,
                confirm: Some(confirm),
            })
        }
        Command::Domains {
            action:
                Some(DomainAction::Remove {
                    host,
                    confirm: None,
                }),
        } => {
            let confirm = ask_typed(
                interactive,
                &format!(
                    "This removes {host}, so it stops serving.\nType the domain to remove it: "
                ),
                "pass --confirm <host> with the domain to remove it",
            )?;
            Ok(Command::Domains {
                action: Some(DomainAction::Remove {
                    host,
                    confirm: Some(confirm),
                }),
            })
        }
        command => Ok(command),
    }
}

/// Asks the person to type a name, or explains the flag when it cannot ask.
fn ask_typed(interactive: bool, question: &str, hint: &str) -> anyhow::Result<String> {
    if !interactive {
        return Err(reject(hint));
    }
    ask(question)
}

/// Plans a change, shows its price, and applies it when the person says yes.
async fn apply_interactively(
    session: &Session,
    app: &AppName,
    settings: &SettingsOptions,
    project: Option<&str>,
    format: Format,
) -> anyhow::Result<Exit> {
    let values = read_settings(settings)?;
    let mut input =
        json!({ "kind": app.kind, "name": app.name, "values": values, "project": project });
    let planned = tools::call(session, "plan_app", input.clone()).await;
    if planned.failed {
        return Ok(output::show(format, "plan_app", &planned));
    }
    println!(
        "{}",
        output::render_plan(&planned.value, Palette::detect(), false)
    );
    let Some(plan) = planned.value["plan_id"].as_str() else {
        eprintln!(
            "Nothing applied: your repo manages this app, so the change goes through the file named above."
        );
        return Ok(Exit::Failed);
    };
    if !says_yes(&ask("\nApply? [y/N] ")?) {
        println!("Nothing changed.");
        return Ok(Exit::Success);
    }
    input["plan_id"] = json!(plan);
    let applied = tools::call(session, "apply_app", input).await;
    Ok(output::show(format, "apply_app", &applied))
}

/// The tool and input for a command.
pub fn build_request(command: &Command) -> anyhow::Result<Request> {
    let make = |tool: &'static str, input: Value| Ok(Request { tool, input });
    match command {
        Command::Whoami => make("whoami", json!({})),
        Command::Projects { action: None } => make("list_projects", json!({})),
        Command::Projects {
            action: Some(ProjectAction::Create { name }),
        } => make("create_project", json!({ "name": name })),
        Command::Kinds => make("list_kinds", json!({})),
        Command::Kind { kind, full } => {
            make("describe_kind", json!({ "kind": kind, "full": full }))
        }
        Command::Apps { kind } => make("list_apps", json!({ "kind": kind })),
        Command::App { app } => make("get_app", json!({ "kind": app.kind, "name": app.name })),
        Command::Plan { app, settings } => make(
            "plan_app",
            json!({ "kind": app.kind, "name": app.name, "values": read_settings(settings)? }),
        ),
        Command::Apply {
            app,
            settings,
            plan,
        } => make(
            "apply_app",
            json!({ "kind": app.kind, "name": app.name, "values": read_settings(settings)?, "plan_id": plan }),
        ),
        Command::Delete { app, confirm } => make(
            "delete_app",
            json!({ "kind": app.kind, "name": app.name, "confirm_name": confirm }),
        ),
        Command::Write {
            app,
            settings,
            folder,
            replace,
        } => make(
            "write_app_file",
            json!({ "kind": app.kind, "name": app.name, "values": read_settings(settings)?, "folder": folder, "replace": replace }),
        ),
        Command::Server { action, name } => make(
            "power_server",
            json!({ "name": name, "action": action.word() }),
        ),
        Command::Deploys => make("deploy_status", json!({})),
        Command::Connect => make("connect_repo", json!({})),
        Command::Domains { action: None } => make("list_domains", json!({})),
        Command::Domains {
            action:
                Some(DomainAction::Add {
                    host,
                    target,
                    to,
                    way,
                }),
        } => make(
            "add_domain",
            json!({ "host": host, "target": target.word(), "to": to, "way": way.map(|way| way.word()) }),
        ),
        Command::Domains {
            action: Some(DomainAction::Remove { host, confirm }),
        } => make(
            "remove_domain",
            json!({ "host": host, "confirm_host": confirm }),
        ),
        Command::People => make("list_people", json!({})),
        Command::Usage => make("usage", json!({})),
        Command::Invoices => make("list_invoices", json!({})),
        Command::Login(_) | Command::Logout | Command::Mcp => {
            Err(reject("this command calls no tool"))
        }
    }
}

/// The settings from `-f` and `--set`.
fn read_settings(settings: &SettingsOptions) -> anyhow::Result<Map<String, Value>> {
    settings::collect(settings.file.as_deref(), &settings.assignments)
}

/// Prints a question to standard error and reads a line of answer.
fn ask(question: &str) -> anyhow::Result<String> {
    let mut errors = std::io::stderr();
    write!(errors, "{question}")?;
    errors.flush()?;
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    Ok(answer.trim().to_string())
}

/// True for a yes.
fn says_yes(answer: &str) -> bool {
    matches!(answer.to_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn parse(words: &[&str]) -> Command {
        let mut line = vec!["remix"];
        line.extend_from_slice(words);
        Options::try_parse_from(line).unwrap().command.unwrap()
    }

    #[test]
    fn each_command_calls_its_tool() {
        let cases = [
            (vec!["whoami"], "whoami"),
            (vec!["projects"], "list_projects"),
            (vec!["projects", "create", "staging"], "create_project"),
            (vec!["kinds"], "list_kinds"),
            (vec!["kind", "Postgres", "--full"], "describe_kind"),
            (vec!["apps"], "list_apps"),
            (vec!["app", "postgres/main"], "get_app"),
            (
                vec!["plan", "postgres/main", "--set", "size=20Gi"],
                "plan_app",
            ),
            (
                vec!["apply", "postgres/main", "--plan", "p1.1.x"],
                "apply_app",
            ),
            (
                vec!["delete", "postgres/main", "--confirm", "main"],
                "delete_app",
            ),
            (vec!["write", "postgres/main"], "write_app_file"),
            (vec!["server", "restart", "web"], "power_server"),
            (vec!["deploys"], "deploy_status"),
            (vec!["connect"], "connect_repo"),
            (vec!["domains"], "list_domains"),
            (
                vec![
                    "domains",
                    "add",
                    "shop.example.com",
                    "--target",
                    "app",
                    "--to",
                    "web",
                ],
                "add_domain",
            ),
            (
                vec![
                    "domains",
                    "remove",
                    "shop.example.com",
                    "--confirm",
                    "shop.example.com",
                ],
                "remove_domain",
            ),
            (vec!["people"], "list_people"),
            (vec!["usage"], "usage"),
            (vec!["invoices"], "list_invoices"),
        ];
        for (words, tool) in cases {
            assert_eq!(
                build_request(&parse(&words)).unwrap().tool,
                tool,
                "{words:?}"
            );
        }
    }

    #[test]
    fn builds_the_inputs() {
        let plan = build_request(&parse(&[
            "plan",
            "Postgres/main",
            "--set",
            "size=20Gi",
            "--set",
            "replicas=2",
        ]))
        .unwrap();
        assert_eq!(
            plan.input,
            json!({"kind": "Postgres", "name": "main", "values": {"size": "20Gi", "replicas": 2}})
        );
        let power = build_request(&parse(&["server", "stop", "web"])).unwrap();
        assert_eq!(power.input, json!({"name": "web", "action": "stop"}));
        let domain = build_request(&parse(&[
            "domains",
            "add",
            "example.com",
            "--target",
            "redirect",
            "--to",
            "https://x.example",
            "--way",
            "nameservers",
        ]))
        .unwrap();
        assert_eq!(
            domain.input,
            json!({"host": "example.com", "target": "redirect", "to": "https://x.example", "way": "nameservers"})
        );
    }

    #[test]
    fn the_project_goes_to_app_tools_only() {
        let apps = build_request(&parse(&["apps"]))
            .unwrap()
            .place_in(Some("staging"));
        assert_eq!(apps.input["project"], "staging");
        let people = build_request(&parse(&["people"]))
            .unwrap()
            .place_in(Some("staging"));
        assert!(people.input.get("project").is_none());
        let options = Options::try_parse_from(["remix", "apps", "--project", "staging"]).unwrap();
        assert_eq!(options.project.as_deref(), Some("staging"));
    }

    #[test]
    fn a_missing_confirmation_is_a_usage_error_without_a_terminal() {
        let error = complete(parse(&["delete", "postgres/main"]), false).unwrap_err();
        assert!(error.downcast_ref::<crate::exit::Usage>().is_some());
        assert!(says_yes("Y") && says_yes("yes") && !says_yes("") && !says_yes("no"));
    }
}
