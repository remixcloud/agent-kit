//! The tools that work on apps through the apps API.

use serde_json::{Map, Value, json};

use super::access::{may_change, not_repo};
use super::specs::{
    Apply, Change, Delete, DescribeKind, InTenant, ListApps, OneApp, PowerServer, WriteFile,
};
use super::{Place, Scope, Session, parse};
use crate::Error;
use crate::app::{App, Source, build_object, canonical, merge};
use crate::apps::{AppsClient, Kind, Written};
use crate::config::{DEPLOY_FOLDER, SOURCE_LABEL};
use crate::names::check_app;
use crate::plan::{
    self, APPROVAL_LIFETIME, Approval, Change as Planned, Consent, PLAN_LIFETIME, Waiting,
};
use crate::portal::Answer;
use crate::price::{
    Estimate, check_shape, estimate, estimate_all, estimate_app, estimate_change, find_beside,
    find_list, part_of, price_settings, shares_disks,
};
use crate::repo;

pub async fn list_kinds(session: &Session, input: Value) -> Result<Value, Error> {
    let args: InTenant = parse(input)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    let apps = session.apps_at(&scope.namespace);
    let kinds: Vec<Value> = apps
        .kinds()
        .await?
        .iter()
        .map(|kind| {
            json!({
                "kind": kind.kind,
                "about": about(&kind.kind),
                "can_create": scope.role.can_change() && kind.verbs.iter().any(|verb| verb == "create"),
            })
        })
        .collect();
    Ok(json!({ "tenant": scope.tenant,
        "project": scope.project, "kinds": kinds }))
}

pub async fn describe_kind(session: &Session, input: Value) -> Result<Value, Error> {
    let args: DescribeKind = parse(input)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let schema = apps.schema(&kind).await?;
    let defaults = schema.as_ref().map(defaults_of).unwrap_or_default();
    let mut answer = json!({
        "kind": kind.kind,
        "about": about(&kind.kind),
        "settings": schema.as_ref().map(summary).unwrap_or_default(),
        "price": estimate(&kind.kind, &Value::Object(defaults)),
    });
    if args.full {
        answer["schema"] = schema.unwrap_or(Value::Null);
    }
    if answer["settings"].as_array().is_none_or(Vec::is_empty) {
        answer["note"] = json!(
            "This kind's settings are not readable with your role; get_app on an existing app shows real settings."
        );
    }
    Ok(answer)
}

pub async fn list_apps(session: &Session, input: Value) -> Result<Value, Error> {
    let args: ListApps = parse(input)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    let apps = session.apps_at(&scope.namespace);
    let found = match &args.kind {
        Some(kind) => apps.list(&apps.find_kind(kind).await?).await?,
        None => apps.list_all().await?,
    };
    let prices = price_together(&apps, &found).await;
    let total: f64 = prices.iter().map(|price| price.monthly_eur).sum();
    let listed: Vec<Value> = found
        .iter()
        .zip(&prices)
        .map(|(app, price)| brief_at(app, price))
        .collect();
    Ok(json!({
        "tenant": scope.tenant,
        "project": scope.project,
        "apps": listed,
        "estimated_eur_month": round(total),
        "note": "Estimates by the price list for what each app declares, as if every server runs. Buckets bill on what they hold. The bill comes from usage.",
    }))
}

pub async fn get_app(session: &Session, input: Value) -> Result<Value, Error> {
    let args: OneApp = parse(input)?;
    check_name(&args.name)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let app = apps
        .get(&kind, &args.name)
        .await?
        .ok_or_else(|| missing(&kind, &args.name))?;
    let prices = price_together(&apps, std::slice::from_ref(&app)).await;
    let mut answer = prices
        .first()
        .map_or_else(|| brief(&app), |price| brief_at(&app, price));
    answer["values"] = app.values.clone();
    answer["conditions"] = serde_json::to_value(&app.conditions)?;
    answer["connect"] = connection(&kind, &app.name);
    if app.source() == Source::Repo {
        answer["file"] = json!(repo::file_path(DEPLOY_FOLDER, &app.kind, &app.name));
    }
    Ok(answer)
}

