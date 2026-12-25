//! In-process fakes of Keycloak, the CozyStack apps API and the portal's approvals, served by axum on loopback ports.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::encoding::{AsDer, Pkcs8V1Der};
use aws_lc_rs::rsa::{KeyPair, KeySize};
use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jsonwebtoken::dangerous::insecure_decode_claims;
use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use parking_lot::Mutex;
use remix_core::price::estimate;
use serde_json::{Value, json};
use tokio::net::TcpListener;

/// The client secret the fake realm expects from the server.
pub const CLIENT_SECRET: &str = "test-secret";

/// The person every test signs in as.
pub const GROUPS: [&str; 1] = ["tenant-customers-acme-admin"];

/// The namespace that person's group names.
pub const NAMESPACE: &str = "tenant-customers-acme";

/// The username RemixCloud gave that person.
pub const CUSTOMER: &str = "rc-0b6f3c1e-2d4a-4f8b-9c7e-5a1d3e2f4b6c";

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// A free loopback port and its base address.
async fn bind() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    (listener, format!("http://{address}"))
}

/// Serves `router` in the background.
fn serve(listener: TcpListener, router: Router) {
    tokio::spawn(async move { axum::serve(listener, router).await });
}

/// The keys the fake realm signs with.
struct Keys {
    rsa: EncodingKey,
    ec: EncodingKey,
    set: Value,
}

impl Keys {
    /// Fresh RSA and P-256 keys, and a key set that also lists an
    /// encryption key, as Keycloak's does, which the server must skip.
    fn generate() -> Self {
        let rsa_pair = KeyPair::generate(KeySize::Rsa2048).unwrap();
        let pkcs8: Pkcs8V1Der = rsa_pair.as_der().unwrap();
        let rsa = EncodingKey::from_rsa_der(extract_key(pkcs8.as_ref()));
        let ec_pair = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_FIXED_SIGNING).unwrap();
        let ec = EncodingKey::from_ec_der(ec_pair.to_pkcs8v1().unwrap().as_ref());
        let mut rsa_jwk = Jwk::from_encoding_key(&rsa, Algorithm::RS256).unwrap();
        rsa_jwk.common.key_id = Some("rsa-1".into());
        let mut ec_jwk = Jwk::from_encoding_key(&ec, Algorithm::ES256).unwrap();
        ec_jwk.common.key_id = Some("ec-1".into());
        let mut set = serde_json::to_value(JwkSet {
            keys: vec![rsa_jwk, ec_jwk],
        })
        .unwrap();
        set["keys"].as_array_mut().unwrap().push(json!({
            "kid": "enc-1", "kty": "RSA", "alg": "RSA-OAEP", "use": "enc", "n": "AQAB", "e": "AQAB"
        }));
        Self { rsa, ec, set }
    }
}

/// The PKCS#1 key inside a PKCS#8 RSA key: the content of its OCTET STRING.
fn extract_key(pkcs8: &[u8]) -> &[u8] {
    fn read_length(bytes: &[u8], at: &mut usize) -> usize {
        let first = bytes[*at];
        *at += 1;
        if first < 0x80 {
            return usize::from(first);
        }
        let mut length = 0;
        for _ in 0..(first & 0x7f) {
            length = (length << 8) | usize::from(bytes[*at]);
            *at += 1;
        }
        length
    }
    let mut at = 0;
    assert_eq!(pkcs8[at], 0x30);
    at += 1;
    read_length(pkcs8, &mut at);
    for tag in [0x02, 0x30] {
        assert_eq!(pkcs8[at], tag);
        at += 1;
        let length = read_length(pkcs8, &mut at);
        at += length;
    }
    assert_eq!(pkcs8[at], 0x04);
    at += 1;
    let length = read_length(pkcs8, &mut at);
    &pkcs8[at..at + length]
}

/// A fake Keycloak realm: discovery, keys and token exchange.
#[derive(Clone)]
pub struct Realm {
    pub issuer: String,
    keys: Arc<Keys>,
    /// Every token exchange asked of the realm, refused or not.
    pub exchanges: Arc<AtomicUsize>,
    /// Refuses exchanges for the portal, as the realm does before that client exists.
    pub refuse_portal: Arc<AtomicBool>,
    /// Every read of the realm's keys.
    pub key_reads: Arc<AtomicUsize>,
    /// Milliseconds the realm takes to answer with its keys.
    pub key_delay: Arc<AtomicU64>,
    /// Answers 500 instead of the keys.
    pub fail_keys: Arc<AtomicBool>,
}

