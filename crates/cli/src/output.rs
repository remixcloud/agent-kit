//! What commands print: the tool's JSON for scripts and agents, readable text for people.

use std::io::IsTerminal;

use crossterm::style::{Color, Stylize};
use remix_core::tools::Outcome;
use serde_json::Value;

use crate::exit::Exit;

/// The brand cyan.
const CYAN: Color = Color::Rgb {
    r: 0x06,
    g: 0xB6,
    b: 0xD4,
};

const GREEN: Color = Color::Rgb {
    r: 0x10,
    g: 0xB9,
    b: 0x81,
};
const AMBER: Color = Color::Rgb {
    r: 0xF5,
    g: 0x9E,
    b: 0x0B,
};
const RED: Color = Color::Rgb {
    r: 0xEF,
    g: 0x44,
    b: 0x44,
};
const SLATE: Color = Color::Rgb {
    r: 0x64,
    g: 0x74,
    b: 0x8B,
};

/// How results are printed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Text,
}

impl Format {
    /// JSON when asked for, or when standard output is not a terminal.
    pub fn pick(json: bool) -> Self {
        if json || !std::io::stdout().is_terminal() {
            Format::Json
        } else {
            Format::Text
        }
    }
}

/// Prints a tool's outcome and gives the exit it means.
pub fn show(format: Format, tool: &str, outcome: &Outcome) -> Exit {
    if outcome.failed {
        print_failure(format, &outcome.value);
        return Exit::Failed;
    }
    match format {
        Format::Json => print_json(&outcome.value),
        Format::Text => println!("{}", render(tool, &outcome.value, Palette::detect())),
    }
    Exit::Success
}

/// Prints a value as pretty JSON.
pub fn print_json(value: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_default()
    );
}

/// Prints a failed outcome to standard error.
fn print_failure(format: Format, value: &Value) {
    match format {
        Format::Json => eprintln!(
            "{}",
            serde_json::to_string_pretty(value).unwrap_or_default()
        ),
        Format::Text => {
            let message = value["message"].as_str().unwrap_or("the call failed");
            eprintln!("{} {message}", Palette::detect().paint("error:", RED));
        }
    }
}

/// Prints an error that stopped a command.
pub fn print_error(error: &anyhow::Error) {
    eprintln!("{} {error:#}", Palette::detect().paint("error:", RED));
}

/// Colors for text output, or none when the terminal should not get them.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    color: bool,
}

impl Palette {
    /// Colors when standard output is a terminal and `NO_COLOR` is not set.
    pub fn detect() -> Self {
        Self {
            color: std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none(),
        }
    }

    /// No colors, for text that is not printed to a terminal.
    pub fn none() -> Self {
        Self { color: false }
    }

    /// Text in a color.
    fn paint(self, text: &str, color: Color) -> String {
        if self.color {
            text.with(color).to_string()
        } else {
            text.to_string()
        }
    }

    /// Text in bold.
    fn emphasize(self, text: &str) -> String {
        if self.color {
            text.bold().to_string()
        } else {
            text.to_string()
        }
    }
}

/// The readable text for a tool's answer.
pub fn render(tool: &str, value: &Value, palette: Palette) -> String {
    if value.get("available") == Some(&Value::Bool(false)) {
        return render_unavailable(value, palette);
    }
    match tool {
        "whoami" => render_whoami(value, palette),
        "list_projects" => render_projects(value, palette),
        "create_project" => render_project(value, palette),
        "list_kinds" => render_kinds(value, palette),
        "describe_kind" => render_kind(value, palette),
        "list_apps" => render_apps(value, palette),
        "get_app" => render_app(value, palette),
        "plan_app" => render_plan(value, palette, true),
        "apply_app" => render_applied(value, palette),
        "delete_app" => render_deleted(value),
        "write_app_file" => render_written(value, palette),
        "power_server" => format!(
            "Server {}: {} sent.",
            stringify(&value["server"]),
            stringify(&value["action"])
        ),
        "connect_repo" => format!(
            "Connect GitHub in your browser:\n  {}\nThere you pick the repo, the branch and the folder to deploy from.",
            palette.paint(&stringify(&value["link"]), CYAN)
        ),
        _ => format_yaml(value),
    }
}

/// A route the portal does not serve yet, with the panel page that does it.
fn render_unavailable(value: &Value, palette: Palette) -> String {
    format!(
        "Not available in the CLI yet. Open the panel: {}",
        palette.paint(&stringify(&value["panel"]), CYAN)
    )
}