pub async fn plan_app(session: &Session, input: Value) -> Result<Value, Error> {
    let args: Change = parse(input)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    may_change(&scope)?;
    check_name(&args.name)?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let current = apps.get(&kind, &args.name).await?;
    if let Some(app) = &current {
        refuse_part(&kind, app)?;
    }
    let draft = Draft::new(
        &kind,
        &args.name,
        current.as_ref(),
        &args.values,
        &scope.namespace,
    );
    let written = match &current {
        Some(_) => apps.replace(&kind, &args.name, &draft.object, true).await?,
        None => apps.create(&kind, &draft.object, true).await?,
    };
    let after_values = written
        .object
        .get("spec")
        .cloned()
        .unwrap_or_else(|| draft.values.clone());
    refuse_shape(&kind, &args.name, &after_values, current.as_ref())?;
    let changed = draft.result(&after_values);
    let beside = read_beside(&apps, current.as_ref(), &changed).await?;
    let (before, after) = estimate_change(current.as_ref(), &changed, &beside);
    let mut answer = json!({
        "action": if current.is_some() { "change" } else { "create" },
        "kind": kind.kind,
        "name": args.name,
        "tenant": scope.tenant,
        "project": scope.project,
        "price": price_change(&before, &after),
        "warnings": written.warnings,
        "values": after_values,
    });
    let repo_app = current
        .as_ref()
        .is_some_and(|app| app.source() == Source::Repo);
    if repo_app {
        answer["source"] = json!("repo");
        answer["file"] = json!(repo::file_path(DEPLOY_FOLDER, &kind.kind, &args.name));
        answer["next"] = json!(
            "This app is managed by the repo. Tell the person the monthly price change and ask for a yes. Then change its file with write_app_file and open a pull request; their merge applies it. apply_app refuses repo apps."
        );
        return Ok(answer);
    }
    let planned = draft.change(&session.person.subject, &scope.namespace);
    let asked = Asked {
        scope: &scope,
        current: current.as_ref(),
        draft: &draft,
        after: &answer["values"],
        planned: &planned,
        beside: &beside,
    };
    let approval = match ask_approval(session, &asked).await {
        Ok(Answer::Kept(approval)) => approval,
        Ok(Answer::NoRaise) => {
            answer["plan_id"] = json!(session.plans.sign(&planned, plan::now()));
            answer["expires_in_minutes"] = json!(PLAN_LIFETIME / 60);
            answer["next"] = json!(
                "This change doesn't raise the monthly price. Tell the person what it changes and the monthly price change, in plain words, and ask for a yes. Then call apply_app with the same kind, name and values and this plan_id."
            );
            return Ok(answer);
        }
        Err(Error::NotAvailable { .. }) => {
            answer["approval"] = json!({ "needed": true, "available": false });
            answer["next"] = json!(if raises_bill(current.is_none(), &before, &after) {
                "This change raises the monthly price, so an owner or an admin of the organization approves it in the panel, and approvals in the panel aren't open to this agent yet. Nothing was changed. Tell the person the monthly price change in plain words, and that they can make the change themselves in the dashboard."
            } else {
                "The panel says whether a change raises the monthly price, and it isn't open to this agent yet. Nothing was changed. Tell the person the monthly price change in plain words, and that they can make the change themselves in the dashboard."
            });
            return Ok(answer);
        }
        Err(error) => return Err(error),
    };
    let id = approval["id"].as_str().unwrap_or_default();
    let link = approval["link"].as_str().unwrap_or_default();
    let digest = approval["plan"].as_str().unwrap_or_default();
    let signed = Approval { id, digest };
    answer["plan_id"] = json!(
        session
            .plans
            .sign_for_portal(&planned, &signed, plan::now())?
    );
    answer["expires_in_minutes"] = json!(APPROVAL_LIFETIME / 60);
    answer["approval"] = json!({
        "needed": true,
        "id": id,
        "link": link,
        "expires_at": approval["expiresAt"],
    });
    answer["next"] = json!(format!(
        "This change raises the monthly price, so the person approves it in the panel, not in the chat. Tell them what it creates or changes and the monthly price change, in plain words, and give them this link to approve it: {link} . Only an owner or an admin of the organization can approve it, with a code from their authenticator app, within {} minutes. Once they say they approved it, call apply_app with the same kind, name and values and this plan_id. The approval is good for this one change. If they decline it, nothing changes.",
        APPROVAL_LIFETIME / 60
    ));
    Ok(answer)
}