impl Realm {
    pub async fn start() -> Self {
        let (listener, base) = bind().await;
        let realm = Realm {
            issuer: format!("{base}/realms/test"),
            keys: Arc::new(Keys::generate()),
            exchanges: Arc::new(AtomicUsize::new(0)),
            refuse_portal: Arc::new(AtomicBool::new(true)),
            key_reads: Arc::default(),
            key_delay: Arc::default(),
            fail_keys: Arc::default(),
        };
        let router = Router::new()
            .route(
                "/realms/test/.well-known/openid-configuration",
                get(serve_discovery),
            )
            .route(
                "/realms/test/protocol/openid-connect/certs",
                get(serve_keys),
            )
            .route(
                "/realms/test/protocol/openid-connect/token",
                post(exchange_token),
            )
            .with_state(realm.clone());
        serve(listener, router);
        realm
    }

    /// Signs claims with the realm's RSA key.
    pub fn sign(&self, claims: &Value) -> String {
        self.sign_as("rsa-1", claims)
    }

    /// Signs claims with the realm's RSA key under another key ID.
    pub fn sign_as(&self, id: &str, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(id.into());
        encode(&header, claims, &self.keys.rsa).unwrap()
    }

    /// Signs claims with the realm's P-256 key.
    pub fn sign_ec(&self, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some("ec-1".into());
        encode(&header, claims, &self.keys.ec).unwrap()
    }

    /// The claims of a customer's valid access token for the MCP server.
    pub fn build_claims(&self) -> Value {
        json!({
            "iss": self.issuer,
            "aud": ["remixcloud-mcp", "account"],
            "sub": "person-1",
            "typ": "Bearer",
            "azp": "some-agent",
            "preferred_username": CUSTOMER,
            "email": "person@example.com",
            "groups": GROUPS,
            "realm_access": { "roles": ["remixcloud-customer", "offline_access"] },
            "iat": now(),
            "exp": now() + 300,
        })
    }

    /// A valid access token for the MCP server.
    pub fn issue_token(&self) -> String {
        self.sign(&self.build_claims())
    }
}

async fn serve_discovery(State(realm): State<Realm>) -> Json<Value> {
    let issuer = &realm.issuer;
    Json(json!({
        "issuer": issuer,
        "authorization_endpoint": format!("{issuer}/protocol/openid-connect/auth"),
        "token_endpoint": format!("{issuer}/protocol/openid-connect/token"),
        "jwks_uri": format!("{issuer}/protocol/openid-connect/certs"),
    }))
}

async fn serve_keys(State(realm): State<Realm>) -> Response {
    realm.key_reads.fetch_add(1, Ordering::SeqCst);
    let delay = realm.key_delay.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(delay)).await;
    if realm.fail_keys.load(Ordering::SeqCst) {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    }
    Json(realm.keys.set.clone()).into_response()
}

async fn exchange_token(
    State(realm): State<Realm>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    realm.exchanges.fetch_add(1, Ordering::SeqCst);
    let expected = format!(
        "Basic {}",
        STANDARD.encode(format!("remixcloud-mcp:{CLIENT_SECRET}"))
    );
    let basic = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok());
    if basic != Some(expected.as_str()) {
        return refuse(StatusCode::UNAUTHORIZED, "unauthorized_client");
    }
    let grant = form.get("grant_type").map(String::as_str);
    if grant != Some("urn:ietf:params:oauth:grant-type:token-exchange") {
        return refuse(StatusCode::BAD_REQUEST, "unsupported_grant_type");
    }
    let Some(subject) = form.get("subject_token") else {
        return refuse(StatusCode::BAD_REQUEST, "invalid_request");
    };
    let Ok(claims) = insecure_decode_claims::<Value>(subject) else {
        return refuse(StatusCode::BAD_REQUEST, "invalid_token");
    };
    let audience = form.get("audience").cloned().unwrap_or_default();
    if audience == "remixcloud-api" && realm.refuse_portal.load(Ordering::SeqCst) {
        return refuse(StatusCode::BAD_REQUEST, "invalid_target");
    }
    let issued = json!({
        "iss": realm.issuer,
        "aud": audience,
        "sub": claims["sub"],
        "typ": "Bearer",
        "azp": "remixcloud-mcp",
        "groups": claims["groups"],
        "exp": now() + 300,
    });
    Json(json!({
        "access_token": realm.sign(&issued),
        "token_type": "Bearer",
        "expires_in": 300,
        "issued_token_type": "urn:ietf:params:oauth:token-type:access_token",
    }))
    .into_response()
}

