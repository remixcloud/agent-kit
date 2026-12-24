//! The live screen, `remix` with no command: the tenant's apps, deploys, domains and month so far.
//!
//! `state` holds the data and the keys, `draw` paints it, and this module runs the loop: keys from
//! a reader thread, a refresh every ten seconds from a background task, and the effects of keys.

mod draw;
mod logo;
mod state;

use std::sync::Arc;
use std::time::Duration;

use crossterm::event::{Event, KeyEventKind};
use parking_lot::Mutex;
use ratatui::DefaultTerminal;
use remix_core::tools;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::exit::Exit;
use crate::session::Source;
use state::{Effect, Message, Panel, State};

/// How often the screen reads the platform again.
const INTERVAL: Duration = Duration::from_secs(10);

/// Opens the screen and runs it until the person quits.
pub async fn run(source: Arc<Source>) -> anyhow::Result<Exit> {
    let session = source.session().await?;
    let held = session.holding(None).ok();
    let tenant = held
        .as_ref()
        .map(|held| held.name.clone())
        .unwrap_or_default();
    // Someone who reaches only chosen projects starts in the first of those.
    let project = source.project().map(str::to_string).or_else(|| {
        held.filter(|held| held.role.is_none())
            .and_then(|held| held.projects.into_iter().next())
            .map(|(name, _)| name)
    });
    let mut state = State::new(session.person.username.clone(), tenant, project.clone());
    let (messages, inbox) = unbounded_channel();
    let runtime = Runtime {
        source,
        messages,
        wake: Arc::new(Notify::new()),
        project: Arc::new(Mutex::new(project)),
    };
    let refresher = tokio::spawn(refresh(runtime.clone()));
    let screen = Screen::open()?;
    let result = drive(screen, &mut state, inbox, runtime).await;
    refresher.abort();
    result
}

/// What effects need: the sessions, the way back to the loop, the refresh trigger and the project.
#[derive(Clone)]
struct Runtime {
    source: Arc<Source>,
    messages: UnboundedSender<Message>,
    wake: Arc<Notify>,
    /// The project shown; the first project when missing.
    project: Arc<Mutex<Option<String>>>,
}

/// The terminal in full-screen mode, restored when dropped and on a panic.
struct Screen {
    terminal: DefaultTerminal,
}

impl Screen {
    /// Enters the alternate screen and raw mode, with a panic hook that leaves them.
    fn open() -> anyhow::Result<Self> {
        Ok(Self {
            terminal: ratatui::try_init()?,
        })
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        ratatui::restore();
    }
}

/// The loop: draw, then wait for a key or a message.
async fn drive(
    mut screen: Screen,
    state: &mut State,
    mut inbox: UnboundedReceiver<Message>,
    runtime: Runtime,
) -> anyhow::Result<Exit> {
    let mut keys = read_keys();
    loop {
        screen.terminal.draw(|frame| draw::draw(frame, state))?;
        tokio::select! {
            Some(event) = keys.recv() => {
                let Event::Key(key) = event else { continue };
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                match state.handle_key(key) {
                    Some(Effect::Quit) => return Ok(Exit::Success),
                    Some(Effect::Refresh) => runtime.wake.notify_one(),
                    Some(Effect::Switch { project }) => {
                        *runtime.project.lock() = project;
                        runtime.wake.notify_one();
                    }
                    Some(effect) => {
                        tokio::spawn(perform(runtime.clone(), effect));
                    }
                    None => {}
                }
            }
            Some(message) = inbox.recv() => state.handle_message(message),
            else => return Ok(Exit::Success),
        }
    }
}

/// Reads terminal events on a thread of their own.
fn read_keys() -> UnboundedReceiver<Event> {
    let (sender, receiver) = unbounded_channel();
    std::thread::spawn(move || {
        while let Ok(event) = crossterm::event::read() {
            if sender.send(event).is_err() {
                break;
            }
        }
    });
    receiver
}

/// Reads everything now, then every ten seconds or when woken.
async fn refresh(runtime: Runtime) {
    loop {
        let project = runtime.project.lock().clone();
        let message = match runtime.source.session().await {
            Ok(session) => Message::Loaded(state::load(&session, project).await),
            Err(error) => Message::Finished(Err(error.to_string())),
        };
        if runtime.messages.send(message).is_err() {
            return;
        }
        tokio::select! {
            () = tokio::time::sleep(INTERVAL) => {}
            () = runtime.wake.notified() => {}
        }
    }
}

/// Runs one effect and sends its result back.
async fn perform(runtime: Runtime, effect: Effect) {
    let session = match runtime.source.session().await {
        Ok(session) => session,
        Err(error) => {
            let _ = runtime
                .messages
                .send(Message::Finished(Err(error.to_string())));
            return;
        }
    };
    let project = runtime.project.lock().clone();
    let message = match effect {
        Effect::Details { kind, name } => {
            let input = json!({ "kind": kind, "name": name, "project": project });
            let outcome = tools::call(&session, "get_app", input).await;
            Message::Details {
                kind,
                name,
                panel: Panel::from_outcome(&outcome),
            }
        }
        Effect::Power { name, action } => {
            let input = json!({ "name": name, "action": action.word(), "project": project });
            let outcome = tools::call(&session, "power_server", input).await;
            runtime.wake.notify_one();
            conclude(
                &outcome.value,
                outcome.failed,
                format!("{} sent to {name}.", draw::capitalize(action.word())),
            )
        }
        Effect::Plan { kind, name, values } => {
            let input = json!({ "kind": kind, "name": name, "values": values, "project": project });
            let outcome = tools::call(&session, "plan_app", input).await;
            Message::Planned {
                kind,
                name,
                values,
                outcome,
            }
        }
        Effect::Apply {
            kind,
            name,
            values,
            plan,
        } => {
            let input = json!({ "kind": kind, "name": name, "values": values, "plan_id": plan, "project": project });
            let outcome = tools::call(&session, "apply_app", input).await;
            runtime.wake.notify_one();
            conclude(
                &outcome.value,
                outcome.failed,
                format!("Applied. {kind} {name} is changing."),
            )
        }
        Effect::Quit | Effect::Refresh | Effect::Switch { .. } => return,
    };
    let _ = runtime.messages.send(message);
}

/// A status message for an action's outcome.
fn conclude(value: &Value, failed: bool, done: String) -> Message {
    if failed {
        Message::Finished(Err(value["message"]
            .as_str()
            .unwrap_or("it failed")
            .to_string()))
    } else {
        Message::Finished(Ok(done))
    }
}