pub async fn apply_app(session: &Session, input: Value) -> Result<Value, Error> {
    let args: Apply = parse(input)?;
    check_name(&args.name)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    may_change(&scope)?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let current = apps.get(&kind, &args.name).await?;
    if let Some(app) = &current {
        not_repo(app)?;
        refuse_part(&kind, app)?;
    }
    let draft = Draft::new(
        &kind,
        &args.name,
        current.as_ref(),
        &args.values,
        &scope.namespace,
    );
    let planned = draft.change(&session.person.subject, &scope.namespace);
    let standing = match session.plans.verify(&args.plan_id, &planned, plan::now())? {
        Consent::Chat if current.is_none() => {
            return Err(Error::Refused(
                "a new app raises the monthly price, so the person approves it in the panel; plan it again with plan_app, which gives the link".into(),
            ));
        }
        Consent::Chat => Standing::Chat,
        Consent::Portal(waiting) => {
            check_approved(session, &waiting, &planned).await?;
            write_draft(&apps, &kind, &draft, Standing::Approved, true).await?;
            use_approval(session, waiting.approval()).await?;
            Standing::Used
        }
    };
    let written = write_draft(&apps, &kind, &draft, standing, false).await?;
    let app = App::from_object(&written.object);
    Ok(json!({
        "applied": true,
        "app": brief(&app),
        "warnings": written.warnings,
        "next": "The platform is making the change. Call get_app in a minute to see it become ready.",
    }))
}

pub async fn delete_app(session: &Session, input: Value) -> Result<Value, Error> {
    let args: Delete = parse(input)?;
    check_name(&args.name)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    may_change(&scope)?;
    if args.confirm_name != args.name {
        return Err(Error::Refused(
            "confirm_name must repeat the app's name exactly; ask the person to confirm the delete"
                .into(),
        ));
    }
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let app = apps
        .get(&kind, &args.name)
        .await?
        .ok_or_else(|| missing(&kind, &args.name))?;
    if app.source() == Source::Repo {
        return Err(Error::Refused(format!(
            "{} {} is managed by the repo; delete it by removing {} in a pull request the person merges",
            app.kind,
            app.name,
            repo::file_path(DEPLOY_FOLDER, &app.kind, &app.name)
        )));
    }
    apps.delete(&kind, &args.name).await?;
    Ok(json!({
        "deleted": true,
        "kind": kind.kind,
        "name": args.name,
        "note": "The app and its data are gone. Nightly backups stay for 30 days.",
    }))
}

