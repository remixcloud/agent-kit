//! Runs the built `remix` against an in-process fake of the apps API and the portal API.
//!
//! The sign-in comes from `REMIXCLOUD_LOGIN` with an unsigned token that is not stale, so no
//! sign-in server is reached. `REMIXCLOUD_CLUSTER` and `REMIXCLOUD_PORTAL` point at the fake.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::Form;
use axum::Json;
use axum::Router;
use axum::extract::{Path as Route, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use parking_lot::Mutex;
use remix_core::price::estimate;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::process::Command;

const NAMESPACE: &str = "tenant-customers-acme";

/// The username RemixCloud gives the customer every test signs in as.
const CUSTOMER: &str = "rc-0b6f3c1e-2d4a-4f8b-9c7e-5a1d3e2f4b6c";

/// The claims of a customer who is an admin of tenant acme, good until 2100.
fn make_claims() -> Value {
    json!({
        "sub": "person-1",
        "preferred_username": CUSTOMER,
        "email": "person@example.com",
        "groups": ["tenant-customers-acme-admin"],
        "realm_access": {"roles": ["remixcloud-customer", "offline_access"]},
        "exp": 4_102_444_800u64,
    })
}

/// An unsigned access token with these claims.
fn sign_claims(claims: &Value) -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("{header}.{payload}.unsigned")
}

/// An unsigned access token for the customer.
fn make_token() -> String {
    sign_claims(&make_claims())
}

/// The claims of the three kinds of account the kit refuses, by name.
fn make_strangers() -> Vec<(&'static str, Value)> {
    let mut root = make_claims();
    root["preferred_username"] = json!("owner");
    root["groups"] = json!(["tenant-root-admin"]);
    root["realm_access"] = json!({"roles": ["default-roles-cozy"]});
    let mut cluster = make_claims();
    cluster["groups"] = json!(["cozystack-cluster-admin", "tenant-customers-acme-admin"]);
    let mut hand = make_claims();
    hand["preferred_username"] = json!("alice");
    hand["realm_access"] = json!({"roles": ["offline_access"]});
    vec![
        ("root tenant admin", root),
        ("cluster admin", cluster),
        ("hand-made user", hand),
    ]
}

/// The apps the fake holds, by plural and name.
#[derive(Default)]
struct Fake {
    apps: Mutex<BTreeMap<(String, String), Value>>,
    version: Mutex<u64>,
    power: Mutex<Vec<String>>,
    /// The namespaces lists were asked for.
    listed: Mutex<Vec<String>>,
    /// The changes kept for their approval in the panel, oldest first.
    changes: Mutex<Vec<Value>>,
    /// Everything the panel was asked about, oldest first.
    asked: Mutex<Vec<Value>>,
    /// The rule every change breaks from now on, or nothing while the panel goes by the price.
    rule: Mutex<Option<&'static str>>,
}

type Shared = Arc<Fake>;

#[derive(Deserialize)]
struct Write {
    #[serde(rename = "dryRun")]
    dry_run: Option<String>,
}

fn make_object(kind: &str, name: &str, labels: Value, spec: Value, version: u64) -> Value {
    json!({
        "apiVersion": "apps.cozystack.io/v1alpha1",
        "kind": kind,
        "metadata": {"name": name, "namespace": NAMESPACE, "labels": labels, "resourceVersion": version.to_string()},
        "spec": spec,
        "status": {"conditions": [{"type": "Ready", "status": "True", "message": "ready"}]},
    })
}

fn name_kind(plural: &str) -> &'static str {
    match plural {
        "postgreses" => "Postgres",
        "vmdisks" => "VMDisk",
        _ => "VMInstance",
    }
}

fn answer_missing(name: &str) -> Response {
    let body = json!({"kind": "Status", "reason": "NotFound", "message": format!("{name} not found"), "code": 404});
    (StatusCode::NOT_FOUND, Json(body)).into_response()
}

/// The refusal for a call without a token of the tests, or nothing for a signed call.
fn refuse_unsigned(headers: &HeaderMap) -> Option<Response> {
    match headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
    {
        Some(given) if given.starts_with("Bearer ") && given.ends_with(".unsigned") => None,
        _ => Some(
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({"reason": "Unauthorized", "message": "no token"})),
            )
                .into_response(),
        ),
    }
}

async fn serve_discovery(headers: HeaderMap) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    Json(json!({
        "kind": "APIResourceList",
        "groupVersion": "apps.cozystack.io/v1alpha1",
        "resources": [
            {"name": "postgreses", "singularName": "postgres", "kind": "Postgres", "namespaced": true, "verbs": ["create", "delete", "get", "list", "update", "watch"]},
            {"name": "vmdisks", "singularName": "vmdisk", "kind": "VMDisk", "namespaced": true, "verbs": ["create", "delete", "get", "list", "update", "watch"]},
            {"name": "vminstances", "singularName": "vminstance", "kind": "VMInstance", "namespaced": true, "verbs": ["create", "delete", "get", "list", "update", "watch"]},
        ],
    }))
    .into_response()
}

async fn list(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Route((namespace, plural)): Route<(String, String)>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    fake.listed.lock().push(namespace);
    let items: Vec<Value> = fake
        .apps
        .lock()
        .iter()
        .filter(|((kind, _), _)| *kind == plural)
        .map(|(_, app)| app.clone())
        .collect();
    Json(json!({"kind": "List", "items": items})).into_response()
}

