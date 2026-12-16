//! Draws the live screen from its state: the logo, the apps, the selected app, deploys, domains
//! and the month so far, plus the questions the keys ask.

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, TableState, Wrap};
use serde_json::Value;

use super::logo;
use super::state::{AppRow, Mode, Panel, State};
use crate::output::format_yaml;

const CYAN: Color = Color::Rgb(0x06, 0xB6, 0xD4);
const ELECTRIC: Color = Color::Rgb(0x7D, 0xF9, 0xFF);
const INK: Color = Color::Rgb(0x0B, 0x12, 0x20);
const SLATE: Color = Color::Rgb(0x64, 0x74, 0x8B);
const GREEN: Color = Color::Rgb(0x10, 0xB9, 0x81);
const AMBER: Color = Color::Rgb(0xF5, 0x9E, 0x0B);
const RED: Color = Color::Rgb(0xEF, 0x44, 0x44);

/// The keys, shown when there is no status to show.
const KEYS: &str = "↑↓ select · Enter details · s start · x stop · R restart · p plan a change · Tab project · r refresh · q quit";

/// Draws the whole screen.
pub fn draw(frame: &mut Frame, state: &State) {
    let [header, body, panels, footer] = Layout::vertical([
        Constraint::Length(7),
        Constraint::Min(8),
        Constraint::Length(9),
        Constraint::Length(1),
    ])
    .areas(frame.area());
    draw_header(frame, header, state);
    let [apps, details] =
        Layout::horizontal([Constraint::Percentage(60), Constraint::Percentage(40)]).areas(body);
    draw_apps(frame, apps, state);
    draw_details(frame, details, state);
    let [deploys, domains, month] = Layout::horizontal([Constraint::Ratio(1, 3); 3]).areas(panels);
    let snapshot = state.snapshot.as_ref();
    draw_panel(
        frame,
        deploys,
        "Deploys",
        snapshot.map(|snapshot| &snapshot.deploys),
    );
    draw_panel(
        frame,
        domains,
        "Domains",
        snapshot.map(|snapshot| &snapshot.domains),
    );
    draw_panel(
        frame,
        month,
        "This month",
        snapshot.map(|snapshot| &snapshot.month),
    );
    draw_footer(frame, footer, state);
    draw_question(frame, state);
}

/// The logo in block letters, or in one line on a narrow terminal, and who is signed in.
fn draw_header(frame: &mut Frame, area: Rect, state: &State) {
    let mut lines: Vec<Line> = if usize::from(area.width) >= logo::measure() + 2 {
        logo::REMIX
            .iter()
            .zip(logo::CLOUD)
            .map(|(remix, cloud)| {
                Line::from(vec![
                    Span::styled(*remix, Style::new().fg(CYAN)),
                    Span::raw(logo::GAP),
                    Span::styled(cloud, Style::new().fg(ELECTRIC)),
                ])
            })
            .collect()
    } else {
        vec![Line::from(vec![
            Span::styled("Remix", Style::new().fg(CYAN).add_modifier(Modifier::BOLD)),
            Span::styled(
                "Cloud",
                Style::new().fg(ELECTRIC).add_modifier(Modifier::BOLD),
            ),
        ])]
    };
    let tenant = if state.tenant.is_empty() {
        String::new()
    } else {
        format!(" · tenant {}", state.tenant)
    };
    lines.push(Line::from(Span::styled(
        format!("signed in as {}{tenant}", state.person),
        Style::new().fg(SLATE),
    )));
    lines.push(describe_projects(state));
    frame.render_widget(Paragraph::new(lines).style(Style::new().bg(INK)), area);
}

/// The projects, the one shown in bold cyan, and the key that switches.
fn describe_projects(state: &State) -> Line<'static> {
    let projects = state
        .snapshot
        .as_ref()
        .map(|snapshot| snapshot.projects.clone())
        .unwrap_or_default();
    let shown = state.project.clone().or_else(|| projects.first().cloned());
    let mut spans = vec![Span::styled("projects ", Style::new().fg(SLATE))];
    for project in projects {
        let style = if Some(&project) == shown.as_ref() {
            Style::new().fg(CYAN).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(SLATE)
        };
        spans.push(Span::styled(format!("{project}  "), style));
    }
    spans.push(Span::styled("Tab switches", Style::new().fg(SLATE)));
    Line::from(spans)
}