pub async fn write_app_file(session: &Session, input: Value) -> Result<Value, Error> {
    let args: WriteFile = parse(input)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    check_name(&args.name)?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let values = Value::Object(args.values.clone());
    let current = apps.get(&kind, &args.name).await?;
    let mut warnings = Vec::new();
    let mut checked_values = values.clone();
    if scope.role.can_change() {
        let mut labels = current
            .as_ref()
            .map(|app| app.labels.clone())
            .unwrap_or_default();
        labels.insert(SOURCE_LABEL.into(), json!("repo"));
        let version = current
            .as_ref()
            .and_then(|app| app.resource_version.as_deref());
        let object = build_object(
            &kind.kind,
            &args.name,
            apps.namespace(),
            labels,
            version,
            &values,
        );
        let written = match &current {
            Some(_) => apps.replace(&kind, &args.name, &object, true).await?,
            None => apps.create(&kind, &object, true).await?,
        };
        warnings = written.warnings;
        checked_values = written
            .object
            .get("spec")
            .cloned()
            .unwrap_or(values.clone());
    }
    refuse_shape(&kind, &args.name, &checked_values, current.as_ref())?;
    if let Some(app) = &current
        && app.source() != Source::Repo
    {
        warnings.push(format!(
            "{} {} exists already, made in the {}; once this file is applied, the repo manages it",
            app.kind,
            app.name,
            app.source().label()
        ));
    }
    let folder = args.folder.as_deref().unwrap_or(DEPLOY_FOLDER);
    let path = repo::file_path(folder, &kind.kind, &args.name);
    let text = repo::render(&kind.kind, &args.name, &values)?;
    let labels = current.as_ref().map(|app| app.labels.clone());
    let changed = App {
        kind: kind.kind.clone(),
        name: args.name.clone(),
        namespace: scope.namespace.clone(),
        labels: labels.unwrap_or_default(),
        resource_version: None,
        values: checked_values,
        conditions: Vec::new(),
        version: None,
    };
    let beside = read_beside(&apps, current.as_ref(), &changed).await?;
    let (before, after) = estimate_change(current.as_ref(), &changed, &beside);
    let written_to = match &session.place {
        Place::Local { root: Some(root) } => Some(
            repo::write(root, &path, &text, args.replace)?
                .display()
                .to_string(),
        ),
        _ => None,
    };
    Ok(json!({
        "path": path,
        "written": written_to.is_some(),
        "written_to": written_to,
        "text": if written_to.is_some() { Value::Null } else { Value::String(text) },
        "price": price_change(&before, &after),
        "warnings": warnings,
        "next": "Show the person the monthly price change. Then commit the file and push, or open a pull request for the person to merge. The platform applies it within a few minutes; deploy_status and get_app show when.",
    }))
}

pub async fn power_server(session: &Session, input: Value) -> Result<Value, Error> {
    let args: PowerServer = parse(input)?;
    check_name(&args.name)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    may_change(&scope)?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind("VMInstance").await?;
    apps.get(&kind, &args.name)
        .await?
        .ok_or_else(|| missing(&kind, &args.name))?;
    apps.power(&args.name, args.action).await?;
    Ok(json!({ "done": true, "server": args.name, "action": args.action }))
}

/// True when a change raises the monthly price: every new app, and any change that prices
/// higher now or at the largest size its settings allow.
fn raises_bill(creates: bool, before: &Estimate, after: &Estimate) -> bool {
    creates || after.raises(before)
}

/// A change as the portal is asked about it, and as it keeps one that raises the bill.
struct Asked<'plan> {
    scope: &'plan Scope,
    current: Option<&'plan App>,
    draft: &'plan Draft,
    /// The settings after the change, as the apps API filled them in.
    after: &'plan Value,
    planned: &'plan Planned<'plan>,
    /// The servers and disks whose price the change may move.
    beside: &'plan [App],
}

/// Asks the portal about the change. It says that the bill doesn't rise, or keeps the change for its approval
/// and answers its ID, its page and when it expires.
async fn ask_approval(session: &Session, asked: &Asked<'_>) -> Result<Answer, Error> {
    let beside: Vec<Value> = asked
        .beside
        .iter()
        .map(|app| json!({ "kind": app.kind, "name": app.name, "settings": price_settings(app) }))
        .collect();
    let body = json!({
        "tenant": asked.scope.tenant,
        "project": asked.scope.project,
        "kind": asked.planned.kind,
        "name": asked.planned.name,
        "partOf": asked.draft.labels.get("app.kubernetes.io/name"),
        "before": asked.current.map(|app| &app.values),
        "after": asked.after,
        "list": find_list(plan::now()).from,
        "beside": beside,
    });
    session.portal.ask_change(&body).await
}

