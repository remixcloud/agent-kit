//! The tools that work on apps through the apps API.

use serde_json::{Map, Value, json};

use super::access::{may_change, not_repo};
use super::specs::{
    Apply, Change, Delete, DescribeKind, InTenant, ListApps, OneApp, PowerServer, WriteFile,
};
use super::{Place, Session, parse};
use crate::Error;
use crate::app::{App, Source, build_object, canonical, merge};
use crate::apps::Kind;
use crate::config::{DEPLOY_FOLDER, SOURCE_LABEL};
use crate::names::check_app;
use crate::plan::{self, Change as Planned, PLAN_LIFETIME};
use crate::price::{Estimate, estimate, estimate_app};
use crate::repo;

pub async fn list_kinds(session: &Session, input: Value) -> Result<Value, Error> {
    let args: InTenant = parse(input)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    let tenant = &scope.tenant;
    let apps = session.apps_at(&scope.namespace);
    let kinds: Vec<Value> = apps
        .kinds()
        .await?
        .iter()
        .map(|kind| {
            json!({
                "kind": kind.kind,
                "about": about(&kind.kind),
                "can_create": tenant.role.can_change() && kind.verbs.iter().any(|verb| verb == "create"),
            })
        })
        .collect();
    Ok(json!({ "tenant": tenant.short_name(),
        "project": scope.project, "kinds": kinds }))
}