/// The apps with their state, source and monthly estimate, and the total.
fn draw_apps(frame: &mut Frame, area: Rect, state: &State) {
    let total = state
        .snapshot
        .as_ref()
        .map_or(0.0, |snapshot| snapshot.total);
    let block = build_block("Apps")
        .title_bottom(Line::from(format!(" Total €{total:.2} a month ")).right_aligned());
    match state.snapshot.as_ref().map(|snapshot| &snapshot.apps) {
        None => frame.render_widget(Paragraph::new("Loading...").block(block), area),
        Some(Err(message)) => frame.render_widget(
            Paragraph::new(message.as_str())
                .style(Style::new().fg(RED))
                .wrap(Wrap { trim: true })
                .block(block),
            area,
        ),
        Some(Ok(rows)) if rows.is_empty() => frame.render_widget(
            Paragraph::new("No apps yet. `remix kinds` lists what you can create.").block(block),
            area,
        ),
        Some(Ok(rows)) => {
            let header =
                Row::new(["KIND", "NAME", "", "SOURCE", "€/MONTH"]).style(Style::new().fg(SLATE));
            let table = Table::new(
                rows.iter().map(build_row),
                [
                    Constraint::Length(12),
                    Constraint::Fill(1),
                    Constraint::Length(1),
                    Constraint::Length(10),
                    Constraint::Length(9),
                ],
            )
            .header(header)
            .block(block)
            .row_highlight_style(Style::new().fg(INK).bg(CYAN))
            .highlight_symbol("› ");
            let mut selection = TableState::default().with_selected(Some(state.selected));
            frame.render_stateful_widget(table, area, &mut selection);
        }
    }
}

/// One row of the apps table.
fn build_row(app: &AppRow) -> Row<'_> {
    let dot = if app.ready { GREEN } else { AMBER };
    Row::new([
        Cell::from(app.kind.as_str()),
        Cell::from(app.name.as_str()),
        Cell::from(Span::styled("●", Style::new().fg(dot))),
        Cell::from(app.source.as_str()),
        Cell::from(Line::from(format!("€{:.2}", app.monthly)).right_aligned()),
    ])
}

/// The selected app: its facts, then its conditions and settings once read.
fn draw_details(frame: &mut Frame, area: Rect, state: &State) {
    let Some(app) = state.selected_app() else {
        frame.render_widget(Paragraph::new("").block(build_block("Details")), area);
        return;
    };
    let (word, color) = if app.ready {
        ("ready", GREEN)
    } else {
        ("not ready", AMBER)
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled(
                format!("{} {}  ", app.kind, app.name),
                Style::new().add_modifier(Modifier::BOLD),
            ),
            Span::styled(format!("● {word}"), Style::new().fg(color)),
        ]),
        Line::from(format!(
            "managed in the {} · €{:.2} a month",
            app.source, app.monthly
        )),
    ];
    if let Some(message) = &app.message {
        lines.push(Line::styled(message.clone(), Style::new().fg(SLATE)));
    }
    lines.push(Line::from(""));
    let details = state.details.as_ref().map(|details| &details.panel);
    match details {
        None => lines.push(Line::styled(
            "Enter shows conditions and settings.",
            Style::new().fg(SLATE),
        )),
        Some(Panel::Loading) => lines.push(Line::from("Loading details...")),
        Some(Panel::Ready(value)) => lines.extend(describe_details(value)),
        Some(Panel::Unavailable { link }) => {
            lines.push(Line::from(format!("Open the panel: {link}")))
        }
        Some(Panel::Failed(message)) => {
            lines.push(Line::styled(message.clone(), Style::new().fg(RED)))
        }
    }
    let paragraph = Paragraph::new(lines)
        .block(build_block("Details"))
        .wrap(Wrap { trim: false });
    frame.render_widget(paragraph, area);
}

/// The conditions and settings of a `get_app` answer.
fn describe_details(value: &Value) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for condition in value["conditions"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
    {
        let good = condition["status"] == "True";
        lines.push(Line::from(vec![
            Span::styled(
                format!("{} ", if good { "✓" } else { "✗" }),
                Style::new().fg(if good { GREEN } else { AMBER }),
            ),
            Span::raw(format!(
                "{} {}",
                condition["type"].as_str().unwrap_or_default(),
                condition["message"].as_str().unwrap_or_default()
            )),
        ]));
    }
    lines.push(Line::styled("Settings", Style::new().fg(SLATE)));
    lines.extend(
        format_yaml(&value["values"])
            .lines()
            .map(|line| Line::from(format!("  {line}"))),
    );
    lines
}

/// One of the three lower panels.
fn draw_panel(frame: &mut Frame, area: Rect, title: &str, panel: Option<&Panel>) {
    let text: Text = match panel {
        None | Some(Panel::Loading) => Text::from("Loading..."),
        Some(Panel::Ready(value)) => Text::from(format_yaml(value)),
        Some(Panel::Unavailable { link }) => Text::from(vec![
            Line::from("Not available here yet."),
            Line::styled("Open the panel:", Style::new().fg(SLATE)),
            Line::styled(link.clone(), Style::new().fg(CYAN)),
        ]),
        Some(Panel::Failed(message)) => Text::styled(message.clone(), Style::new().fg(RED)),
    };
    frame.render_widget(
        Paragraph::new(text)
            .wrap(Wrap { trim: false })
            .block(build_block(title)),
        area,
    );
}

/// The status line, or the keys.
fn draw_footer(frame: &mut Frame, area: Rect, state: &State) {
    let line = match &state.status {
        Some(status) => Line::styled(
            status.text.clone(),
            Style::new().fg(if status.good { CYAN } else { RED }),
        ),
        None => Line::styled(KEYS, Style::new().fg(SLATE)),
    };
    frame.render_widget(Paragraph::new(line), area);
}