/// The servers and disks beside an app whose price a change of it may move, or none for an app of another kind.
async fn read_beside(
    apps: &AppsClient,
    before: Option<&App>,
    after: &App,
) -> Result<Vec<App>, Error> {
    if !shares_disks(after) {
        return Ok(Vec::new());
    }
    let mut found = Vec::new();
    for name in ["VMInstance", "VMDisk"] {
        let kind = apps.find_kind(name).await?;
        found.extend(apps.list(&kind).await?);
    }
    let changed: Vec<&App> = before.into_iter().chain([after]).collect();
    Ok(find_beside(&changed, &found))
}

/// Refuses a direct change to a part of another app, such as a container server's disk:
/// that app makes and bills its parts, and the next change to it would undo this one.
fn refuse_part(kind: &Kind, app: &App) -> Result<(), Error> {
    match part_of(&kind.kind, &app.labels) {
        Some(owner) => Err(Error::Refused(format!(
            "{} {} is part of a {owner}, and we bill it with that app; change the {owner} itself instead",
            kind.kind, app.name
        ))),
        None => Ok(()),
    }
}

/// Refuses a size with more vCPU than its memory allows, before anyone is asked about its price.
fn refuse_shape(
    kind: &Kind,
    name: &str,
    after: &Value,
    current: Option<&App>,
) -> Result<(), Error> {
    match check_shape(&kind.kind, after, current.map(|app| &app.values)) {
        Some(shape) => Err(Error::Refused(format!(
            "{} {name} would have {} vCPU with {} GB of memory. An app may have one vCPU for each GB of memory, and always one, so here at most {}. Choose less vCPU or more memory",
            kind.kind,
            round(shape.vcpu),
            round(shape.memory_gb),
            round(shape.most),
        ))),
        None => Ok(()),
    }
}

/// The price of each of `found`, as they run together. Some GB of a disk come free with the memory of the
/// server that has it, so the price of a disk needs the servers and the other disks beside it. Without
/// them we count the whole disk, which is never too little.
async fn price_together(apps: &AppsClient, found: &[App]) -> Vec<Estimate> {
    let has = |kind: &str| found.iter().any(|app| app.kind == kind);
    if !has("VMDisk") || has("VMInstance") {
        return estimate_all(found);
    }
    let mut beside = found.to_vec();
    for name in ["VMInstance", "VMDisk"] {
        let Ok(kind) = apps.find_kind(name).await else {
            continue;
        };
        let more = apps.list(&kind).await.unwrap_or_default();
        beside.extend(more.into_iter().filter(|app| {
            !found
                .iter()
                .any(|held| held.kind == app.kind && held.name == app.name)
        }));
    }
    let mut prices = estimate_all(&beside);
    prices.truncate(found.len());
    prices
}

/// Checks with the portal that an owner or an admin approved exactly this change, and that the approval holds.
async fn check_approved(
    session: &Session,
    waiting: &Waiting<'_>,
    planned: &Planned<'_>,
) -> Result<(), Error> {
    let found = match session.portal.change(waiting.approval()).await {
        Ok(found) => found,
        Err(Error::NotAvailable { .. }) => return Err(closed()),
        Err(error) if error.is_missing() => {
            return Err(Error::Refused(
                "there is no approval for this plan in the panel; plan the change again".into(),
            ));
        }
        Err(error) => return Err(error),
    };
    let decider = found["decidedBy"].as_str().unwrap_or("someone");
    let pending = match (found["state"].as_str(), found["usable"].as_bool()) {
        (Some("approved"), Some(true)) => false,
        (Some("pending"), _) => true,
        (Some("declined"), _) => {
            return Err(Error::Refused(format!(
                "{decider} declined this change in the panel, so nothing changed. Don't plan it again unless the person asks"
            )));
        }
        (Some("used"), _) => return Err(used()),
        _ => return Err(expired()),
    };
    let digest = found["plan"].as_str().unwrap_or_default();
    if session.plans.confirm(waiting, planned, digest).is_err() {
        return Err(Error::Refused(
            "this approval doesn't fit the change: the app's settings or the change differ from the plan, so nothing changed. Plan the change again and give the person the new link".into(),
        ));
    }
    if pending {
        let link = found["link"].as_str().unwrap_or_default();
        return Err(Error::Refused(format!(
            "nobody approved this change yet, so nothing changed. Ask the person to approve it at {link} , then call apply_app again with the same plan_id"
        )));
    }
    Ok(())
}