async fn create(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Route((_, plural)): Route<(String, String)>,
    Query(write): Query<Write>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    let name = body["metadata"]["name"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    store(&fake, &plural, &name, body, write.dry_run.is_some())
}

async fn read(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Route((_, plural, name)): Route<(String, String, String)>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    match fake.apps.lock().get(&(plural, name.clone())) {
        Some(app) => Json(app.clone()).into_response(),
        None => answer_missing(&name),
    }
}

async fn replace(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Route((_, plural, name)): Route<(String, String, String)>,
    Query(write): Query<Write>,
    Json(body): Json<Value>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    if !fake
        .apps
        .lock()
        .contains_key(&(plural.clone(), name.clone()))
    {
        return answer_missing(&name);
    }
    store(&fake, &plural, &name, body, write.dry_run.is_some())
}

async fn delete(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Route((_, plural, name)): Route<(String, String, String)>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    match fake.apps.lock().remove(&(plural, name.clone())) {
        Some(app) => Json(app).into_response(),
        None => answer_missing(&name),
    }
}

/// Answers a write with the object as stored, keeping it unless it is a dry run.
fn store(fake: &Fake, plural: &str, name: &str, body: Value, dry_run: bool) -> Response {
    let mut version = fake.version.lock();
    let next = if dry_run { *version } else { *version + 1 };
    let labels = body["metadata"]["labels"].clone();
    let stored = make_object(name_kind(plural), name, labels, body["spec"].clone(), next);
    if !dry_run {
        *version = next;
        fake.apps
            .lock()
            .insert((plural.to_string(), name.to_string()), stored.clone());
    }
    Json(stored).into_response()
}

async fn power(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Route((_, machine, verb)): Route<(String, String, String)>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    fake.power.lock().push(format!("{verb} {machine}"));
    StatusCode::ACCEPTED.into_response()
}

async fn serve_organizations() -> Json<Value> {
    Json(json!({"organizations": [{"id": "org-1", "name": "Acme"}]}))
}

/// The portal's OpenAPI document, listing only the approval routes.
async fn serve_openapi() -> Json<Value> {
    Json(json!({"paths": {
        "/api/changes": {"post": {}},
        "/api/changes/{change}": {"get": {}},
        "/api/changes/{change}/use": {"post": {}},
        "/api/orgs/{id}/projects": {"get": {}, "post": {}},
        "/api/orgs/{id}/github": {"get": {}},
        "/api/orgs/{id}/projects/{project}/github": {"get": {}},
    }}))
}

/// A project as the portal gives it.
fn make_project(name: &str, main: bool, cpu: u64) -> Value {
    let address = if main {
        "acme.example.net".into()
    } else {
        format!("{name}.acme.example.net")
    };
    json!({
        "id": name, "name": name, "main": main, "address": address, "access": "admin",
        "phase": if main { "ready" } else { "pending" },
        "limits": { "cpu": cpu, "memoryGib": 8, "storageGib": 25, "cluster": false, "website": false },
    })
}

fn make_room(cpu: u64) -> Value {
    json!({ "refusal": null, "most": { "plain": { "cpu": cpu, "memoryGib": 20, "storageGib": 70 }, "cluster": null } })
}

/// The groups in the token a call carries.
fn read_groups(headers: &HeaderMap) -> Vec<String> {
    let token = headers["authorization"].to_str().unwrap();
    let payload = URL_SAFE_NO_PAD
        .decode(token.split('.').nth(1).unwrap())
        .unwrap();
    let claims: Value = serde_json::from_slice(&payload).unwrap();
    serde_json::from_value(claims["groups"].clone()).unwrap()
}

/// Every project for someone who holds the organization, and otherwise the ones their groups name, as the
/// portal answers a member on chosen projects.
async fn serve_projects(headers: HeaderMap) -> Json<Value> {
    let groups = read_groups(&headers);
    if groups
        .iter()
        .any(|group| group == "tenant-customers-acme-admin")
    {
        let projects = [
            make_project("acme", true, 16),
            make_project("staging", false, 4),
        ];
        return Json(json!({ "projects": projects, "room": make_room(12) }));
    }
    let mut names: Vec<&str> = groups
        .iter()
        .filter_map(|group| group.split('-').nth(3))
        .collect();
    names.sort_unstable();
    let projects: Vec<Value> = names
        .into_iter()
        .map(|name| make_project(name, false, 4))
        .collect();
    Json(json!({ "projects": projects, "room": null }))
}

/// The repo a project deploys from: one repo, with a folder for each project.
async fn serve_repo(Route(parts): Route<Vec<String>>) -> Json<Value> {
    let folder = match parts.get(1) {
        Some(project) => format!("deploy-{project}"),
        None => "deploy".into(),
    };
    Json(json!({ "connection": { "repo": "acme/site", "branch": "main", "folder": folder } }))
}

/// Makes a project of the size asked, up to 12 vCPU, as the portal does.
async fn create_project(Json(body): Json<Value>) -> Response {
    let cpu = body["cpu"].as_u64().unwrap_or(4);
    if cpu > 12 {
        let left = json!({ "cpu": 12, "memoryGib": 20, "storageGib": 70 });
        let refusal = json!({ "error": "above_room", "left": left, "requestId": "r" });
        return (StatusCode::CONFLICT, Json(refusal)).into_response();
    }
    let project = make_project(body["name"].as_str().unwrap_or_default(), false, cpu);
    let made = json!({ "project": project, "room": make_room(12 - cpu), "webImageGib": 8 });
    (StatusCode::CREATED, Json(made)).into_response()
}

async fn ask_change(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    if body.get("plan").is_some() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_request"})),
        )
            .into_response();
    }
    fake.asked.lock().push(body.clone());
    let kind = body["kind"].as_str().unwrap_or_default();
    let raises = body["before"].is_null()
        || estimate(kind, &body["after"]).raises(&estimate(kind, &body["before"]));
    let broken = (*fake.rule.lock()).or((!raises).then_some("price_not_raised"));
    if let Some(rule) = broken.filter(|rule| *rule != "none") {
        let refusal = json!({"error": "invalid_request", "field": "after", "rule": rule});
        return (StatusCode::BAD_REQUEST, Json(refusal)).into_response();
    }
    let mut changes = fake.changes.lock();
    let id = format!("7c1d2e3f-4a5b-4c6d-8e9f-{:012x}", changes.len() + 1);
    let change = json!({
        "id": id, "kind": body["kind"], "name": body["name"],
        "plan": format!("{:A>43}", changes.len() + 1),
        "state": "pending", "usable": false, "decidedBy": null,
        "expiresAt": "2026-12-17T11:00:00.000Z",
        "link": format!("https://app.invalid/orgs/org-1/changes/{id}"),
    });
    changes.push(change.clone());
    (StatusCode::CREATED, Json(change)).into_response()
}

async fn read_change(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Route(id): Route<String>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    let changes = fake.changes.lock();
    match changes.iter().find(|change| change["id"] == json!(id)) {
        Some(change) => Json(change.clone()).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({"error": "not_found"}))).into_response(),
    }
}