fn render_whoami(value: &Value, palette: Palette) -> String {
    let person = &value["person"];
    let mut out = format!(
        "Signed in as {}",
        palette.emphasize(&stringify(&person["username"]))
    );
    if let Some(email) = person["email"].as_str() {
        out.push_str(&format!(" ({email})"));
    }
    out.push('\n');
    let rows: Vec<Vec<Cell>> = read_items(&value["tenants"])
        .iter()
        .map(|tenant| {
            vec![
                Cell::plain(stringify(&tenant["tenant"])),
                Cell::plain(stringify(&tenant["role"])),
            ]
        })
        .collect();
    if rows.is_empty() {
        out.push_str("No tenant yet.\n");
    } else {
        out.push_str(&format_table(&["TENANT", "ROLE"], rows, palette));
    }
    for (title, key) in [
        ("Organizations", "organizations"),
        ("Portal token", "token"),
    ] {
        if !value[key].is_null() {
            out.push_str(&format!("\n{title}\n{}", indent(&format_yaml(&value[key]))));
        }
    }
    out.trim_end().to_string()
}

fn render_projects(value: &Value, palette: Palette) -> String {
    let rows = read_items(&value["projects"])
        .iter()
        .map(|project| {
            let first = project["first"].as_bool().unwrap_or(false);
            vec![
                Cell::plain(stringify(&project["project"])),
                Cell::new(if first { "first" } else { "" }, Tone::Dim),
                describe_ready(&project["ready"]),
                Cell::plain(format_sizes(&project["limits"])),
                Cell::plain(stringify(&project["address"])),
            ]
        })
        .collect();
    let mut out = format!(
        "Projects in {}\n",
        palette.emphasize(&stringify(&value["tenant"]))
    );
    out.push_str(&format_table(
        &["PROJECT", "", "READY", "LIMITS", "ADDRESS"],
        rows,
        palette,
    ));
    for project in read_items(&value["projects"]) {
        if let Some(message) = project["message"].as_str() {
            out.push_str(&format!("{}: {message}.\n", stringify(&project["project"])));
        }
    }
    let room = &value["new_project"];
    if let Some(reason) = room["why_not"].as_str() {
        out.push_str(&format!("You can't make another now: {reason}.\n"));
    } else if !room["left"].is_null() {
        out.push_str(&format!(
            "Left for new projects: {}.\n",
            format_sizes(&room["left"])
        ));
    }
    out.push_str("Pass --project <name> to work in one; leave it out for the first.");
    out
}

/// The project someone just made, and what is left for another.
fn render_project(value: &Value, palette: Palette) -> String {
    let mut out = format!(
        "Made the project {}, with up to {}.\nIts address: {}\n",
        palette.emphasize(&stringify(&value["project"])),
        format_sizes(&value["limits"]),
        palette.paint(&stringify(&value["address"]), CYAN)
    );
    if !value["left"].is_null() {
        out.push_str(&format!(
            "Left for new projects: {}.\n",
            format_sizes(&value["left"])
        ));
    }
    if let Some(largest) = value["largest_web_image_disk_gb"].as_u64() {
        out.push_str(&format!(
            "It holds a disk of up to {largest} GB made from an image on the web, since the import takes about three times its size.\n"
        ));
    }
    out.push_str("It is ready in about a minute. `remix projects` says when.");
    out
}

/// "4 vCPU, 8 GB memory, 25 GB disk", with the cluster when there is one.
fn format_sizes(sizes: &Value) -> String {
    let units = format!(
        "{} vCPU, {} GB memory, {} GB disk",
        stringify(&sizes["cpu"]),
        stringify(&sizes["memory_gb"]),
        stringify(&sizes["disk_gb"])
    );
    if sizes["cluster"] == true {
        format!("{units}, own cluster")
    } else {
        units
    }
}

fn render_kinds(value: &Value, palette: Palette) -> String {
    let rows = read_items(&value["kinds"])
        .iter()
        .map(|kind| {
            let create = kind["can_create"].as_bool().unwrap_or(false);
            vec![
                Cell::plain(stringify(&kind["kind"])),
                Cell::new(
                    if create { "yes" } else { "no" },
                    if create { Tone::Good } else { Tone::Dim },
                ),
                Cell::plain(stringify(&kind["about"])),
            ]
        })
        .collect();
    format_table(&["KIND", "CAN CREATE", "ABOUT"], rows, palette)
        .trim_end()
        .to_string()
}

