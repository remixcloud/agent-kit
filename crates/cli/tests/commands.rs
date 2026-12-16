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

use axum::Json;
use axum::Router;
use axum::extract::{Path as Route, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::process::Command;

const NAMESPACE: &str = "tenant-acme";

/// An unsigned access token for an admin of tenant acme, good until 2100.
fn make_token() -> String {
    let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"none","typ":"JWT"}"#);
    let claims = json!({
        "sub": "person-1",
        "preferred_username": "rc-acme",
        "email": "person@example.com",
        "groups": ["tenant-acme-admin"],
        "exp": 4_102_444_800u64,
    });
    let payload = URL_SAFE_NO_PAD.encode(claims.to_string());
    format!("{header}.{payload}.unsigned")
}

/// The apps the fake holds, by plural and name.
#[derive(Default)]
struct Fake {
    apps: Mutex<BTreeMap<(String, String), Value>>,
    version: Mutex<u64>,
    power: Mutex<Vec<String>>,
    /// The namespaces lists were asked for.
    listed: Mutex<Vec<String>>,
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
        _ => "VMInstance",
    }
}

fn answer_missing(name: &str) -> Response {
    let body = json!({"kind": "Status", "reason": "NotFound", "message": format!("{name} not found"), "code": 404});
    (StatusCode::NOT_FOUND, Json(body)).into_response()
}

/// The refusal for a call without the person's token, or nothing for a signed call.
fn refuse_unsigned(headers: &HeaderMap) -> Option<Response> {
    let expected = format!("Bearer {}", make_token());
    match headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
    {
        Some(given) if given == expected => None,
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
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (format!("http://{address}"), fake)
}

/// The sign-in a CI secret would hold, with a fresh unsigned access token.
fn make_login() -> String {
    json!({
        "issuer": "http://127.0.0.1:9/realms/example",
        "client": "remixcloud-cli",
        "refresh_token": "never-used",
        "cluster": "https://api.invalid:6443",
        "portal": "https://app.invalid/api",
        "panel": "https://app.invalid",
        "access": {"token": make_token(), "expires_at": 4_102_444_800u64},
    })
    .to_string()
}

/// Runs `remix` against the fake in `folder`, signed in through the environment.
async fn run_signed(base: &str, folder: &Path, words: &[&str]) -> Output {
    run_remix(folder, words, Some(base)).await
}

async fn run_remix(folder: &Path, words: &[&str], base: Option<&str>) -> Output {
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
            .env("REMIXCLOUD_LOGIN", make_login())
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

#[tokio::test(flavor = "multi_thread")]
async fn plan_then_apply_with_the_plan_id() {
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
    assert!(plan_id.starts_with("p1."));
    assert_eq!(
        fake.apps.lock()[&("postgreses".into(), "main".into())]["spec"]["size"],
        "10Gi"
    );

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
    assert_eq!(who["person"]["username"], "rc-acme");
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
