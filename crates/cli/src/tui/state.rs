//! The live screen's data: what it shows, how keys change it, and what they ask the runtime to do.
//!
//! Nothing here draws or touches the terminal, so all of it runs in tests.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use futures::join;
use remix_core::tools::{self, Outcome, Session};
use serde_json::{Map, Value, json};

use crate::options::Power;
use crate::output::{Palette, render_plan};
use crate::settings::Assignment;

/// The kind of app the power keys work on.
const SERVER_KIND: &str = "VMInstance";

/// One app in the list.
#[derive(Debug, Clone, PartialEq)]
pub struct AppRow {
    pub kind: String,
    pub name: String,
    pub ready: bool,
    pub source: String,
    pub monthly: f64,
    pub message: Option<String>,
}

/// What a panel shows.
#[derive(Debug, Clone, PartialEq)]
pub enum Panel {
    Loading,
    Ready(Value),
    /// The portal does not serve this yet; the panel page does.
    Unavailable {
        link: String,
    },
    Failed(String),
}

impl Panel {
    /// Reads a tool's outcome.
    pub fn from_outcome(outcome: &Outcome) -> Self {
        let value = &outcome.value;
        if outcome.failed {
            return Panel::Failed(
                value["message"]
                    .as_str()
                    .unwrap_or("the call failed")
                    .to_string(),
            );
        }
        if value.get("available") == Some(&Value::Bool(false)) {
            return Panel::Unavailable {
                link: value["panel"].as_str().unwrap_or_default().to_string(),
            };
        }
        Panel::Ready(value.clone())
    }
}

/// Everything one refresh read.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// The project the apps are in; the first project when missing.
    pub project: Option<String>,
    /// Every project's name, the first project first.
    pub projects: Vec<String>,
    pub apps: Result<Vec<AppRow>, String>,
    pub total: f64,
    pub deploys: Panel,
    pub domains: Panel,
    pub month: Panel,
}

/// Reads the projects, the apps of one, deploys, domains and the month so far, all at once.
pub async fn load(session: &Session, project: Option<String>) -> Snapshot {
    let (projects, apps, deploys, domains, month) = join!(
        tools::call(session, "list_projects", json!({})),
        tools::call(session, "list_apps", json!({ "project": project })),
        tools::call(session, "deploy_status", json!({ "project": project })),
        tools::call(session, "list_domains", json!({})),
        tools::call(session, "usage", json!({})),
    );
    Snapshot {
        project,
        projects: read_projects(&projects.value),
        apps: match Panel::from_outcome(&apps) {
            Panel::Failed(message) => Err(message),
            _ => Ok(read_rows(&apps.value)),
        },
        total: apps.value["estimated_eur_month"].as_f64().unwrap_or(0.0),
        deploys: Panel::from_outcome(&deploys),
        domains: Panel::from_outcome(&domains),
        month: Panel::from_outcome(&month),
    }
}

/// The rows of a `list_apps` answer.
pub fn read_rows(value: &Value) -> Vec<AppRow> {
    value["apps"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .map(|app| AppRow {
            kind: app["kind"].as_str().unwrap_or_default().to_string(),
            name: app["name"].as_str().unwrap_or_default().to_string(),
            ready: app["ready"].as_bool().unwrap_or(false),
            source: app["source"].as_str().unwrap_or_default().to_string(),
            monthly: app["estimated_eur_month"].as_f64().unwrap_or(0.0),
            message: app["message"].as_str().map(str::to_string),
        })
        .collect()
}

/// The project names of a `list_projects` answer.
pub fn read_projects(value: &Value) -> Vec<String> {
    value["projects"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
        .iter()
        .filter_map(|project| project["project"].as_str().map(str::to_string))
        .collect()
}

/// A planned change waiting for a yes.
#[derive(Debug, Clone, PartialEq)]
pub struct Review {
    pub kind: String,
    pub name: String,
    pub values: Map<String, Value>,
    /// Missing when the repo manages the app, which takes the change through its file.
    pub plan: Option<String>,
    pub lines: Vec<String>,
}

/// What the screen is doing with the keys.
#[derive(Debug, Clone, PartialEq)]
pub enum Mode {
    Browse,
    /// Waiting for y or n before a server's power action.
    Confirm {
        name: String,
        action: Power,
    },
    /// Typing one `path=value` for a change to the selected app.
    Prompt {
        kind: String,
        name: String,
        text: String,
    },
    /// Showing a plan's price and waiting for y or n.
    Review(Review),
}

/// What a key asks the runtime to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Quit,
    Refresh,
    /// Show another project; the first one when missing.
    Switch {
        project: Option<String>,
    },
    Details {
        kind: String,
        name: String,
    },
    Power {
        name: String,
        action: Power,
    },
    Plan {
        kind: String,
        name: String,
        values: Map<String, Value>,
    },
    Apply {
        kind: String,
        name: String,
        values: Map<String, Value>,
        plan: String,
    },
}

/// What the runtime sends back.
#[derive(Debug, Clone)]
pub enum Message {
    Loaded(Snapshot),
    Details {
        kind: String,
        name: String,
        panel: Panel,
    },
    Planned {
        kind: String,
        name: String,
        values: Map<String, Value>,
        outcome: Outcome,
    },
    Finished(Result<String, String>),
}

/// A line under the panels: what just happened, good or bad.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub good: bool,
}