fn refuse(status: StatusCode, error: &str) -> Response {
    (
        status,
        Json(json!({ "error": error, "error_description": "refused by the fake realm" })),
    )
        .into_response()
}

/// A fake apps API with one kind, Postgres, and one app made in the dashboard.
/// Under `/api/` it also fakes the portal's approvals of changes that raise the bill.
#[derive(Clone)]
pub struct Apps {
    pub base: String,
    store: Arc<Mutex<HashMap<String, Value>>>,
    version: Arc<AtomicU64>,
    /// The changes kept for their approval, oldest first.
    changes: Arc<Mutex<Vec<Value>>>,
    /// What happens to the apps the moment an approval is used, once.
    on_use: Arc<Mutex<Option<Act>>>,
}

/// Something a test does to the apps at a set moment.
type Act = Box<dyn FnOnce(&Apps) + Send>;

impl Apps {
    pub async fn start() -> Self {
        let mut store = HashMap::new();
        store.insert(
            "existing".to_string(),
            json!({
                "apiVersion": "apps.cozystack.io/v1alpha1",
                "kind": "Postgres",
                "metadata": { "name": "existing", "namespace": NAMESPACE, "resourceVersion": "5" },
                "spec": { "size": "10Gi", "replicas": 2 },
                "status": { "conditions": [{ "type": "Ready", "status": "True" }] },
            }),
        );
        let (listener, base) = bind().await;
        let apps = Apps {
            base,
            store: Arc::new(Mutex::new(store)),
            version: Arc::new(AtomicU64::new(10)),
            changes: Arc::new(Mutex::new(Vec::new())),
            on_use: Arc::default(),
        };
        let collection = "/apis/apps.cozystack.io/v1alpha1/namespaces/{namespace}/postgreses";
        let router = Router::new()
            .route("/apis/apps.cozystack.io/v1alpha1", get(list_kinds))
            .route(collection, get(list_apps).post(create_app))
            .route(
                &format!("{collection}/{{name}}"),
                get(read_app).put(replace_app),
            )
            .route("/api/openapi.json", get(describe_portal))
            .route("/api/changes", post(ask_change))
            .route("/api/changes/{change}", get(read_change))
            .route("/api/changes/{change}/use", post(use_change))
            .fallback(|| async { refuse_missing("no such path") })
            .with_state(apps.clone());
        serve(listener, router);
        apps
    }

    /// The app stored under `name`, if any.
    pub fn stored(&self, name: &str) -> Option<Value> {
        self.store.lock().get(name).cloned()
    }

    /// Every change kept for its approval, oldest first.
    pub fn changes(&self) -> Vec<Value> {
        self.changes.lock().clone()
    }

    /// Sets where the newest change stands: `approved`, `declined` or `expired` as a person or
    /// the hour decides, or `used` as another apply leaves it.
    pub fn decide(&self, state: &str) {
        self.edit(|change| {
            change["state"] = json!(state);
            change["usable"] = json!(state == "approved");
            if state != "expired" {
                change["decidedBy"] = json!("Ada Lovelace");
            }
        });
    }

    /// Changes the newest change kept for its approval.
    pub fn edit(&self, edit: impl FnOnce(&mut Value)) {
        if let Some(change) = self.changes.lock().last_mut() {
            edit(change);
        }
    }

    /// Stores `object` as the app `name`, with a new resource version.
    pub fn put(&self, name: &str, mut object: Value) {
        let version = self.version.fetch_add(1, Ordering::SeqCst);
        object["metadata"]["resourceVersion"] = json!(version.to_string());
        self.store.lock().insert(name.to_string(), object);
    }

    /// Runs `act` once, the moment an approval is used: between the dry run and the write.
    pub fn on_use(&self, act: impl FnOnce(&Apps) + Send + 'static) {
        *self.on_use.lock() = Some(Box::new(act));
    }

