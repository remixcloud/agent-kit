//! In-process fakes of Keycloak and the CozyStack apps API, served by axum on loopback ports.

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
use serde_json::{Value, json};
use tokio::net::TcpListener;

/// The client secret the fake realm expects from the server.
pub const CLIENT_SECRET: &str = "test-secret";

/// The person every test signs in as.
pub const GROUPS: [&str; 1] = ["tenant-customers-acme-admin"];

/// The namespace that person's group names.
pub const NAMESPACE: &str = "tenant-customers-acme";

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

    /// The claims of a valid access token for the MCP server.
    pub fn build_claims(&self) -> Value {
        json!({
            "iss": self.issuer,
            "aud": ["remixcloud-mcp", "account"],
            "sub": "person-1",
            "typ": "Bearer",
            "azp": "some-agent",
            "preferred_username": "rc-person",
            "email": "person@example.com",
            "groups": GROUPS,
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
#[derive(Clone)]
pub struct Apps {
    pub base: String,
    store: Arc<Mutex<HashMap<String, Value>>>,
    version: Arc<AtomicU64>,
}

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
        };
        let collection = "/apis/apps.cozystack.io/v1alpha1/namespaces/{namespace}/postgreses";
        let router = Router::new()
            .route("/apis/apps.cozystack.io/v1alpha1", get(list_kinds))
            .route(collection, get(list_apps).post(create_app))
            .route(
                &format!("{collection}/{{name}}"),
                get(read_app).put(replace_app),
            )
            .fallback(|| async { refuse_missing("no such path") })
            .with_state(apps.clone());
        serve(listener, router);
        apps
    }

    /// The app stored under `name`, if any.
    pub fn stored(&self, name: &str) -> Option<Value> {
        self.store.lock().get(name).cloned()
    }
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
    if apps.stored(&name).is_none() {
        return refuse_missing(&format!("postgreses \"{name}\" not found"));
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