fn render_kind(value: &Value, palette: Palette) -> String {
    let mut out = format!(
        "{}  {}\n",
        palette.emphasize(&stringify(&value["kind"])),
        stringify(&value["about"])
    );
    let price = &value["price"];
    out.push_str(&format!(
        "At its defaults: {} ({})\n",
        palette.paint(&format_euros(&price["monthly_eur"]), CYAN),
        stringify(&price["note"])
    ));
    let rows: Vec<Vec<Cell>> = read_items(&value["settings"])
        .iter()
        .map(|setting| {
            vec![
                Cell::plain(stringify(&setting["setting"])),
                Cell::plain(compact(&setting["type"])),
                Cell::plain(compact(&setting["default"])),
                Cell::plain(stringify(&setting["about"])),
            ]
        })
        .collect();
    if !rows.is_empty() {
        out.push('\n');
        out.push_str(&format_table(
            &["SETTING", "TYPE", "DEFAULT", "ABOUT"],
            rows,
            palette,
        ));
    }
    if let Some(note) = value["note"].as_str() {
        out.push_str(&format!("\n{}\n", palette.paint(note, SLATE)));
    }
    if !value["schema"].is_null() {
        out.push_str(&format!(
            "\nSchema\n{}\n",
            serde_json::to_string_pretty(&value["schema"]).unwrap_or_default()
        ));
    }
    out.trim_end().to_string()
}

fn render_apps(value: &Value, palette: Palette) -> String {
    let apps = read_items(&value["apps"]);
    if apps.is_empty() {
        return format!(
            "No apps in {} yet. `remix kinds` lists what you can create.",
            stringify(&value["tenant"])
        );
    }
    let rows = apps
        .iter()
        .map(|app| {
            vec![
                Cell::plain(stringify(&app["kind"])),
                Cell::plain(stringify(&app["name"])),
                describe_ready(&app["ready"]),
                Cell::plain(stringify(&app["source"])),
                Cell::new(&format_euros(&app["estimated_eur_month"]), Tone::Plain).align_right(),
            ]
        })
        .collect();
    let mut out = format!(
        "Apps in {}\n",
        palette.emphasize(&stringify(&value["tenant"]))
    );
    out.push_str(&format_table(
        &["KIND", "NAME", "READY", "SOURCE", "€/MONTH"],
        rows,
        palette,
    ));
    out.push_str(&format!(
        "Total: {} a month\n{}",
        palette.paint(&format_euros(&value["estimated_eur_month"]), CYAN),
        palette.paint(&stringify(&value["note"]), SLATE)
    ));
    out
}

fn render_app(value: &Value, palette: Palette) -> String {
    let state = describe_ready(&value["ready"]);
    let mut out = format!(
        "{} {}  {}\n",
        stringify(&value["kind"]),
        palette.emphasize(&stringify(&value["name"])),
        palette.paint(&state.text, state.tone.color().unwrap_or(GREEN))
    );
    let mut facts = vec![
        ("Source", stringify(&value["source"])),
        (
            "Estimate",
            format!("{} a month", format_euros(&value["estimated_eur_month"])),
        ),
    ];
    for (label, key) in [
        ("Version", "version"),
        ("Message", "message"),
        ("File", "file"),
    ] {
        if let Some(found) = value[key].as_str() {
            facts.push((label, found.to_string()));
        }
    }
    for (label, fact) in facts {
        out.push_str(&format!("{:<10}{fact}\n", label));
    }
    let conditions: Vec<Vec<Cell>> = read_items(&value["conditions"])
        .iter()
        .map(|condition| {
            let good = condition["status"] == "True";
            vec![
                Cell::plain(stringify(&condition["type"])),
                Cell::new(
                    &stringify(&condition["status"]),
                    if good { Tone::Good } else { Tone::Warn },
                ),
                Cell::plain(stringify(&condition["message"])),
            ]
        })
        .collect();
    if !conditions.is_empty() {
        out.push('\n');
        out.push_str(&format_table(
            &["CONDITION", "STATUS", "MESSAGE"],
            conditions,
            palette,
        ));
    }
    if !value["connect"].is_null() {
        out.push_str(&format!(
            "\nConnect\n{}",
            indent(&format_yaml(&value["connect"]))
        ));
    }
    out.push_str(&format!(
        "\nSettings\n{}",
        indent(&format_yaml(&value["values"]))
    ));
    out.trim_end().to_string()
}