    /// Changes the app stored under `name` and gives it a new resource version, as any write
    /// does. Leaving its settings alone stands for a status update.
    pub fn edit_app(&self, name: &str, edit: impl FnOnce(&mut Value)) {
        let version = self.version.fetch_add(1, Ordering::SeqCst);
        if let Some(app) = self.store.lock().get_mut(name) {
            edit(app);
            app["metadata"]["resourceVersion"] = json!(version.to_string());
        }
    }
}

/// The refusal of any token not issued for the portal.
fn refuse_portal_bearer(headers: &HeaderMap) -> Option<Response> {
    let audience = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .and_then(|token| insecure_decode_claims::<Value>(token).ok())
        .map(|claims| claims["aud"].clone());
    if audience == Some(json!("remixcloud-api")) {
        return None;
    }
    Some(
        (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "invalid_token" })),
        )
            .into_response(),
    )
}

/// The portal's OpenAPI document, listing only the approval routes.
async fn describe_portal() -> Json<Value> {
    Json(json!({
        "openapi": "3.1.0",
        "paths": {
            "/api/changes": { "post": {} },
            "/api/changes/{change}": { "get": {} },
            "/api/changes/{change}/use": { "post": {} },
        },
    }))
}

/// Whether a change raises the bill, as the portal works it out. A new app always does.
fn raises_bill(body: &Value) -> bool {
    let kind = body["kind"].as_str().unwrap_or_default();
    body["before"].is_null()
        || estimate(kind, &body["after"]).raises(&estimate(kind, &body["before"]))
}

async fn ask_change(
    State(apps): State<Apps>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Some(refused) = refuse_portal_bearer(&headers) {
        return refused;
    }
    if body.get("plan").is_some() {
        let refusal = json!({ "error": "invalid_request", "field": "plan" });
        return (StatusCode::BAD_REQUEST, Json(refusal)).into_response();
    }
    if !raises_bill(&body) {
        let refusal =
            json!({ "error": "invalid_request", "field": "after", "rule": "price_not_raised" });
        return (StatusCode::BAD_REQUEST, Json(refusal)).into_response();
    }
    let mut changes = apps.changes.lock();
    let id = format!("7c1d2e3f-4a5b-4c6d-8e9f-{:012x}", changes.len() + 1);
    let change = json!({
        "id": id,
        "tenant": body["tenant"],
        "project": body["project"],
        "kind": body["kind"],
        "name": body["name"],
        "partOf": body["partOf"],
        "before": body["before"],
        "after": body["after"],
        "plan": format!("{:A>43}", changes.len() + 1),
        "state": "pending",
        "usable": false,
        "decidedBy": null,
        "usedAt": null,
        "expiresAt": "2026-12-17T11:00:00.000Z",
        "link": format!("https://app.example.test/orgs/org-1/changes/{id}"),
    });
    changes.push(change.clone());
    (StatusCode::CREATED, Json(change)).into_response()
}

async fn read_change(
    State(apps): State<Apps>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(refused) = refuse_portal_bearer(&headers) {
        return refused;
    }
    let found = apps
        .changes
        .lock()
        .iter()
        .find(|change| change["id"] == json!(id))
        .cloned();
    match found {
        Some(change) => Json(change).into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "not_found" }))).into_response(),
    }
}

/// Marks an approved change used, once, as the API does right before an apply.
async fn use_change(
    State(apps): State<Apps>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    if let Some(refused) = refuse_portal_bearer(&headers) {
        return refused;
    }
    let mut changes = apps.changes.lock();
    let Some(change) = changes.iter_mut().find(|change| change["id"] == json!(id)) else {
        return (StatusCode::NOT_FOUND, Json(json!({ "error": "not_found" }))).into_response();
    };
    let refusal = match (change["state"].as_str(), change["usedAt"].is_null()) {
        (_, false) | (Some("used"), _) => Some("change_used"),
        (Some("approved"), true) if change["usable"] == json!(true) => None,
        (Some("pending"), _) => Some("change_pending"),
        (Some("declined"), _) => Some("change_declined"),
        _ => Some("change_expired"),
    };
    if let Some(code) = refusal {
        return (StatusCode::CONFLICT, Json(json!({ "error": code }))).into_response();
    }
    change["state"] = json!("used");
    change["usable"] = json!(false);
    change["usedAt"] = json!("2026-12-17T10:30:00.000Z");
    let answer = change.clone();
    drop(changes);
    let act = apps.on_use.lock().take();
    if let Some(act) = act {
        act(&apps);
    }
    Json(answer).into_response()
}