/// How many more times a write is tried after another write raced it, such as a status update.
const RETRIES: usize = 3;

/// Writes the draft. A replace that another write raced reads the app again and is tried once
/// more while the app's settings are still the ones planned, at most [`RETRIES`] more times.
async fn write_draft(
    apps: &AppsClient,
    kind: &Kind,
    draft: &Draft,
    standing: Standing,
    dry_run: bool,
) -> Result<Written, Error> {
    let Some(before) = &draft.before else {
        return match apps.create(kind, &draft.object, dry_run).await {
            Err(error) if error.is_conflict() => Err(standing.taken(&draft.name)),
            written => written,
        };
    };
    let mut object = draft.object.clone();
    for _ in 0..=RETRIES {
        match apps.replace(kind, &draft.name, &object, dry_run).await {
            Err(error) if error.is_conflict() => {}
            written => return written,
        }
        let Some(app) = apps.get(kind, &draft.name).await? else {
            return Err(standing.changed());
        };
        not_repo(&app)?;
        refuse_part(kind, &app)?;
        if canonical(&app.values) != *before {
            return Err(standing.changed());
        }
        object = draft.rebuild(&app);
    }
    Err(standing.busy())
}

/// Where the consent for a write stands, which a refusal tells the agent.
#[derive(Debug, Clone, Copy)]
enum Standing {
    /// The person said yes in the chat.
    Chat,
    /// Approved in the panel, and not used yet.
    Approved,
    /// Approved in the panel, and used for this change.
    Used,
}

impl Standing {
    /// The refusal when the app's settings changed after the plan.
    fn changed(self) -> Error {
        Error::Refused(match self {
            Standing::Chat => "the app's settings changed since this change was planned, so nothing changed. Plan it again and show the person its price".into(),
            Standing::Approved => "the app's settings changed since this change was planned, so nothing changed and the approval is still unused. Plan the change again and give the person the new link".into(),
            Standing::Used => "the approval was used for this change, but the app's settings changed just before it was written, so nothing changed. Plan the change again and give the person the new link; they approve it again".into(),
        })
    }

    /// The refusal when a new app's name was taken after the plan.
    fn taken(self, name: &str) -> Error {
        Error::Refused(match self {
            Standing::Used => format!(
                "the approval was used for this change, but an app named {name} was made just before this one was written, so nothing changed. Plan the change again and give the person the new link; they approve it again"
            ),
            _ => format!(
                "an app named {name} was made since this change was planned, so nothing changed. Plan the change again and give the person the new link"
            ),
        })
    }

    /// The refusal when other writes kept racing this one.
    fn busy(self) -> Error {
        Error::Refused(match self {
            Standing::Used => "the approval was used for this change, but the app kept changing while it was written, so nothing changed. Wait a minute, plan the change again and give the person the new link; they approve it again".into(),
            _ => "the app kept changing while this change was written, so nothing changed. Wait a minute and plan the change again".into(),
        })
    }
}

/// Marks the approval used, so it makes this one change and no other.
async fn use_approval(session: &Session, id: &str) -> Result<(), Error> {
    match session.portal.use_change(id).await {
        Ok(_) => Ok(()),
        Err(Error::NotAvailable { .. }) => Err(closed()),
        Err(Error::Api {
            status: 409,
            reason,
            ..
        }) if reason == "change_used" => Err(used()),
        Err(Error::Api { status: 409, .. }) => Err(expired()),
        Err(error) => Err(error),
    }
}

fn closed() -> Error {
    Error::Refused(
        "this change raises the monthly price and needs its approval in the panel, and approvals in the panel aren't open to this agent yet; nothing changed".into(),
    )
}

fn used() -> Error {
    Error::Refused(
        "this approval was used already, and an approval is good for one change; nothing changed. Plan the change again if the person wants it again".into(),
    )
}