pub async fn list_projects(session: &Session, input: Value) -> Result<Value, Error> {
    let args: InTenant = parse(input)?;
    let tenant = session.tenant(args.tenant.as_deref())?;
    let apps = session.apps(&tenant);
    let mut projects = vec![json!({
        "project": tenant.short_name(),
        "first": true,
        "ready": true,
    })];
    let children = match apps.find_kind("Tenant").await {
        Ok(kind) => match apps.list(&kind).await {
            Ok(found) => found,
            Err(error) if error.is_forbidden() => Vec::new(),
            Err(error) => return Err(error),
        },
        Err(_) => Vec::new(),
    };
    projects.extend(children.iter().map(|child| {
        json!({ "project": child.name, "first": false, "ready": child.ready(), "message": child.message() })
    }));
    Ok(json!({
        "tenant": tenant.short_name(),
        "projects": projects,
        "next": "Pass a project's name as `project` to the app tools. Leave it out for the first project.",
    }))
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
    let tenant = &scope.tenant;
    let apps = session.apps_at(&scope.namespace);
    let found = match &args.kind {
        Some(kind) => apps.list(&apps.find_kind(kind).await?).await?,
        None => apps.list_all().await?,
    };
    let total: f64 = found
        .iter()
        .map(|app| estimate_app(&app.kind, &app.labels, &app.values).monthly_eur)
        .sum();
    let listed: Vec<Value> = found.iter().map(brief).collect();
    Ok(json!({
        "tenant": tenant.short_name(),
        "project": scope.project,
        "apps": listed,
        "estimated_eur_month": round(total),
        "note": "Estimates at the unit rates for what each app declares. Buckets bill on what they hold. The bill comes from usage.",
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
    let mut answer = brief(&app);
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
    let tenant = &scope.tenant;
    may_change(tenant)?;
    check_name(&args.name)?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let current = apps.get(&kind, &args.name).await?;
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
    let before = current
        .as_ref()
        .map(|app| estimate_app(&kind.kind, &app.labels, &app.values))
        .unwrap_or_default();
    let after = estimate(&kind.kind, &after_values);
    let mut answer = json!({
        "action": if current.is_some() { "change" } else { "create" },
        "kind": kind.kind,
        "name": args.name,
        "tenant": tenant.short_name(),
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
    let plan_id = session.plans.sign(
        &draft.change(&session.person.subject, &scope.namespace),
        plan::now(),
    );
    answer["plan_id"] = json!(plan_id);
    answer["expires_in_minutes"] = json!(PLAN_LIFETIME / 60);
    answer["next"] = json!(
        "Tell the person what this creates or changes and the monthly price change, in plain words, and ask for a yes. Then call apply_app with the same kind, name and values and this plan_id."
    );
    Ok(answer)
}

pub async fn apply_app(session: &Session, input: Value) -> Result<Value, Error> {
    let args: Apply = parse(input)?;
    check_name(&args.name)?;
    let scope = session.scope(args.tenant.as_deref(), args.project.as_deref())?;
    let tenant = &scope.tenant;
    may_change(tenant)?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let current = apps.get(&kind, &args.name).await?;
    if let Some(app) = &current {
        not_repo(app)?;
    }
    let draft = Draft::new(
        &kind,
        &args.name,
        current.as_ref(),
        &args.values,
        &scope.namespace,
    );
    session.plans.verify(
        &args.plan_id,
        &draft.change(&session.person.subject, &scope.namespace),
        plan::now(),
    )?;
    let written = match &current {
        Some(_) => {
            apps.replace(&kind, &args.name, &draft.object, false)
                .await?
        }
        None => apps.create(&kind, &draft.object, false).await?,
    };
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
    let tenant = &scope.tenant;
    may_change(tenant)?;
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
    let tenant = &scope.tenant;
    check_name(&args.name)?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind(&args.kind).await?;
    let values = Value::Object(args.values.clone());
    let current = apps.get(&kind, &args.name).await?;
    let mut warnings = Vec::new();
    let mut checked_values = values.clone();
    if tenant.role.can_change() {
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
    let before = current
        .as_ref()
        .map(|app| estimate_app(&kind.kind, &app.labels, &app.values))
        .unwrap_or_default();
    let after = estimate(&kind.kind, &checked_values);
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
    let tenant = &scope.tenant;
    may_change(tenant)?;
    let apps = session.apps_at(&scope.namespace);
    let kind = apps.find_kind("VMInstance").await?;
    apps.get(&kind, &args.name)
        .await?
        .ok_or_else(|| missing(&kind, &args.name))?;
    apps.power(&args.name, args.action).await?;
    Ok(json!({ "done": true, "server": args.name, "action": args.action }))
}

/// The settings to send for a change, the object that carries them, and what a plan signs.
struct Draft {
    values: Value,
    object: Value,
    canonical: String,
    version: String,
    kind: String,
    name: String,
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
            labels,
            version.as_deref(),
            &values,
        );
        let canonical = canonical(&values);
        Self {
            values,
            object,
            canonical,
            version: version.unwrap_or_default(),
            kind: kind.kind.clone(),
            name: name.to_string(),
        }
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
            version: &self.version,
        }
    }
}

/// An app in a list: kind, name, state, path and estimate.
fn brief(app: &App) -> Value {
    let estimate = estimate_app(&app.kind, &app.labels, &app.values);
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

/// The monthly price before and after a change.
fn price_change(before: &Estimate, after: &Estimate) -> Value {
    json!({
        "before_eur_month": before.monthly_eur,
        "after_eur_month": after.monthly_eur,
        "change_eur_month": round(after.monthly_eur - before.monthly_eur),
        "units_after": after.units,
        "how": after.note,
        "note": "An estimate at the unit rates, excluding VAT. Your tenant's limits still apply.",
    })
}

/// How apps in the tenant reach this one, for the kinds whose names are known.
fn connection(kind: &Kind, name: &str) -> Value {
    let release = format!("{}{name}", kind.release_prefix());
    match kind.kind.as_str() {
        "Postgres" => json!({
            "host": format!("{release}-rw"),
            "read_only_host": format!("{release}-ro"),
            "port": 5432,
            "credentials_secret": format!("{release}-credentials"),
            "note": "Apps in the tenant read the password from this Secret by name. Its value is in the dashboard.",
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
            "Runs a public container image on a server of its own, at a web address and up to five TCP ports."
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