/// Marks an approved change used, once, as the API does right before an apply.
async fn use_change(
    State(fake): State<Shared>,
    headers: HeaderMap,
    Route(id): Route<String>,
) -> Response {
    if let Some(refused) = refuse_unsigned(&headers) {
        return refused;
    }
    let mut changes = fake.changes.lock();
    let Some(change) = changes.iter_mut().find(|change| change["id"] == json!(id)) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "not_found"}))).into_response();
    };
    if change["state"] != json!("approved") {
        return (StatusCode::CONFLICT, Json(json!({"error": "change_used"}))).into_response();
    }
    change["state"] = json!("used");
    change["usable"] = json!(false);
    Json(change.clone()).into_response()
}

/// Approves the newest change kept for its approval, as an owner would in the panel.
fn approve(fake: &Fake) {
    if let Some(change) = fake.changes.lock().last_mut() {
        change["state"] = json!("approved");
        change["usable"] = json!(true);
    }
}

/// Starts the fake with a Postgres made in the dashboard and a server, which the repo applied when `repo` is true.
async fn start(repo: bool) -> (String, Shared) {
    let fake = Shared::default();
    let labels = if repo {
        json!({"remixcloud.com/source": "repo"})
    } else {
        json!({})
    };
    {
        let mut apps = fake.apps.lock();
        apps.insert(
            ("postgreses".into(), "main".into()),
            make_object(
                "Postgres",
                "main",
                json!({}),
                json!({"replicas": 2, "size": "10Gi"}),
                1,
            ),
        );
        apps.insert(
            ("vminstances".into(), "web".into()),
            make_object(
                "VMInstance",
                "web",
                labels,
                json!({"instanceType": "u1.medium"}),
                1,
            ),
        );
        *fake.version.lock() = 1;
    }
    let collection = "/apis/apps.cozystack.io/v1alpha1/namespaces/{namespace}/{plural}";
    let app = Router::new()
        .route("/apis/apps.cozystack.io/v1alpha1", get(serve_discovery))
        .route(collection, get(list).post(create))
        .route(&format!("{collection}/{{name}}"), get(read).put(replace).delete(delete))
        .route(
            "/apis/subresources.kubevirt.io/v1/namespaces/{namespace}/virtualmachines/{machine}/{verb}",
            put(power),
        )
        .route("/api/orgs", get(serve_organizations))
        .route("/api/openapi.json", get(serve_openapi))
        .route(
            "/api/orgs/{id}/projects",
            get(serve_projects).post(create_project),
        )
        .route("/api/orgs/{id}/github", get(serve_repo))
        .route("/api/orgs/{id}/projects/{project}/github", get(serve_repo))
        .route("/api/changes", post(ask_change))
        .route("/api/changes/{change}", get(read_change))
        .route("/api/changes/{change}/use", post(use_change))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (format!("http://{address}"), fake)
}

/// The sign-in a CI secret would hold, with a fresh unsigned access token.
fn make_login() -> String {
    make_login_with(&make_token())
}

/// The sign-in a CI secret would hold, with this access token.
fn make_login_with(token: &str) -> String {
    json!({
        "issuer": "http://127.0.0.1:9/realms/example",
        "client": "remixcloud-cli",
        "refresh_token": "never-used",
        "cluster": "https://api.invalid:6443",
        "portal": "https://app.invalid/api",
        "panel": "https://app.invalid",
        "access": {"token": token, "expires_at": 4_102_444_800u64},
    })
    .to_string()
}

/// Runs `remix` against the fake in `folder`, signed in through the environment.
async fn run_signed(base: &str, folder: &Path, words: &[&str]) -> Output {
    run_remix(folder, words, Some(base)).await
}

async fn run_remix(folder: &Path, words: &[&str], base: Option<&str>) -> Output {
    run_remix_as(folder, words, base, &make_login()).await
}

/// Runs `remix` with `login` as its sign-in when `base` names the fake.
async fn run_remix_as(folder: &Path, words: &[&str], base: Option<&str>, login: &str) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_remix"));
    command
        .args(words)
        .current_dir(folder)
        .env("REMIXCLOUD_CONFIG_DIR", folder.join(".config"))
        .env("NO_COLOR", "1")
        .env_remove("REMIXCLOUD_TOKEN")
        .env_remove("REMIXCLOUD_LOGIN")
        .env_remove("REMIXCLOUD_CLUSTER")
        .env_remove("REMIXCLOUD_PORTAL");
    if let Some(base) = base {
        command
            .env("REMIXCLOUD_LOGIN", login)
            .env("REMIXCLOUD_CLUSTER", base)
            .env("REMIXCLOUD_PORTAL", format!("{base}/api"));
    }
    command.output().await.unwrap()
}

fn parse_json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "not JSON ({error}): {}\nstderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn exit_code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

#[tokio::test(flavor = "multi_thread")]
async fn apps_lists_the_fakes_apps_as_json() {
    let (base, _) = start(true).await;
    let folder = tempfile::tempdir().unwrap();
    let output = run_signed(&base, folder.path(), &["apps", "--json"]).await;
    assert_eq!(
        exit_code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let answer = parse_json(&output);
    assert_eq!(answer["tenant"], "acme");
    let names: Vec<&str> = answer["apps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|app| app["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["main", "web"]);
    assert_eq!(answer["apps"][1]["source"], "repo");
}

/// Some GB of a disk come free with the memory of its server once the price list says so, so the price of
/// the disk by itself needs the server beside it. By every list both answers are the same.
#[tokio::test(flavor = "multi_thread")]
async fn a_disk_costs_the_same_by_itself_and_in_the_list() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    for (plural, name, spec) in [
        ("vmdisks", "saves", json!({"storage": "15Gi"})),
        ("vmdisks", "worlds", json!({"storage": "15Gi"})),
        (
            "vminstances",
            "games",
            json!({"instanceType": "u1.medium", "disks": [{"name": "worlds"}, {"name": "saves"}]}),
        ),
    ] {
        let app = make_object(name_kind(plural), name, json!({}), spec, 1);
        fake.apps.lock().insert((plural.into(), name.into()), app);
    }

    let listed = parse_json(&run_signed(&base, folder.path(), &["apps", "--json"]).await);
    let apps = listed["apps"].as_array().unwrap();
    let price_of = |name: &str| {
        let app = apps.iter().find(|app| app["name"] == name).unwrap();
        app["estimated_eur_month"].as_f64().unwrap()
    };
    let total: f64 = apps
        .iter()
        .map(|app| app["estimated_eur_month"].as_f64().unwrap())
        .sum();
    assert_eq!(listed["estimated_eur_month"], json!(total));
    let limited = remix_core::price::find_list(remix_core::plan::now())
        .included
        .is_some();
    let expected = if limited { (0.0, 6.0) } else { (15.0, 15.0) };
    assert_eq!((price_of("saves"), price_of("worlds")), expected);

    for name in ["saves", "worlds"] {
        let words = ["app", &format!("vmdisk/{name}"), "--json"];
        let alone = parse_json(&run_signed(&base, folder.path(), &words).await);
        assert_eq!(alone["estimated_eur_month"], json!(price_of(name)));
    }
}