/// A plan's text, with or without the line on how to apply it.
pub fn render_plan(value: &Value, palette: Palette, hint: bool) -> String {
    let price = &value["price"];
    let change = price["change_eur_month"].as_f64().unwrap_or(0.0);
    let tone = match change {
        more if more > 0.0 => AMBER,
        less if less < 0.0 => GREEN,
        _ => SLATE,
    };
    let sign = if change > 0.0 { "+" } else { "" };
    let mut out = format!(
        "Plan: {} {} {} in {}\n",
        stringify(&value["action"]),
        stringify(&value["kind"]),
        palette.emphasize(&stringify(&value["name"])),
        stringify(&value["tenant"])
    );
    out.push_str(&format!(
        "Monthly price  {} -> {}   {}\n",
        format_euros(&price["before_eur_month"]),
        palette.emphasize(&format_euros(&price["after_eur_month"])),
        palette.emphasize(&palette.paint(
            &format!("{sign}{} a month", format_euros(&price["change_eur_month"])),
            tone
        )),
    ));
    if price.get("largest_after_eur_month").is_some() {
        out.push_str(&format!(
            "Largest size   {} -> {}\n",
            format_euros(&price["largest_before_eur_month"]),
            palette.emphasize(&format_euros(&price["largest_after_eur_month"])),
        ));
    }
    if let Some(units) = describe_units(&price["units_after"]) {
        out.push_str(&format!("Declares       {units}\n"));
    }
    out.push_str(&format!(
        "{}\n",
        palette.paint(
            &format!("{} {}", stringify(&price["how"]), stringify(&price["note"])),
            SLATE
        )
    ));
    for warning in read_items(&value["warnings"]) {
        out.push_str(&format!(
            "{} {}\n",
            palette.paint("warning:", AMBER),
            stringify(warning)
        ));
    }
    if let Some(file) = value["file"].as_str().filter(|_| value["source"] == "repo") {
        out.push_str(&format!(
            "\nYour repo manages this app, so change {} (`remix write` writes it), then commit and push, or open a pull request. The next deploy applies it.",
            palette.emphasize(file)
        ));
        return out;
    }
    let approval = &value["approval"];
    if approval["needed"] == true && value["plan_id"].is_null() {
        out.push_str(
            "This change raises the monthly price, so an owner or an admin approves it in the panel, and approvals there aren't open to the CLI yet. Make the change in the dashboard instead.",
        );
        return out;
    }
    if let Some(link) = approval["link"].as_str() {
        out.push_str(&format!(
            "Approve it at  {}\n{}\n",
            palette.emphasize(link),
            palette.paint(
                "It raises the monthly price, so an owner or an admin of the organization approves it in the panel, with a code from their authenticator app, before it applies.",
                SLATE
            )
        ));
    }
    if let Some(plan) = value["plan_id"].as_str() {
        out.push_str(&format!(
            "Plan ID        {} (good for {} minutes)",
            palette.paint(plan, CYAN),
            stringify(&value["expires_in_minutes"])
        ));
        if hint {
            let first = if approval["link"].is_string() {
                "Once it is approved, apply it"
            } else {
                "Apply it"
            };
            out.push_str(&format!(
                "\n\n{first} with the same settings:\n  remix apply {}/{} ... --plan {plan}",
                stringify(&value["kind"]).to_lowercase(),
                stringify(&value["name"])
            ));
        }
    }
    out
}

fn render_applied(value: &Value, palette: Palette) -> String {
    let app = &value["app"];
    let target = format!(
        "{}/{}",
        stringify(&app["kind"]).to_lowercase(),
        stringify(&app["name"])
    );
    let mut out = format!(
        "Applied. {} {} is being made or changed; `remix app {target}` shows when it is ready.",
        stringify(&app["kind"]),
        palette.emphasize(&stringify(&app["name"]))
    );
    for warning in read_items(&value["warnings"]) {
        out.push_str(&format!(
            "\n{} {}",
            palette.paint("warning:", AMBER),
            stringify(warning)
        ));
    }
    out
}

fn render_deleted(value: &Value) -> String {
    format!(
        "Deleted {} {} and its data. Nightly backups stay for 30 days.",
        stringify(&value["kind"]),
        stringify(&value["name"])
    )
}