/// The question a key asked, over the screen.
fn draw_question(frame: &mut Frame, state: &State) {
    let (title, lines): (&str, Vec<Line>) = match &state.mode {
        Mode::Browse => return,
        Mode::Confirm { name, action } => {
            let word = action.word();
            let warning = if word == "start" {
                ""
            } else {
                " Anything it holds in memory is lost."
            };
            (
                "Confirm",
                vec![
                    Line::from(format!("{} the server {name}?{warning}", capitalize(word))),
                    Line::from(""),
                    build_answers(),
                ],
            )
        }
        Mode::Prompt { kind, name, text } => (
            "Plan a change",
            vec![
                Line::from(format!(
                    "A setting of {kind} {name} to change, as path=value,"
                )),
                Line::styled(
                    "such as storage.size=20Gi or replicas=2:",
                    Style::new().fg(SLATE),
                ),
                Line::from(""),
                Line::from(vec![
                    Span::styled("> ", Style::new().fg(CYAN)),
                    Span::raw(text.clone()),
                    Span::styled("▏", Style::new().fg(ELECTRIC)),
                ]),
                Line::from(""),
                Line::styled(
                    "Enter plans it and shows the price. Esc cancels.",
                    Style::new().fg(SLATE),
                ),
            ],
        ),
        Mode::Review(review) => {
            let mut lines: Vec<Line> = review
                .lines
                .iter()
                .map(|line| Line::from(line.clone()))
                .collect();
            lines.push(Line::from(""));
            lines.push(match review.plan {
                Some(_) => build_answers(),
                None => Line::styled("Any key closes this.", Style::new().fg(SLATE)),
            });
            ("Plan", lines)
        }
    };
    let height = u16::try_from(lines.len() + 2).unwrap_or(u16::MAX);
    let area = frame
        .area()
        .centered(Constraint::Percentage(70), Constraint::Length(height));
    frame.render_widget(Clear, area);
    let block = build_block(title).border_style(Style::new().fg(ELECTRIC));
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        area,
    );
}

/// The y or n line of a question.
fn build_answers() -> Line<'static> {
    Line::from(vec![
        Span::styled("y", Style::new().fg(CYAN).add_modifier(Modifier::BOLD)),
        Span::raw(" yes   "),
        Span::styled("n", Style::new().fg(CYAN).add_modifier(Modifier::BOLD)),
        Span::raw(" no"),
    ])
}

/// A bordered block with a title in the brand cyan.
fn build_block(title: &str) -> Block<'_> {
    Block::bordered()
        .title(Span::styled(
            format!(" {title} "),
            Style::new().fg(CYAN).add_modifier(Modifier::BOLD),
        ))
        .border_style(Style::new().fg(SLATE))
}

/// A word with its first letter in upper case.
pub fn capitalize(word: &str) -> String {
    let mut characters = word.chars();
    match characters.next() {
        Some(first) => first.to_uppercase().chain(characters).collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::state::tests::make_sample;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    /// Draws a state and gives the screen's text, row by row.
    fn render_screen(state: &State, width: u16, height: u16) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, state)).unwrap();
        let buffer = terminal.backend().buffer().clone();
        buffer
            .content()
            .chunks(usize::from(width))
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect()
    }

    #[test]
    fn draws_the_logo_the_apps_and_the_panels() {
        let rows = render_screen(&make_sample(), 110, 36);
        let text = rows.join("\n");
        assert!(rows[0].contains(logo::REMIX[0]), "{text}");
        assert!(rows[0].contains(logo::CLOUD[0]), "{text}");
        assert!(
            text.contains("signed in as rc-acme · tenant acme"),
            "{text}"
        );
        assert!(
            text.contains("projects acme  staging  Tab switches"),
            "{text}"
        );
        let main = rows.iter().find(|row| row.contains("€25.00")).unwrap();
        assert!(
            main.contains("Postgres")
                && main.contains("main")
                && main.contains("●")
                && main.contains("direct"),
            "{main}"
        );
        assert!(text.contains("Total €55.50 a month"), "{text}");
        assert!(text.contains("Not available here yet."), "{text}");
        assert!(text.contains("shop.example.com"), "{text}");
        assert!(text.contains("the portal API answered 500"), "{text}");
    }

    #[test]
    fn a_narrow_screen_writes_the_logo_in_one_line() {
        let text = render_screen(&make_sample(), 50, 30).join("\n");
        assert!(text.contains("RemixCloud"), "{text}");
    }

    #[test]
    fn draws_the_question_over_the_screen() {
        let mut state = make_sample();
        state.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        state.handle_key(KeyEvent::new(KeyCode::Char('R'), KeyModifiers::NONE));
        let text = render_screen(&state, 110, 36).join("\n");
        assert!(text.contains("Restart the server web?"), "{text}");
    }
}