/// The refusal of any token not issued for the cluster, so the caller's own token never passes.
fn refuse_bearer(headers: &HeaderMap) -> Option<Response> {
    let token = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    let audience = token
        .and_then(|token| insecure_decode_claims::<Value>(token).ok())
        .map(|claims| claims["aud"].clone());
    if audience == Some(json!("kubernetes")) {
        return None;
    }
    let status = json!({ "kind": "Status", "status": "Failure", "reason": "Unauthorized", "message": "Unauthorized", "code": 401 });
    Some((StatusCode::UNAUTHORIZED, Json(status)).into_response())
}

fn refuse_missing(message: &str) -> Response {
    let status = json!({ "kind": "Status", "status": "Failure", "reason": "NotFound", "message": message, "code": 404 });
    (StatusCode::NOT_FOUND, Json(status)).into_response()
}

async fn list_kinds(headers: HeaderMap) -> Response {
    if let Some(refused) = refuse_bearer(&headers) {
        return refused;
    }
    Json(json!({
        "kind": "APIResourceList",
        "groupVersion": "apps.cozystack.io/v1alpha1",
        "resources": [
            { "name": "postgreses", "singularName": "postgres", "namespaced": true, "kind": "Postgres",
              "verbs": ["create", "delete", "get", "list", "patch", "update", "watch"] },
            { "name": "postgreses/status", "singularName": "", "namespaced": true, "kind": "Postgres", "verbs": ["get"] },
        ],
    }))
    .into_response()
}

async fn list_apps(
    State(apps): State<Apps>,
    headers: HeaderMap,
    Path(namespace): Path<String>,
) -> Response {
    if let Some(refused) = refuse_bearer(&headers) {
        return refused;
    }
    let items: Vec<Value> = apps
        .store
        .lock()
        .values()
        .filter(|item| item["metadata"]["namespace"] == json!(namespace))
        .cloned()
        .collect();
    Json(json!({ "kind": "PostgresList", "items": items })).into_response()
}

async fn read_app(
    State(apps): State<Apps>,
    headers: HeaderMap,
    Path((_, name)): Path<(String, String)>,
) -> Response {
    if let Some(refused) = refuse_bearer(&headers) {
        return refused;
    }
    match apps.stored(&name) {
        Some(item) => Json(item).into_response(),
        None => refuse_missing(&format!("postgreses \"{name}\" not found")),
    }
}

async fn create_app(
    State(apps): State<Apps>,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    Json(object): Json<Value>,
) -> Response {
    if let Some(refused) = refuse_bearer(&headers) {
        return refused;
    }
    let name = object["metadata"]["name"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    if apps.stored(&name).is_some() {
        let status = json!({ "kind": "Status", "status": "Failure", "reason": "AlreadyExists", "message": "exists", "code": 409 });
        return (StatusCode::CONFLICT, Json(status)).into_response();
    }
    write_app(&apps, &query, name, object, StatusCode::CREATED)
}

async fn replace_app(
    State(apps): State<Apps>,
    headers: HeaderMap,
    Path((_, name)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
    Json(object): Json<Value>,
) -> Response {
    if let Some(refused) = refuse_bearer(&headers) {
        return refused;
    }
    let Some(stored) = apps.stored(&name) else {
        return refuse_missing(&format!("postgreses \"{name}\" not found"));
    };
    let sent = &object["metadata"]["resourceVersion"];
    if !sent.is_null() && *sent != stored["metadata"]["resourceVersion"] {
        let status = json!({ "kind": "Status", "status": "Failure", "reason": "Conflict", "message": "the object has been modified", "code": 409 });
        return (StatusCode::CONFLICT, Json(status)).into_response();
    }
    write_app(&apps, &query, name, object, StatusCode::OK)
}

/// Echoes the object with a new resource version, and keeps it unless this is a dry run.
fn write_app(
    apps: &Apps,
    query: &HashMap<String, String>,
    name: String,
    mut object: Value,
    status: StatusCode,
) -> Response {
    let version = apps.version.fetch_add(1, Ordering::SeqCst);
    object["metadata"]["resourceVersion"] = json!(version.to_string());
    if query.get("dryRun").map(String::as_str) != Some("All") {
        apps.store.lock().insert(name, object.clone());
    }
    (status, Json(object)).into_response()
}