fn render_written(value: &Value, palette: Palette) -> String {
    let path = stringify(&value["path"]);
    let mut out = match value["written_to"].as_str() {
        Some(_) => format!("Wrote {}\n", palette.emphasize(&path)),
        None => format!(
            "Not in a git checkout, so here is {path} to commit yourself:\n\n{}\n",
            stringify(&value["text"])
        ),
    };
    let price = &value["price"];
    out.push_str(&format!(
        "Monthly price  {} -> {}\n",
        format_euros(&price["before_eur_month"]),
        palette.emphasize(&format_euros(&price["after_eur_month"]))
    ));
    for warning in read_items(&value["warnings"]) {
        out.push_str(&format!(
            "{} {}\n",
            palette.paint("warning:", AMBER),
            stringify(warning)
        ));
    }
    out.push_str("Commit and push, or open a pull request; the next deploy applies it.");
    out
}

/// Declared units in words, such as `2 vCPU, 4 GB memory, 20 GB disk`.
fn describe_units(units: &Value) -> Option<String> {
    let parts: Vec<String> = [
        ("vcpu", "vCPU"),
        ("memory_gb", "GB memory"),
        ("disk_gb", "GB disk"),
    ]
    .iter()
    .filter_map(|(key, label)| {
        units[*key]
            .as_f64()
            .filter(|amount| *amount > 0.0)
            .map(|amount| format!("{} {label}", trim_number(amount)))
    })
    .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// A ready dot and word.
fn describe_ready(value: &Value) -> Cell {
    if value.as_bool().unwrap_or(false) {
        Cell::new("● ready", Tone::Good)
    } else {
        Cell::new("● not ready", Tone::Warn)
    }
}

/// An amount in euros, `€12.50`.
pub fn format_euros(value: &Value) -> String {
    format!("€{:.2}", value.as_f64().unwrap_or(0.0))
}

/// A number without a trailing `.0`.
fn trim_number(amount: f64) -> String {
    let text = format!("{amount:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A JSON string as text, anything else as compact JSON, `null` as nothing.
fn stringify(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// A short form of a value for a table cell.
fn compact(value: &Value) -> String {
    let text = stringify(value);
    if text.chars().count() > 24 {
        format!("{}…", text.chars().take(23).collect::<String>())
    } else {
        text
    }
}

/// The items of a JSON array, or none.
fn read_items(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// A value as YAML, for answers without a layout of their own.
pub fn format_yaml(value: &Value) -> String {
    serde_norway::to_string(value).unwrap_or_else(|_| value.to_string())
}

/// Every line indented by two spaces.
fn indent(text: &str) -> String {
    text.lines().map(|line| format!("  {line}\n")).collect()
}

/// How a cell is colored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Plain,
    Good,
    Warn,
    Dim,
}

impl Tone {
    fn color(self) -> Option<Color> {
        match self {
            Tone::Plain => None,
            Tone::Good => Some(GREEN),
            Tone::Warn => Some(AMBER),
            Tone::Dim => Some(SLATE),
        }
    }
}

/// One table cell: its text, color and alignment.
#[derive(Debug, Clone)]
struct Cell {
    text: String,
    tone: Tone,
    right: bool,
}

impl Cell {
    fn new(text: &str, tone: Tone) -> Self {
        Self {
            text: text.to_string(),
            tone,
            right: false,
        }
    }

    fn plain(text: String) -> Self {
        Self {
            text,
            tone: Tone::Plain,
            right: false,
        }
    }

    fn align_right(mut self) -> Self {
        self.right = true;
        self
    }
}

/// A table with a header row, columns padded to their widest cell.
fn format_table(headers: &[&str], rows: Vec<Vec<Cell>>, palette: Palette) -> String {
    let mut widths: Vec<usize> = headers
        .iter()
        .map(|header| header.chars().count())
        .collect();
    for row in &rows {
        for (index, cell) in row.iter().enumerate() {
            if let Some(width) = widths.get_mut(index) {
                *width = (*width).max(cell.text.chars().count());
            }
        }
    }
    let last = headers.len().saturating_sub(1);
    let mut out = String::new();
    let header: Vec<String> = headers
        .iter()
        .zip(&widths)
        .enumerate()
        .map(|(index, (header, width))| {
            let padded = if index == last {
                header.to_string()
            } else {
                format!("{header:<width$}")
            };
            palette.paint(&padded, SLATE)
        })
        .collect();
    out.push_str(header.join("  ").trim_end());
    out.push('\n');
    for row in rows {
        let cells: Vec<String> = row
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(index, (cell, width))| {
                let padded = match (cell.right, index == last) {
                    (true, _) => format!("{:>width$}", cell.text),
                    (false, true) => cell.text.clone(),
                    (false, false) => format!("{:<width$}", cell.text),
                };
                match cell.tone.color() {
                    Some(color) => palette.paint(&padded, color),
                    None => padded,
                }
            })
            .collect();
        out.push_str(cells.join("  ").trim_end());
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lists_apps_as_a_table_with_a_total() {
        let value = json!({
            "tenant": "acme",
            "apps": [
                {"kind": "Postgres", "name": "main", "ready": true, "source": "direct", "estimated_eur_month": 25.0},
                {"kind": "VMInstance", "name": "web", "ready": false, "source": "repo", "estimated_eur_month": 30.5},
            ],
            "estimated_eur_month": 55.5,
            "note": "Estimates.",
        });
        let text = render("list_apps", &value, Palette::none());
        assert!(
            text.contains("KIND        NAME  READY        SOURCE  €/MONTH"),
            "{text}"
        );
        assert!(
            text.contains("Postgres    main  ● ready      direct   €25.00"),
            "{text}"
        );
        assert!(text.contains("Total: €55.50 a month"));
    }

    #[test]
    fn shows_the_price_change_of_a_plan() {
        let value = json!({
            "plan_id": "p1.9.abc", "action": "change", "kind": "Postgres", "name": "main", "tenant": "acme",
            "price": {"before_eur_month": 25.0, "after_eur_month": 35.0, "change_eur_month": 10.0,
                      "units_after": {"vcpu": 1.0, "memory_gb": 2.0, "disk_gb": 20.0}, "how": "units", "note": "estimate"},
            "warnings": [], "expires_in_minutes": 15,
        });
        let text = render("plan_app", &value, Palette::none());
        assert!(
            text.contains("Monthly price  €25.00 -> €35.00   +€10.00 a month"),
            "{text}"
        );
        assert!(
            text.contains("Declares       1 vCPU, 2 GB memory, 20 GB disk"),
            "{text}"
        );
        assert!(
            text.contains("remix apply postgres/main ... --plan p1.9.abc"),
            "{text}"
        );
    }

    #[test]
    fn a_plan_that_raises_the_bill_shows_where_to_approve_it() {
        let value = json!({
            "plan_id": "a1.9.7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e01.abc", "action": "create", "kind": "Postgres", "name": "main", "tenant": "acme",
            "price": {"before_eur_month": 0.0, "after_eur_month": 40.0, "change_eur_month": 40.0, "how": "units", "note": "estimate"},
            "approval": {"needed": true, "id": "7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e01", "link": "https://app.example/orgs/o/changes/7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e01"},
            "warnings": [], "expires_in_minutes": 60,
        });
        let text = render("plan_app", &value, Palette::none());
        assert!(
            text.contains("Approve it at  https://app.example/orgs/o/changes/"),
            "{text}"
        );
        assert!(text.contains("(good for 60 minutes)"), "{text}");
        assert!(
            text.contains("Once it is approved, apply it with the same settings:"),
            "{text}"
        );
    }

    #[test]
    fn a_plan_whose_approval_is_not_open_names_the_dashboard() {
        let value = json!({
            "action": "create", "kind": "Postgres", "name": "main", "tenant": "acme",
            "price": {"before_eur_month": 0.0, "after_eur_month": 40.0, "change_eur_month": 40.0},
            "approval": {"needed": true, "available": false},
        });
        let text = render("plan_app", &value, Palette::none());
        assert!(
            text.contains("Make the change in the dashboard instead."),
            "{text}"
        );
        assert!(!text.contains("--plan"));
    }

    #[test]
    fn a_repo_plan_names_the_file() {
        let value = json!({
            "action": "change", "kind": "Postgres", "name": "main", "tenant": "acme", "source": "repo",
            "file": "deploy/postgres-main.yaml",
            "price": {"before_eur_month": 25.0, "after_eur_month": 25.0, "change_eur_month": 0.0},
        });
        let text = render("plan_app", &value, Palette::none());
        assert!(text.contains("change deploy/postgres-main.yaml"), "{text}");
        assert!(!text.contains("--plan"));
    }

    #[test]
    fn an_unavailable_answer_is_one_line_with_the_panel() {
        let value = json!({"available": false, "message": "usage is not available", "panel": "https://app.example/orgs/x/usage"});
        assert_eq!(
            render("usage", &value, Palette::none()),
            "Not available in the CLI yet. Open the panel: https://app.example/orgs/x/usage"
        );
    }
}