/// The price list in force says how much vCPU a size may have for its memory.
#[tokio::test(flavor = "multi_thread")]
async fn a_size_with_too_much_vcpu_is_refused_once_the_list_limits_it() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let sized = |cpu: &str| json!({"resources": {"cpu": cpu, "memory": "4Gi"}});
    for cpu in ["4", "5"] {
        let values = sized(cpu).to_string();
        std::fs::write(folder.path().join("wide.yaml"), values).unwrap();
        for command in ["plan", "write"] {
            let words = [command, "VMInstance/wide", "-f", "wide.yaml"];
            let output = run_signed(&base, folder.path(), &words).await;
            let refused = remix_core::price::check_shape("VMInstance", &sized(cpu), None);
            assert_eq!(
                exit_code(&output) == 0,
                refused.is_none(),
                "{command} {cpu}"
            );
            let said = String::from_utf8_lossy(&output.stderr).to_string();
            assert_eq!(said.contains("here at most 4"), refused.is_some(), "{said}");
        }
        let asked = fake.changes.lock().drain(..).count();
        let refused = remix_core::price::check_shape("VMInstance", &sized(cpu), None);
        assert_eq!(
            asked,
            usize::from(refused.is_none()),
            "nobody is asked to approve it"
        );
        let _ = std::fs::remove_dir_all(folder.path().join("deploy"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_raise_applies_with_its_plan_once_approved_in_the_portal() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    std::fs::write(path.join("main.yaml"), "replicas: 3\nsize: 10Gi\n").unwrap();
    let settings = ["-f", "main.yaml", "--set", "size=20Gi"];

    let planned = run_signed(
        &base,
        path,
        &[&["plan", "Postgres/main"], &settings[..]].concat(),
    )
    .await;
    assert_eq!(
        exit_code(&planned),
        0,
        "{}",
        String::from_utf8_lossy(&planned.stderr)
    );
    let plan = parse_json(&planned);
    assert_eq!(plan["action"], "change");
    assert_eq!(plan["values"]["size"], "20Gi");
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    assert!(plan_id.starts_with("a1."), "{plan_id}");
    assert!(
        plan["approval"]["link"]
            .as_str()
            .unwrap()
            .starts_with("https://app.invalid/orgs/org-1/changes/")
    );
    assert_eq!(
        fake.apps.lock()[&("postgreses".into(), "main".into())]["spec"]["size"],
        "10Gi"
    );

    let waiting = run_signed(
        &base,
        path,
        &[
            &["apply", "postgres/main"],
            &settings[..],
            &["--plan", &plan_id],
        ]
        .concat(),
    )
    .await;
    assert_eq!(
        exit_code(&waiting),
        1,
        "nothing applies before the approval"
    );
    assert_eq!(
        fake.apps.lock()[&("postgreses".into(), "main".into())]["spec"]["size"],
        "10Gi"
    );
    approve(&fake);

    let other = run_signed(
        &base,
        path,
        &[
            "apply",
            "postgres/main",
            "--set",
            "size=30Gi",
            "--plan",
            &plan_id,
        ],
    )
    .await;
    assert_eq!(
        exit_code(&other),
        1,
        "a plan holds for the planned change only"
    );

    let applied = run_signed(
        &base,
        path,
        &[
            &["apply", "postgres/main"],
            &settings[..],
            &["--plan", &plan_id],
        ]
        .concat(),
    )
    .await;
    assert_eq!(
        exit_code(&applied),
        0,
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    assert_eq!(parse_json(&applied)["applied"], true);

    let read = run_signed(&base, path, &["app", "postgres/main", "--json"]).await;
    let app = parse_json(&read);
    assert_eq!(app["values"]["size"], "20Gi");
    assert_eq!(app["values"]["replicas"], 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_smaller_change_applies_with_a_plan_from_the_chat() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    let settings = ["--set", "replicas=1"];
    let planned = run_signed(
        &base,
        path,
        &[&["plan", "postgres/main"], &settings[..]].concat(),
    )
    .await;
    let plan = parse_json(&planned);
    assert!(
        plan["price"]["change_eur_month"].as_f64().unwrap() < 0.0,
        "{plan}"
    );
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    assert!(plan_id.starts_with("p1."), "{plan_id}");
    assert!(fake.changes.lock().is_empty(), "no approval is asked for");
    let applied = run_signed(
        &base,
        path,
        &[
            &["apply", "postgres/main"],
            &settings[..],
            &["--plan", &plan_id],
        ]
        .concat(),
    )
    .await;
    assert_eq!(
        exit_code(&applied),
        0,
        "{}",
        String::from_utf8_lossy(&applied.stderr)
    );
    assert_eq!(
        fake.apps.lock()[&("postgreses".into(), "main".into())]["spec"]["replicas"],
        1
    );
}

/// The panel alone says whether a change raises the bill, by its own price list.
#[tokio::test(flavor = "multi_thread")]
async fn the_panel_decides_which_change_needs_an_approval() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let smaller = ["plan", "postgres/main", "--set", "replicas=1"];
    let plan = async || run_signed(&base, folder.path(), &smaller).await;

    // It keeps a change that looks cheaper here, so the person approves it there.
    *fake.rule.lock() = Some("none");
    let kept = parse_json(&plan().await);
    assert!(
        kept["plan_id"].as_str().unwrap().starts_with("a1."),
        "{kept}"
    );
    assert_eq!(kept["approval"]["needed"], true);

    // It goes by another list than this kit, so the kit has no price to tell.
    *fake.rule.lock() = Some("prices_changed_update_remix");
    let refused = plan().await;
    assert_eq!(exit_code(&refused), 1);
    let said = String::from_utf8_lossy(&refused.stderr).to_string();
    assert!(said.contains("update `remix`"), "{said}");
    let list = &remix_core::price::find_list(remix_core::plan::now()).from;
    assert!(
        fake.asked
            .lock()
            .iter()
            .all(|asked| asked["list"] == json!(list))
    );
}

/// A server's price moves its disks' prices, so the panel gets both, and nothing that may be a secret.
#[tokio::test(flavor = "multi_thread")]
async fn a_change_of_a_server_names_its_disks() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let game = json!({
        "resources": {"cpu": "8", "memory": "16Gi"},
        "disks": [{"name": "worlds"}],
        "cloudInit": "password: hunter2",
    });
    for (plural, name, spec) in [
        ("vminstances", "game", game),
        (
            "vmdisks",
            "worlds",
            json!({"storage": "80Gi", "source": {"http": "hunter2"}}),
        ),
        ("vmdisks", "spare", json!({"storage": "10Gi"})),
    ] {
        let app = make_object(name_kind(plural), name, json!({}), spec, 1);
        fake.apps.lock().insert((plural.into(), name.into()), app);
    }
    std::fs::write(folder.path().join("game.yaml"), "disks: []\n").unwrap();
    let words = ["plan", "vminstance/game", "-f", "game.yaml"];
    let plan = parse_json(&run_signed(&base, folder.path(), &words).await);
    let asked = fake.asked.lock().last().cloned().unwrap();
    assert_eq!(
        asked["beside"],
        json!([{"kind": "VMDisk", "name": "worlds", "settings": {"storage": "80Gi"}}])
    );
    let bundled = remix_core::price::find_list(remix_core::plan::now())
        .included
        .is_some();
    let change = if bundled { 48.0 } else { 0.0 };
    assert_eq!(plan["price"]["change_eur_month"], json!(change), "{plan}");

    let words = ["plan", "vmdisk/worlds", "--set", "storage=90Gi"];
    run_signed(&base, folder.path(), &words).await;
    let asked = fake.asked.lock().last().cloned().unwrap();
    assert_eq!(asked["beside"][0]["name"], "game");
    assert_eq!(
        asked["beside"][0]["settings"]["disks"],
        json!([{"name": "worlds"}])
    );
    assert!(!asked["beside"].to_string().contains("hunter2"), "{asked}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repo_app_is_priced_with_its_file_and_not_applied() {
    let (base, _) = start(true).await;
    let folder = tempfile::tempdir().unwrap();
    let planned = run_signed(
        &base,
        folder.path(),
        &["plan", "vminstance/web", "--set", "instanceType=u1.large"],
    )
    .await;
    assert_eq!(
        exit_code(&planned),
        0,
        "{}",
        String::from_utf8_lossy(&planned.stderr)
    );
    let plan = parse_json(&planned);
    assert_eq!(plan["source"], "repo");
    assert_eq!(plan["file"], "deploy/vminstance-web.yaml");
    assert!(plan.get("plan_id").is_none());
    let applied = run_signed(
        &base,
        folder.path(),
        &[
            "apply",
            "vminstance/web",
            "--set",
            "instanceType=u1.large",
            "--plan",
            "p1.1.x",
        ],
    )
    .await;
    assert_eq!(exit_code(&applied), 1);
    let deleted = run_signed(
        &base,
        folder.path(),
        &["delete", "vminstance/web", "--confirm", "web"],
    )
    .await;
    assert_eq!(exit_code(&deleted), 1);
    let other = run_signed(
        &base,
        folder.path(),
        &["plan", "postgres/main", "--set", "size=20Gi"],
    )
    .await;
    assert!(
        parse_json(&other)["plan_id"].is_string(),
        "other apps keep the direct path"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn apply_without_a_plan_refuses_when_it_cannot_ask() {
    let (base, _) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let output = run_signed(
        &base,
        folder.path(),
        &["apply", "postgres/main", "--set", "size=20Gi"],
    )
    .await;
    assert_eq!(exit_code(&output), 3);
    assert!(String::from_utf8_lossy(&output.stderr).contains("remix plan postgres/main"));
}

#[tokio::test(flavor = "multi_thread")]
async fn delete_needs_the_name_and_restart_reaches_the_server() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    assert_eq!(
        exit_code(&run_signed(&base, path, &["delete", "postgres/main"]).await),
        2
    );
    assert_eq!(
        exit_code(
            &run_signed(
                &base,
                path,
                &["delete", "postgres/main", "--confirm", "other"]
            )
            .await
        ),
        1
    );
    let deleted = run_signed(
        &base,
        path,
        &["delete", "postgres/main", "--confirm", "main"],
    )
    .await;
    assert_eq!(
        exit_code(&deleted),
        0,
        "{}",
        String::from_utf8_lossy(&deleted.stderr)
    );
    assert!(
        fake.apps
            .lock()
            .get(&("postgreses".into(), "main".into()))
            .is_none()
    );
    let restarted = run_signed(&base, path, &["server", "restart", "web"]).await;
    assert_eq!(
        exit_code(&restarted),
        0,
        "{}",
        String::from_utf8_lossy(&restarted.stderr)
    );
    assert_eq!(
        *fake.power.lock(),
        vec!["restart vm-instance-web".to_string()]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn write_puts_the_file_in_the_checkout() {
    let (base, _) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    std::fs::create_dir(path.join(".git")).unwrap();
    let output = run_signed(
        &base,
        path,
        &[
            "write",
            "postgres/cache",
            "--set",
            "size=1Gi",
            "--set",
            "replicas=1",
        ],
    )
    .await;
    assert_eq!(
        exit_code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(parse_json(&output)["written"], true);
    let text = std::fs::read_to_string(path.join("deploy/postgres-cache.yaml")).unwrap();
    assert!(text.contains("remixcloud.com/source: repo"), "{text}");
    assert!(text.contains("size: 1Gi"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoami_and_portal_tools_answer() {
    let (base, _) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let who = run_signed(&base, folder.path(), &["whoami"]).await;
    assert_eq!(
        exit_code(&who),
        0,
        "{}",
        String::from_utf8_lossy(&who.stderr)
    );
    let who = parse_json(&who);
    assert_eq!(who["person"]["username"], CUSTOMER);
    assert_eq!(who["tenants"][0]["role"], "admin");
    let usage = run_signed(&base, folder.path(), &["usage", "--organization", "org-1"]).await;
    assert_eq!(
        exit_code(&usage),
        0,
        "{}",
        String::from_utf8_lossy(&usage.stderr)
    );
    let usage = parse_json(&usage);
    assert_eq!(usage["available"], false);
    assert!(
        usage["panel"]
            .as_str()
            .unwrap()
            .starts_with("https://app.invalid/")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_sign_in_it_says_to_log_in() {
    let folder = tempfile::tempdir().unwrap();
    let output = run_remix(folder.path(), &["whoami"], None).await;
    assert_eq!(exit_code(&output), 1);
    assert!(String::from_utf8_lossy(&output.stderr).contains("run `remix login`"));
    assert!(output.stdout.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn usage_mistakes_exit_with_two() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    assert_eq!(
        exit_code(&run_remix(path, &["app", "postgres"], None).await),
        2
    );
    assert_eq!(
        exit_code(&run_remix(path, &["plan", "postgres/main", "--set", "size"], None).await),
        2
    );
    let (base, _) = start(false).await;
    assert_eq!(
        exit_code(
            &run_signed(
                &base,
                path,
                &["plan", "postgres/main", "-f", "missing.yaml"]
            )
            .await
        ),
        2
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn each_project_has_a_repo_connection_of_its_own() {
    let (base, _fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    let run = async |words: &[&str]| {
        let output = run_signed(&base, path, words).await;
        let failure = String::from_utf8_lossy(&output.stderr).to_string();
        assert_eq!(exit_code(&output), 0, "{words:?}: {failure}");
        parse_json(&output)
    };
    let read = async |words: &[&str]| run(words).await["connection"]["folder"].clone();
    assert_eq!(read(&["deploys"]).await, "deploy");
    assert_eq!(read(&["deploys", "--project", "acme"]).await, "deploy");
    assert_eq!(
        read(&["deploys", "--project", "staging"]).await,
        "deploy-staging"
    );

    let link = async |words: &[&str]| run(words).await["link"].as_str().unwrap().to_string();
    let first = link(&["connect"]).await;
    assert!(first.ends_with("/orgs/org-1/tenant/github"), "{first}");
    let staging = link(&["connect", "--project", "staging"]).await;
    assert!(
        staging.ends_with("/orgs/org-1/projects/staging/github"),
        "{staging}"
    );

    let missing = run_signed(&base, path, &["deploys", "--project", "shop"]).await;
    assert_ne!(exit_code(&missing), 0);
    assert!(String::from_utf8_lossy(&missing.stderr).contains("no project `shop`"));
}

#[tokio::test(flavor = "multi_thread")]
async fn deploys_on_chosen_projects_mean_the_only_one_or_ask() {
    let (base, _fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    let login = |groups: Value| {
        let mut claims = make_claims();
        claims["groups"] = groups;
        make_login_with(&sign_claims(&claims))
    };

    let one = login(json!(["tenant-customers-acme-shop-view"]));
    let deploys = run_remix_as(path, &["deploys"], Some(&base), &one).await;
    assert_eq!(
        parse_json(&deploys)["connection"]["folder"],
        "deploy-shop",
        "{}",
        String::from_utf8_lossy(&deploys.stderr)
    );
    let connect = parse_json(&run_remix_as(path, &["connect"], Some(&base), &one).await);
    let link = connect["link"].as_str().unwrap();
    assert!(link.ends_with("/orgs/org-1/projects/shop/github"), "{link}");

    let two = login(json!([
        "tenant-customers-acme-shop-admin",
        "tenant-customers-acme-blog-view"
    ]));
    for command in ["deploys", "connect"] {
        let unnamed = run_remix_as(path, &[command], Some(&base), &two).await;
        assert_ne!(exit_code(&unnamed), 0);
        let question = String::from_utf8_lossy(&unnamed.stderr).to_string();
        assert!(question.contains("name one as `project`"), "{question}");
        assert!(question.contains("blog, shop"), "{question}");
    }
    let named = run_remix_as(path, &["deploys", "--project", "blog"], Some(&base), &two).await;
    assert_eq!(
        parse_json(&named)["connection"]["folder"],
        "deploy-blog",
        "{}",
        String::from_utf8_lossy(&named.stderr)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn projects_list_and_scope_the_app_tools() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    let projects = run_signed(&base, path, &["projects"]).await;
    assert_eq!(
        exit_code(&projects),
        0,
        "{}",
        String::from_utf8_lossy(&projects.stderr)
    );
    assert_eq!(parse_json(&projects)["projects"][0]["project"], "acme");
    fake.listed.lock().clear();
    let apps = run_signed(
        &base,
        path,
        &["apps", "--kind", "postgres", "--project", "staging"],
    )
    .await;
    assert_eq!(
        exit_code(&apps),
        0,
        "{}",
        String::from_utf8_lossy(&apps.stderr)
    );
    assert_eq!(*fake.listed.lock(), vec![format!("{NAMESPACE}-staging")]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_on_chosen_projects_works_in_those_alone() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path();
    let mut claims = make_claims();
    claims["groups"] = json!([
        "tenant-customers-acme-shop-admin",
        "tenant-customers-acme-blog-view"
    ]);
    let login = make_login_with(&sign_claims(&claims));
    let run = async |words: &[&str]| run_remix_as(path, words, Some(&base), &login).await;

    // With several projects, none of them the first one, a call has to name one.
    let unnamed = run(&["apps", "--kind", "postgres"]).await;
    assert_ne!(exit_code(&unnamed), 0);
    let question = String::from_utf8_lossy(&unnamed.stderr).to_string()
        + &String::from_utf8_lossy(&unnamed.stdout);
    assert!(question.contains("blog, shop"), "{question}");
    assert!(fake.listed.lock().is_empty());

    let named = run(&["apps", "--kind", "postgres", "--project", "blog"]).await;
    let seen = parse_json(&named);
    assert_eq!(
        (&seen["tenant"], &seen["project"]),
        (&json!("acme"), &json!("blog"))
    );
    assert_eq!(*fake.listed.lock(), vec![format!("{NAMESPACE}-blog")]);

    // The first project, and any other one, is out of reach before any call.
    for project in ["acme", "art"] {
        let refused = run(&["apps", "--kind", "postgres", "--project", project]).await;
        assert_ne!(exit_code(&refused), 0, "{project}");
    }
    assert_eq!(fake.listed.lock().len(), 1);

    let plan = |project| {
        [
            "plan",
            "Postgres/db",
            "--project",
            project,
            "--set",
            "size=10Gi",
        ]
    };
    let viewed = run(&plan("blog")).await;
    assert_ne!(exit_code(&viewed), 0);
    assert!(
        String::from_utf8_lossy(&viewed.stderr).contains("look at the apps in blog"),
        "{}",
        String::from_utf8_lossy(&viewed.stderr)
    );
    let managed = run(&plan("shop")).await;
    assert_eq!(
        exit_code(&managed),
        0,
        "{}",
        String::from_utf8_lossy(&managed.stderr)
    );

    let who = parse_json(&run(&["whoami"]).await);
    assert_eq!(
        who["tenants"][0],
        json!({ "tenant": "acme", "project": "blog", "namespace": format!("{NAMESPACE}-blog"), "role": "view" })
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn projects_create_says_the_address_and_what_is_left() {
    let (base, _) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let made = run_signed(&base, folder.path(), &["projects", "create", "staging"]).await;
    assert_eq!(
        exit_code(&made),
        0,
        "{}",
        String::from_utf8_lossy(&made.stderr)
    );
    let made = parse_json(&made);
    assert_eq!(made["address"], "staging.acme.example.net");
    assert_eq!(made["limits"]["cpu"], 4);
    assert_eq!(made["left"]["cpu"], 8);
    assert_eq!(made["largest_web_image_disk_gb"], 8);

    let past = run_signed(
        &base,
        folder.path(),
        &["projects", "create", "staging", "--cpu", "13"],
    )
    .await;
    assert_eq!(exit_code(&past), 1);
    assert!(String::from_utf8_lossy(&past.stderr).contains("the largest that fit are 12 vCPU"));
}

/// A fake sign-in server: its discovery document, and the calls its token and sign-out addresses got.
#[derive(Clone)]
struct Realm {
    base: String,
    /// The issuer the discovery document names.
    issuer: String,
    /// What the sign-out address answers.
    status: StatusCode,
    calls: Arc<AtomicUsize>,
}

impl Realm {
    /// Starts a realm whose document names `issuer`, or itself when `issuer` is missing.
    async fn start(issuer: Option<&str>, status: StatusCode) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let realm = Realm {
            issuer: issuer.unwrap_or(&base).to_string(),
            base,
            status,
            calls: Arc::default(),
        };
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(describe_realm))
            .route("/token", post(count_call))
            .route("/revoke", post(count_call))
            .with_state(realm.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        realm
    }

    /// Keeps a sign-in at this realm in `folder`, with a stale access token, and returns its file.
    fn keep_login(&self, folder: &Path) -> PathBuf {
        let mut login: Value = serde_json::from_str(&make_login()).unwrap();
        login["issuer"] = json!(self.base);
        login["access"]["expires_at"] = json!(0);
        let path = folder.join(".config").join("login.json");
        std::fs::create_dir_all(folder.join(".config")).unwrap();
        std::fs::write(&path, login.to_string()).unwrap();
        path
    }
}

async fn describe_realm(State(realm): State<Realm>) -> Json<Value> {
    let base = &realm.base;
    Json(json!({
        "issuer": realm.issuer,
        "authorization_endpoint": format!("{base}/auth"),
        "token_endpoint": format!("{base}/token"),
        "revocation_endpoint": format!("{base}/revoke"),
        "jwks_uri": format!("{base}/certs"),
    }))
}

async fn count_call(State(realm): State<Realm>) -> StatusCode {
    realm.calls.fetch_add(1, Ordering::SeqCst);
    realm.status
}

#[tokio::test(flavor = "multi_thread")]
async fn logout_ends_the_session_and_forgets_the_sign_in() {
    let folder = tempfile::tempdir().unwrap();
    let realm = Realm::start(None, StatusCode::OK).await;
    let kept = realm.keep_login(folder.path());
    let output = run_remix(folder.path(), &["logout"], None).await;
    assert_eq!(exit_code(&output), 0);
    assert_eq!(
        parse_json(&output),
        json!({"signed_out": true, "revoked": true})
    );
    assert_eq!(realm.calls.load(Ordering::SeqCst), 1);
    assert!(!kept.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn logout_fails_when_the_server_keeps_the_session() {
    let folder = tempfile::tempdir().unwrap();
    let realm = Realm::start(None, StatusCode::INTERNAL_SERVER_ERROR).await;
    let kept = realm.keep_login(folder.path());
    let output = run_remix(folder.path(), &["logout"], None).await;
    assert_eq!(exit_code(&output), 1);
    let answer = parse_json(&output);
    assert_eq!(answer["signed_out"], true);
    assert_eq!(answer["revoked"], false);
    assert_eq!(realm.calls.load(Ordering::SeqCst), 1);
    assert!(!kept.exists(), "the sign-in is forgotten here all the same");
}

#[tokio::test(flavor = "multi_thread")]
async fn no_token_goes_to_a_realm_that_names_another_issuer() {
    let folder = tempfile::tempdir().unwrap();
    let realm = Realm::start(Some("https://elsewhere.example"), StatusCode::OK).await;
    let kept = realm.keep_login(folder.path());
    let refresh = run_remix(folder.path(), &["whoami"], None).await;
    assert_eq!(exit_code(&refresh), 1);
    assert!(String::from_utf8_lossy(&refresh.stderr).contains("calls itself"));
    assert!(kept.exists());
    let logout = run_remix(folder.path(), &["logout"], None).await;
    assert_eq!(exit_code(&logout), 1);
    assert_eq!(parse_json(&logout)["revoked"], false);
    assert_eq!(realm.calls.load(Ordering::SeqCst), 0);
    assert!(!kept.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_customer_sign_in_reaches_the_apps() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    let output = run_signed(&base, folder.path(), &["apps"]).await;
    assert_eq!(
        exit_code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let listed = fake.listed.lock();
    assert!(!listed.is_empty());
    assert!(listed.iter().all(|namespace| namespace == NAMESPACE));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_kept_sign_in_of_any_other_account_is_refused_before_any_call() {
    let (base, fake) = start(false).await;
    let folder = tempfile::tempdir().unwrap();
    for (account, claims) in make_strangers() {
        let login = make_login_with(&sign_claims(&claims));
        for words in [&["apps"][..], &["whoami"][..]] {
            let output = run_remix_as(folder.path(), words, Some(&base), &login).await;
            assert_eq!(exit_code(&output), 1, "{account}");
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                error.contains("can't be used with agents"),
                "{account}: {error}"
            );
            assert!(!error.contains("remixcloud-customer"), "{account}: {error}");
            assert!(output.stdout.is_empty(), "{account}");
        }
    }
    assert!(fake.listed.lock().is_empty(), "no call reached the apps");
}

/// A fake sign-in server for `remix login --device`. It answers the device flow
/// at once with an access token of `claims`, and counts the sign-ins it ended.
/// Like Keycloak for a client that requires PKCE, it refuses a device request
/// without an S256 challenge, and a token request whose verifier does not match.
#[derive(Clone)]
struct Issuer {
    base: String,
    claims: Value,
    challenge: Arc<Mutex<Option<String>>>,
    ended: Arc<AtomicUsize>,
}

impl Issuer {
    async fn start(claims: Value) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let issuer = Issuer {
            base,
            claims,
            challenge: Arc::default(),
            ended: Arc::default(),
        };
        let app = Router::new()
            .route("/remixcloud", get(describe_platform))
            .route("/.well-known/openid-configuration", get(describe_issuer))
            .route("/device", post(start_device))
            .route("/token", post(issue_tokens))
            .route("/revoke", post(end_sign_in))
            .with_state(issuer.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        issuer
    }

    /// Runs `remix login --device`, saving the sign-in to `saved`.
    async fn sign_in(&self, folder: &Path, saved: &Path) -> Output {
        Command::new(env!("CARGO_BIN_EXE_remix"))
            .args(["login", "--device", "--json", "--save-to"])
            .arg(saved)
            .current_dir(folder)
            .env("REMIXCLOUD_CONFIG_DIR", folder.join(".config"))
            .env("REMIXCLOUD_DISCOVERY", format!("{}/remixcloud", self.base))
            .env("NO_COLOR", "1")
            .env_remove("REMIXCLOUD_TOKEN")
            .env_remove("REMIXCLOUD_LOGIN")
            .output()
            .await
            .unwrap()
    }
}

async fn describe_platform(State(issuer): State<Issuer>) -> Json<Value> {
    Json(json!({
        "issuer": issuer.base,
        "cluster": "https://api.invalid:6443",
        "portal": "https://app.invalid/api",
        "panel": "https://app.invalid",
        "client": "remixcloud-cli",
    }))
}

async fn describe_issuer(State(issuer): State<Issuer>) -> Json<Value> {
    let base = &issuer.base;
    Json(json!({
        "issuer": base,
        "authorization_endpoint": format!("{base}/auth"),
        "token_endpoint": format!("{base}/token"),
        "device_authorization_endpoint": format!("{base}/device"),
        "revocation_endpoint": format!("{base}/revoke"),
        "jwks_uri": format!("{base}/certs"),
    }))
}

async fn start_device(
    State(issuer): State<Issuer>,
    Form(form): Form<BTreeMap<String, String>>,
) -> Response {
    if form.get("code_challenge_method").map(String::as_str) != Some("S256") {
        return refuse_grant(
            "invalid_request",
            "Missing parameter: code_challenge_method",
        );
    }
    let Some(challenge) = form.get("code_challenge") else {
        return refuse_grant("invalid_request", "Missing parameter: code_challenge");
    };
    *issuer.challenge.lock() = Some(challenge.clone());
    Json(json!({
        "device_code": "device",
        "user_code": "ABCD-EFGH",
        "verification_uri": format!("{}/verify", issuer.base),
        "interval": 1,
        "expires_in": 60,
    }))
    .into_response()
}

async fn issue_tokens(
    State(issuer): State<Issuer>,
    Form(form): Form<BTreeMap<String, String>>,
) -> Response {
    let proof = form
        .get("code_verifier")
        .map(|verifier| URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())));
    if proof.is_none() || proof != *issuer.challenge.lock() {
        return refuse_grant("invalid_grant", "PKCE verification failed");
    }
    let mut claims = issuer.claims.clone();
    claims["exp"] = json!(4_102_444_800u64);
    Json(json!({
        "access_token": sign_claims(&claims),
        "refresh_token": "lasting",
        "expires_in": 300,
        "token_type": "Bearer",
    }))
    .into_response()
}

/// A refusal in the shape of Keycloak's token endpoint.
fn refuse_grant(error: &str, description: &str) -> Response {
    let body = json!({ "error": error, "error_description": description });
    (StatusCode::BAD_REQUEST, Json(body)).into_response()
}

async fn end_sign_in(State(issuer): State<Issuer>) -> StatusCode {
    issuer.ended.fetch_add(1, Ordering::SeqCst);
    StatusCode::OK
}

#[tokio::test(flavor = "multi_thread")]
async fn login_keeps_a_customer_sign_in() {
    let issuer = Issuer::start(make_claims()).await;
    let folder = tempfile::tempdir().unwrap();
    let saved = folder.path().join("ci-login.json");
    let output = issuer.sign_in(folder.path(), &saved).await;
    assert_eq!(
        exit_code(&output),
        0,
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let answer = parse_json(&output);
    assert_eq!(answer["signed_in"], true);
    assert_eq!(answer["username"], CUSTOMER);
    assert!(saved.exists());
    assert_eq!(issuer.ended.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn login_refuses_any_other_account_and_ends_its_sign_in() {
    for (account, claims) in make_strangers() {
        let issuer = Issuer::start(claims).await;
        let folder = tempfile::tempdir().unwrap();
        let saved = folder.path().join("ci-login.json");
        let output = issuer.sign_in(folder.path(), &saved).await;
        assert_eq!(exit_code(&output), 1, "{account}");
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(
            error.contains("can't be used with agents"),
            "{account}: {error}"
        );
        assert!(!saved.exists(), "{account}: the sign-in is kept nowhere");
        assert!(
            !folder.path().join(".config").join("login.json").exists(),
            "{account}"
        );
        assert_eq!(issuer.ended.load(Ordering::SeqCst), 1, "{account}");
    }
}