/// The selected app's details, once read.
#[derive(Debug, Clone, PartialEq)]
pub struct Details {
    pub kind: String,
    pub name: String,
    pub panel: Panel,
}

/// The whole screen's state.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub person: String,
    pub tenant: String,
    /// The project shown; the first project when missing.
    pub project: Option<String>,
    pub snapshot: Option<Snapshot>,
    pub selected: usize,
    pub details: Option<Details>,
    pub mode: Mode,
    pub status: Option<Status>,
}

impl State {
    /// A screen for `person` in a project of `tenant`, before the first refresh.
    pub fn new(person: String, tenant: String, project: Option<String>) -> Self {
        Self {
            person,
            tenant,
            project,
            snapshot: None,
            selected: 0,
            details: None,
            mode: Mode::Browse,
            status: None,
        }
    }

    /// The app rows, or none while loading or after a failure.
    pub fn rows(&self) -> &[AppRow] {
        match &self.snapshot {
            Some(Snapshot { apps: Ok(rows), .. }) => rows,
            _ => &[],
        }
    }

    /// The selected app.
    pub fn selected_app(&self) -> Option<&AppRow> {
        self.rows().get(self.selected)
    }

    /// Handles a key and says what the runtime should do.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Effect> {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            return Some(Effect::Quit);
        }
        match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Browse => self.browse(key.code),
            Mode::Confirm { name, action } => self.confirm(key.code, name, action),
            Mode::Prompt { kind, name, text } => self.prompt(key.code, kind, name, text),
            Mode::Review(review) => self.review(key.code, review),
        }
    }

    /// Handles what the runtime sends back.
    pub fn handle_message(&mut self, message: Message) {
        match message {
            Message::Loaded(snapshot) => self.load(snapshot),
            Message::Details { kind, name, panel } => {
                if self
                    .selected_app()
                    .is_some_and(|app| app.kind == kind && app.name == name)
                {
                    self.details = Some(Details { kind, name, panel });
                }
            }
            Message::Planned {
                kind,
                name,
                values,
                outcome,
            } => self.show_plan(kind, name, values, &outcome),
            Message::Finished(Ok(text)) => self.tell(text, true),
            Message::Finished(Err(text)) => self.tell(text, false),
        }
    }

    /// Keys while browsing the list.
    fn browse(&mut self, code: KeyCode) -> Option<Effect> {
        match code {
            KeyCode::Char('q') | KeyCode::Esc => Some(Effect::Quit),
            KeyCode::Up | KeyCode::Char('k') => self.select(self.selected.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => self.select(self.selected + 1),
            KeyCode::Char('r') => {
                self.tell("Refreshing...".into(), true);
                Some(Effect::Refresh)
            }
            KeyCode::Enter => {
                let app = self.selected_app()?.clone();
                self.details = Some(Details {
                    kind: app.kind.clone(),
                    name: app.name.clone(),
                    panel: Panel::Loading,
                });
                Some(Effect::Details {
                    kind: app.kind,
                    name: app.name,
                })
            }
            KeyCode::Tab => self.switch(),
            KeyCode::Char('s') => self.ask_power(Power::Start),
            KeyCode::Char('x') => self.ask_power(Power::Stop),
            KeyCode::Char('R') => self.ask_power(Power::Restart),
            KeyCode::Char('p') => {
                let app = self.selected_app()?.clone();
                self.mode = Mode::Prompt {
                    kind: app.kind,
                    name: app.name,
                    text: String::new(),
                };
                None
            }
            _ => None,
        }
    }

    /// Keys while a power action waits for y or n.
    fn confirm(&mut self, code: KeyCode, name: String, action: Power) -> Option<Effect> {
        if matches!(code, KeyCode::Char('y' | 'Y')) {
            self.tell(format!("Sending {} to {name}...", action.word()), true);
            return Some(Effect::Power { name, action });
        }
        self.tell("Nothing changed.".into(), true);
        None
    }

    /// Keys while typing a `path=value`.
    fn prompt(
        &mut self,
        code: KeyCode,
        kind: String,
        name: String,
        mut text: String,
    ) -> Option<Effect> {
        match code {
            KeyCode::Esc => {
                self.tell("Nothing changed.".into(), true);
                None
            }
            KeyCode::Enter => match text.parse::<Assignment>() {
                Ok(assignment) => {
                    let mut values = Map::new();
                    assignment.apply(&mut values);
                    self.tell(format!("Planning {text} for {name}..."), true);
                    Some(Effect::Plan { kind, name, values })
                }
                Err(message) => {
                    self.tell(message, false);
                    self.mode = Mode::Prompt { kind, name, text };
                    None
                }
            },
            KeyCode::Backspace => {
                text.pop();
                self.mode = Mode::Prompt { kind, name, text };
                None
            }
            KeyCode::Char(character) => {
                text.push(character);
                self.mode = Mode::Prompt { kind, name, text };
                None
            }
            _ => {
                self.mode = Mode::Prompt { kind, name, text };
                None
            }
        }
    }

    /// Keys while a plan waits for y or n.
    fn review(&mut self, code: KeyCode, review: Review) -> Option<Effect> {
        match (code, review.plan) {
            (KeyCode::Char('y' | 'Y'), Some(plan)) => {
                self.tell(format!("Applying the change to {}...", review.name), true);
                Some(Effect::Apply {
                    kind: review.kind,
                    name: review.name,
                    values: review.values,
                    plan,
                })
            }
            _ => {
                self.tell("Nothing changed.".into(), true);
                None
            }
        }
    }

    /// Moves to the next project, back to the first after the last.
    fn switch(&mut self) -> Option<Effect> {
        let projects = self
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.projects.clone())?;
        if projects.len() < 2 {
            self.tell("This tenant has one project.".into(), true);
            return None;
        }
        let current = self
            .project
            .as_ref()
            .and_then(|project| projects.iter().position(|name| name == project))
            .unwrap_or(0);
        let next = (current + 1) % projects.len();
        let name = projects.get(next).cloned().unwrap_or_default();
        self.project = (next > 0).then(|| name.clone());
        self.snapshot = Some(Snapshot {
            project: self.project.clone(),
            apps: Ok(Vec::new()),
            total: 0.0,
            ..self.snapshot.clone()?
        });
        self.selected = 0;
        self.details = None;
        self.tell(format!("Project {name}. Loading..."), true);
        Some(Effect::Switch {
            project: self.project.clone(),
        })
    }

    /// Asks before a power action on the selected server.
    fn ask_power(&mut self, action: Power) -> Option<Effect> {
        let app = self.selected_app()?.clone();
        if app.kind != SERVER_KIND {
            self.tell(
                "Only servers (VMInstance apps) start, stop and restart.".into(),
                false,
            );
            return None;
        }
        self.mode = Mode::Confirm {
            name: app.name,
            action,
        };
        None
    }

    /// Moves the selection, keeping it on the list.
    fn select(&mut self, index: usize) -> Option<Effect> {
        let count = self.rows().len();
        self.selected = index.min(count.saturating_sub(1));
        self.keep_details();
        None
    }

    /// Takes a refresh, keeping the same app selected when it is still there.
    fn load(&mut self, snapshot: Snapshot) {
        if snapshot.project != self.project {
            return;
        }
        let previous = self
            .selected_app()
            .map(|app| (app.kind.clone(), app.name.clone()));
        self.snapshot = Some(snapshot);
        let found = previous.and_then(|(kind, name)| {
            self.rows()
                .iter()
                .position(|app| app.kind == kind && app.name == name)
        });
        self.selected = found
            .unwrap_or(self.selected)
            .min(self.rows().len().saturating_sub(1));
        self.keep_details();
    }

    /// Shows a plan for review, or why it failed.
    fn show_plan(
        &mut self,
        kind: String,
        name: String,
        values: Map<String, Value>,
        outcome: &Outcome,
    ) {
        if outcome.failed {
            let message = outcome.value["message"]
                .as_str()
                .unwrap_or("the plan failed");
            self.tell(message.to_string(), false);
            return;
        }
        let lines = render_plan(&outcome.value, Palette::none(), false)
            .lines()
            .map(str::to_string)
            .collect();
        let plan = outcome.value["plan_id"].as_str().map(str::to_string);
        self.status = None;
        self.mode = Mode::Review(Review {
            kind,
            name,
            values,
            plan,
            lines,
        });
    }

    /// Drops details that belong to an app no longer selected.
    fn keep_details(&mut self) {
        let selected = self
            .selected_app()
            .map(|app| (app.kind.clone(), app.name.clone()));
        if let Some(details) = &self.details
            && selected.as_ref() != Some(&(details.kind.clone(), details.name.clone()))
        {
            self.details = None;
        }
    }

    /// Sets the status line.
    fn tell(&mut self, text: String, good: bool) {
        self.status = Some(Status { text, good });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A screen with three apps, for tests of keys and drawing.
    pub fn make_sample() -> State {
        let apps = json!({
            "tenant": "acme",
            "apps": [
                {"kind": "Postgres", "name": "main", "ready": true, "source": "direct", "estimated_eur_month": 25.0},
                {"kind": "VMInstance", "name": "web", "ready": false, "message": "starting", "source": "repo", "estimated_eur_month": 30.5},
                {"kind": "Bucket", "name": "files", "ready": true, "source": "dashboard", "estimated_eur_month": 0.0},
            ],
            "estimated_eur_month": 55.5,
        });
        let mut state = State::new("rc-acme".into(), "acme".into(), None);
        state.handle_message(Message::Loaded(Snapshot {
            project: None,
            projects: vec!["acme".into(), "staging".into()],
            apps: Ok(read_rows(&apps)),
            total: 55.5,
            deploys: Panel::Unavailable {
                link: "https://app.example/orgs/o/tenant/github".into(),
            },
            domains: Panel::Ready(
                json!({"domains": [{"host": "shop.example.com", "proven": true}]}),
            ),
            month: Panel::Failed("the portal API answered 500".into()),
        }));
        state
    }

    fn press(state: &mut State, code: KeyCode) -> Option<Effect> {
        state.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    #[test]
    fn moves_the_selection_within_the_list() {
        let mut state = make_sample();
        assert_eq!(
            state.selected_app().map(|app| app.name.as_str()),
            Some("main")
        );
        press(&mut state, KeyCode::Char('j'));
        press(&mut state, KeyCode::Down);
        press(&mut state, KeyCode::Down);
        assert_eq!(
            state.selected_app().map(|app| app.name.as_str()),
            Some("files")
        );
        press(&mut state, KeyCode::Char('k'));
        assert_eq!(
            state.selected_app().map(|app| app.name.as_str()),
            Some("web")
        );
    }

    #[test]
    fn power_keys_ask_first_and_only_for_servers() {
        let mut state = make_sample();
        assert_eq!(press(&mut state, KeyCode::Char('R')), None);
        assert_eq!(state.mode, Mode::Browse);
        assert!(state.status.as_ref().is_some_and(|status| !status.good));
        press(&mut state, KeyCode::Down);
        assert_eq!(press(&mut state, KeyCode::Char('R')), None);
        assert_eq!(
            state.mode,
            Mode::Confirm {
                name: "web".into(),
                action: Power::Restart
            }
        );
        assert_eq!(
            press(&mut state, KeyCode::Char('y')),
            Some(Effect::Power {
                name: "web".into(),
                action: Power::Restart
            })
        );
        press(&mut state, KeyCode::Char('x'));
        assert_eq!(press(&mut state, KeyCode::Char('n')), None);
        assert_eq!(state.mode, Mode::Browse);
    }

    #[test]
    fn a_resize_is_planned_then_applied_on_yes() {
        let mut state = make_sample();
        press(&mut state, KeyCode::Char('p'));
        for character in "size=20Gi".chars() {
            press(&mut state, KeyCode::Char(character));
        }
        let effect = press(&mut state, KeyCode::Enter);
        let Some(Effect::Plan { kind, name, values }) = effect else {
            panic!("expected a plan, got {effect:?}");
        };
        assert_eq!((kind.as_str(), name.as_str()), ("Postgres", "main"));
        assert_eq!(Value::Object(values.clone()), json!({"size": "20Gi"}));
        let outcome = Outcome {
            value: json!({
                "plan_id": "p1.9.x", "action": "change", "kind": "Postgres", "name": "main", "tenant": "acme",
                "price": {"before_eur_month": 25.0, "after_eur_month": 35.0, "change_eur_month": 10.0},
            }),
            failed: false,
        };
        state.handle_message(Message::Planned {
            kind: kind.clone(),
            name: name.clone(),
            values: values.clone(),
            outcome,
        });
        let Mode::Review(review) = &state.mode else {
            panic!("expected a review");
        };
        assert!(
            review
                .lines
                .iter()
                .any(|line| line.contains("+€10.00 a month"))
        );
        assert_eq!(
            press(&mut state, KeyCode::Char('y')),
            Some(Effect::Apply {
                kind,
                name,
                values,
                plan: "p1.9.x".into()
            })
        );
    }

    #[test]
    fn a_bad_setting_keeps_the_prompt_open() {
        let mut state = make_sample();
        press(&mut state, KeyCode::Char('p'));
        press(&mut state, KeyCode::Char('x'));
        assert_eq!(press(&mut state, KeyCode::Enter), None);
        assert!(matches!(state.mode, Mode::Prompt { .. }));
        press(&mut state, KeyCode::Esc);
        assert_eq!(state.mode, Mode::Browse);
    }

    #[test]
    fn a_refresh_keeps_the_selected_app_and_its_details() {
        let mut state = make_sample();
        press(&mut state, KeyCode::Down);
        assert!(matches!(
            press(&mut state, KeyCode::Enter),
            Some(Effect::Details { .. })
        ));
        state.handle_message(Message::Details {
            kind: "VMInstance".into(),
            name: "web".into(),
            panel: Panel::Ready(json!({"conditions": []})),
        });
        let mut snapshot = make_sample().snapshot.unwrap();
        if let Ok(rows) = &mut snapshot.apps {
            rows.reverse();
        }
        state.handle_message(Message::Loaded(snapshot));
        assert_eq!(
            state.selected_app().map(|app| app.name.as_str()),
            Some("web")
        );
        assert!(state.details.is_some());
        press(&mut state, KeyCode::Up);
        assert!(state.details.is_none());
    }

    #[test]
    fn tab_switches_projects_and_ignores_stale_refreshes() {
        let mut state = make_sample();
        assert_eq!(
            press(&mut state, KeyCode::Tab),
            Some(Effect::Switch {
                project: Some("staging".into())
            })
        );
        assert!(state.rows().is_empty());
        let stale = make_sample().snapshot.unwrap();
        state.handle_message(Message::Loaded(stale.clone()));
        assert!(state.rows().is_empty());
        state.handle_message(Message::Loaded(Snapshot {
            project: Some("staging".into()),
            ..stale
        }));
        assert_eq!(state.rows().len(), 3);
        assert_eq!(
            press(&mut state, KeyCode::Tab),
            Some(Effect::Switch { project: None })
        );
        assert_eq!(
            read_projects(
                &json!({"projects": [{"project": "acme", "first": true}, {"project": "qa"}]})
            ),
            vec!["acme", "qa"]
        );
    }

    #[test]
    fn reads_panels_from_outcomes() {
        let unavailable = Outcome {
            value: json!({"available": false, "panel": "https://p"}),
            failed: false,
        };
        assert_eq!(
            Panel::from_outcome(&unavailable),
            Panel::Unavailable {
                link: "https://p".into()
            }
        );
        let failed = Outcome {
            value: json!({"error": "x", "message": "no"}),
            failed: true,
        };
        assert_eq!(Panel::from_outcome(&failed), Panel::Failed("no".into()));
        assert_eq!(
            press(&mut make_sample(), KeyCode::Char('q')),
            Some(Effect::Quit)
        );
    }
}