fn expired() -> Error {
    Error::Refused(
        "the approval expired, so nothing changed. Plan the change again and give the person the new link".into(),
    )
}

/// The settings to send for a change, the object that carries them, and what a plan signs.
struct Draft {
    values: Value,
    labels: Map<String, Value>,
    object: Value,
    canonical: String,
    /// The canonical settings of the app when planned, or nothing for a new app.
    before: Option<String>,
    kind: String,
    name: String,
    namespace: String,
}

impl Draft {
    /// Merges `patch` over the current settings, or takes it whole for a new app.
    fn new(
        kind: &Kind,
        name: &str,
        current: Option<&App>,
        patch: &Map<String, Value>,
        namespace: &str,
    ) -> Self {
        let patch = Value::Object(patch.clone());
        let values = merge(current.map_or(&json!({}), |app| &app.values), &patch);
        let mut labels = current.map(|app| app.labels.clone()).unwrap_or_default();
        if current.is_none() {
            labels.insert(SOURCE_LABEL.into(), json!("direct"));
        }
        let version = current.and_then(|app| app.resource_version.clone());
        let object = build_object(
            &kind.kind,
            name,
            namespace,
            labels.clone(),
            version.as_deref(),
            &values,
        );
        let before = current.map(|app| canonical(&app.values));
        let canonical = canonical(&values);
        Self {
            values,
            labels,
            object,
            canonical,
            before,
            kind: kind.kind.clone(),
            name: name.to_string(),
            namespace: namespace.to_string(),
        }
    }

    /// The app as the change leaves it, with `values` as the apps API filled them in.
    fn result(&self, values: &Value) -> App {
        App {
            kind: self.kind.clone(),
            name: self.name.clone(),
            namespace: self.namespace.clone(),
            labels: self.labels.clone(),
            resource_version: None,
            values: values.clone(),
            conditions: Vec::new(),
            version: None,
        }
    }

    /// The object to send again over `app` as it is now, with its labels and resource version.
    fn rebuild(&self, app: &App) -> Value {
        build_object(
            &self.kind,
            &self.name,
            &self.namespace,
            app.labels.clone(),
            app.resource_version.as_deref(),
            &self.values,
        )
    }

    /// What a plan for this draft signs.
    fn change<'draft>(
        &'draft self,
        subject: &'draft str,
        namespace: &'draft str,
    ) -> Planned<'draft> {
        Planned {
            subject,
            namespace,
            kind: &self.kind,
            name: &self.name,
            values: &self.canonical,
            before: self.before.as_deref().unwrap_or_default(),
        }
    }
}

/// An app in a list: kind, name, state, path and estimate.
fn brief(app: &App) -> Value {
    brief_at(app, &estimate_app(&app.kind, &app.labels, &app.values))
}

/// An app in a few fields, at a price somebody worked out already.
fn brief_at(app: &App, estimate: &Estimate) -> Value {
    json!({
        "kind": app.kind,
        "name": app.name,
        "ready": app.ready(),
        "message": app.message(),
        "source": app.source(),
        "version": app.version,
        "estimated_eur_month": estimate.monthly_eur,
    })
}

/// The monthly price before and after a change, and at the largest size for an app that scales.
fn price_change(before: &Estimate, after: &Estimate) -> Value {
    let mut price = json!({
        "before_eur_month": before.monthly_eur,
        "after_eur_month": after.monthly_eur,
        "change_eur_month": round(after.monthly_eur - before.monthly_eur),
        "units_after": after.units,
        "how": after.note,
        "note": "An estimate by the price list, excluding VAT. Your tenant's limits still apply.",
    });
    if before.scales() || after.scales() {
        price["largest_before_eur_month"] = json!(before.ceiling_eur);
        price["largest_after_eur_month"] = json!(after.ceiling_eur);
        price["largest_note"] = json!(
            "What the app costs at the largest size its settings allow, such as a worker pool at its most workers. Tell the person this too."
        );
    }
    price
}

/// How apps in the tenant reach this one, for the kinds whose names are known.
fn connection(kind: &Kind, name: &str) -> Value {
    let release = format!("{}{name}", kind.release_prefix());
    match kind.kind.as_str() {
        "Postgres" => json!({
            "host": format!("{release}-rw"),
            "read_only_host": format!("{release}-ro"),
            "port": 5432,
            "note": "Connect as a user from this app's users setting. A person mints that user's password in the dashboard, on the app's Credentials tab, and sees it once, because only its hash is kept. Store it in a Secret that your apps can read. A user that already had a password keeps it until someone mints a new one; a new user has no password until its first mint.",
        }),
        "Redis" => json!({
            "credentials_secret": format!("{release}-auth"),
            "note": "Apps in the tenant read the password from this Secret by name. Its value is in the dashboard.",
        }),
        _ => Value::Null,
    }
}

/// Each top-level setting with its type, default and the first sentence of its description.
fn summary(schema: &Value) -> Value {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return json!([]);
    };
    let settings: Vec<Value> = properties
        .iter()
        .map(|(name, property)| {
            let about = property
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let first = about
                .split(". ")
                .next()
                .unwrap_or(about)
                .trim_end_matches('.');
            json!({
                "setting": name,
                "type": property.get("type").cloned().unwrap_or(Value::Null),
                "default": property.get("default").cloned().unwrap_or(Value::Null),
                "choices": property.get("enum").cloned().unwrap_or(Value::Null),
                "about": first,
            })
        })
        .collect();
    Value::Array(settings)
}

/// The defaults of the top-level settings, to price a kind at its default size.
fn defaults_of(schema: &Value) -> Map<String, Value> {
    schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|properties| {
            properties
                .iter()
                .filter_map(|(name, property)| {
                    property
                        .get("default")
                        .map(|value| (name.clone(), value.clone()))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One line on what each common kind is, in plain words.
fn about(kind: &str) -> &'static str {
    match kind {
        "VMInstance" => "A virtual server, for an app that runs as one process or container.",
        "VMDisk" => "A disk for a virtual server, from an image or empty.",
        "Postgres" => "A managed PostgreSQL database, with replicas and nightly backups.",
        "MariaDB" => "A managed MySQL-compatible database.",
        "Redis" => "A managed Redis, for caches and queues.",
        "NATS" => "Managed messaging and streams.",
        "Bucket" => "S3-compatible storage for files, billed on what it holds.",
        "Kubernetes" => "Your own Kubernetes cluster with workers.",
        "Harbor" => "A private container registry.",
        "Tenant" => "A sub-tenant, to split apps by team or stage.",
        "Zulip" => "Team chat for your organization, with its own database.",
        "StaticSite" => {
            "A website from your own files, served with HTTPS at its own address and your domains."
        }
        "ContainerServer" => {
            "A virtual server that runs one public container image, at a web address and up to five TCP ports."
        }
        _ => "",
    }
}

/// App names follow Kubernetes names: lower case letters, digits and dashes, at most 40 characters.
fn check_name(name: &str) -> Result<(), Error> {
    check_app(name)
}

fn missing(kind: &Kind, name: &str) -> Error {
    Error::Input(format!(
        "there is no {} named `{name}` in this tenant; list_apps names them",
        kind.kind
    ))
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(name: &str, singular: &str) -> Kind {
        Kind {
            kind: name.into(),
            plural: format!("{singular}s"),
            singular: singular.into(),
            verbs: Vec::new(),
        }
    }

    #[test]
    fn postgres_names_no_password_secret() {
        let connect = connection(&kind("Postgres", "postgres"), "main");
        assert_eq!(connect["host"], "postgres-main-rw");
        assert_eq!(connect["read_only_host"], "postgres-main-ro");
        assert!(connect.get("credentials_secret").is_none());
        let note = connect["note"].as_str().unwrap_or_default();
        assert!(note.contains("Credentials tab"));
    }

    #[test]
    fn redis_names_its_auth_secret() {
        let connect = connection(&kind("Redis", "redis"), "cache");
        assert_eq!(connect["credentials_secret"], "redis-cache-auth");
    }
}
