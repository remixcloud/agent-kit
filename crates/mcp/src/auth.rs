//! Checks each caller's token: the realm's signature, the issuer, the lifetime, the account and the audience.

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use http::header::{AUTHORIZATION, CONTENT_TYPE, WWW_AUTHENTICATE};
use http::{HeaderMap, HeaderValue, StatusCode};
use jsonwebtoken::errors::Error as TokenError;
use jsonwebtoken::jwk::{Jwk, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use parking_lot::RwLock;
use remix_core::Error as CoreError;
use remix_core::identity::{Claims, Customer, REFUSAL, Rejection};
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use tokio::task::JoinError;

use crate::Error;
use crate::config::Config;
use crate::realm::Realm;

/// The scopes an agent asks for to reach this server.
/// No `openid`, which Keycloak refuses when an agent registers itself:
/// this server reads no ID token, only access tokens for its own audience.
pub const SCOPES: [&str; 2] = ["remixcloud-mcp", "offline_access"];

/// The signatures the server accepts. Keycloak signs with RS256 unless the realm says otherwise.
const ALGORITHMS: [Algorithm; 2] = [Algorithm::RS256, Algorithm::ES256];

/// Seconds of clock skew allowed on `exp` and `nbf`.
const LEEWAY: u64 = 60;

/// How long after a read of the keys ends an unknown key ID may read them again.
const REFRESH: Duration = Duration::from_secs(60);

/// How soon a failed read of the keys may be tried again.
const RETRY: Duration = Duration::from_secs(5);

/// A caller whose token passed every check, kept in the request for the tools.
#[derive(Clone)]
pub struct Caller {
    pub customer: Customer,
    pub token: String,
}

impl fmt::Debug for Caller {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Caller")
            .field("subject", &self.customer.claims().sub)
            .finish_non_exhaustive()
    }
}

/// Why a token was refused, or could not be checked.
#[derive(Debug, Error)]
pub enum Refusal {
    #[error("{0}")]
    Invalid(#[from] TokenError),

    #[error("the token is signed with {0:?}, which this server does not accept")]
    Algorithm(Algorithm),

    #[error("the token names no signing key")]
    NoKey,

    #[error("the realm has no key `{0}`")]
    UnknownKey(String),

    #[error("the token is not an access token")]
    NotAccess,

    #[error("the token names no person")]
    NoSubject,

    #[error("the account is not one the kit serves: {0:?}")]
    Account(#[from] Rejection),

    #[error("the token is not for this server")]
    Audience,

    #[error("the token's claims do not parse: {0}")]
    Claims(#[from] serde_json::Error),

    #[error("{0}")]
    Outage(#[from] Arc<Fault>),
}

impl Refusal {
    /// True when the token was not judged because the realm's keys could not be read.
    fn is_outage(&self) -> bool {
        matches!(self, Refusal::Outage(_))
    }
}

/// Why the realm's keys could not be read.
#[derive(Debug, Error)]
pub enum Fault {
    #[error("the realm is out of reach: {0}")]
    Realm(#[from] CoreError),

    #[error("the realm's keys are out of reach: {0}")]
    Keys(#[from] reqwest::Error),

    #[error("the realm lists no signing key this server can use")]
    Empty,

    #[error("the read of the realm's keys stopped early: {0}")]
    Stopped(#[from] JoinError),
}

/// One read of the realm's keys, shared by every caller that waits for it.
type Read = Shared<BoxFuture<'static, Result<(), Arc<Fault>>>>;

/// The realm's signing keys by key ID, and the state of reading them.
#[derive(Default)]
struct Keys {
    known: HashMap<String, DecodingKey>,
    /// Why the last read failed, when it did.
    fault: Option<Arc<Fault>>,
    /// When the next read may start.
    next: Option<Instant>,
    /// The read that runs now.
    read: Option<Read>,
}

/// Checks tokens against the realm's keys, read on demand and cached.
pub struct Verifier {
    realm: Arc<Realm>,
    audience: String,
    keys: Arc<RwLock<Keys>>,
}

impl Verifier {
    /// A verifier for tokens from `realm` that carry `audience`.
    pub fn new(realm: Arc<Realm>, audience: String) -> Self {
        Self {
            realm,
            audience,
            keys: Arc::default(),
        }
    }

    /// Starts reading the keys in the background, so the first callers find them.
    pub fn warm(&self) {
        drop(self.join_read());
    }

    /// The customer behind a token that passes every check. The account is checked
    /// before the audience, so a realm's token for an account the kit refuses gets
    /// that refusal, even when the realm left out this server's audience for it.
    pub async fn verify(&self, token: &str) -> Result<Customer, Refusal> {
        let header = decode_header(token)?;
        if !ALGORITHMS.contains(&header.alg) {
            return Err(Refusal::Algorithm(header.alg));
        }
        let id = header.kid.ok_or(Refusal::NoKey)?;
        let key = self.find_key(&id).await?;
        let data = decode::<Value>(token, &key, &self.build_validation(header.alg))?;
        let kind = data.claims.get("typ").and_then(Value::as_str);
        if kind != Some("Bearer") {
            return Err(Refusal::NotAccess);
        }
        let addressed = holds_audience(&data.claims, &self.audience);
        let claims: Claims = serde_json::from_value(data.claims)?;
        if claims.sub.is_empty() {
            return Err(Refusal::NoSubject);
        }
        let customer = Customer::check(claims)?;
        if !addressed {
            return Err(Refusal::Audience);
        }
        Ok(customer)
    }

    /// The key with this ID. An unknown ID waits for the running read of the keys,
    /// or starts one when enough time passed. It is refused only when the last read
    /// worked and did not list it. While the last read failed, it is an outage.
    async fn find_key(&self, id: &str) -> Result<DecodingKey, Refusal> {
        if let Some(key) = self.keys.read().known.get(id) {
            return Ok(key.clone());
        }
        if let Some(read) = self.join_read() {
            read.await?;
        }
        let keys = self.keys.read();
        match (keys.known.get(id), &keys.fault) {
            (Some(key), _) => Ok(key.clone()),
            (None, Some(fault)) => Err(fault.clone().into()),
            (None, None) => Err(Refusal::UnknownKey(id.to_string())),
        }
    }

    /// The read of the keys that runs now, started here when none runs and one is due.
    fn join_read(&self) -> Option<Read> {
        let mut keys = self.keys.write();
        if let Some(read) = &keys.read {
            return Some(read.clone());
        }
        if keys.next.is_some_and(|next| Instant::now() < next) {
            return None;
        }
        let read = start_read(self.realm.clone(), self.keys.clone());
        keys.read = Some(read.clone());
        Some(read)
    }

    /// What a token must satisfy besides its signature. `verify` checks the audience itself.
    fn build_validation(&self, algorithm: Algorithm) -> Validation {
        let mut validation = Validation::new(algorithm);
        validation.set_issuer(&[self.realm.issuer()]);
        validation.validate_aud = false;
        validation.set_required_spec_claims(&["exp", "iss"]);
        validation.leeway = LEEWAY;
        validation.validate_nbf = true;
        validation
    }
}

/// True when the token's `aud`, one value or a list, names `audience`.
fn holds_audience(claims: &Value, audience: &str) -> bool {
    match claims.get("aud") {
        Some(Value::String(one)) => one == audience,
        Some(Value::Array(many)) => many.iter().any(|item| item.as_str() == Some(audience)),
        _ => false,
    }
}

/// Reads the keys in a task of its own, so a caller that goes away never stops the read.
fn start_read(realm: Arc<Realm>, keys: Arc<RwLock<Keys>>) -> Read {
    let task = tokio::spawn(async move {
        let outcome = tokio::spawn(read_keys(realm))
            .await
            .unwrap_or_else(|stopped| Err(stopped.into()));
        settle(&keys, outcome)
    });
    async move {
        task.await
            .unwrap_or_else(|stopped| Err(Arc::new(stopped.into())))
    }
    .boxed()
    .shared()
}

/// Records a finished read: the new keys or the fault, and when the next read may start.
/// A failed read keeps the keys already known.
fn settle(
    keys: &RwLock<Keys>,
    outcome: Result<HashMap<String, DecodingKey>, Fault>,
) -> Result<(), Arc<Fault>> {
    let mut keys = keys.write();
    keys.read = None;
    match outcome {
        Ok(known) => {
            keys.known = known;
            keys.fault = None;
            keys.next = Some(Instant::now() + REFRESH);
            Ok(())
        }
        Err(fault) => {
            tracing::warn!(reason = %fault, "cannot read the realm's keys");
            let fault = Arc::new(fault);
            keys.fault = Some(fault.clone());
            keys.next = Some(Instant::now() + RETRY);
            Err(fault)
        }
    }
}

/// Reads the realm's signing keys, skipping encryption keys and any this server cannot use.
async fn read_keys(realm: Arc<Realm>) -> Result<HashMap<String, DecodingKey>, Fault> {
    #[derive(Deserialize)]
    struct KeySet {
        keys: Vec<Value>,
    }
    let provider = realm.provider().await?;
    let set: KeySet = realm
        .http()
        .get(&provider.jwks_uri)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let known: HashMap<String, DecodingKey> = set.keys.into_iter().filter_map(parse_key).collect();
    if known.is_empty() {
        return Err(Fault::Empty);
    }
    Ok(known)
}

/// One signing key from the realm's key set, with its ID.
fn parse_key(value: Value) -> Option<(String, DecodingKey)> {
    let jwk: Jwk = serde_json::from_value(value).ok()?;
    if jwk.common.public_key_use == Some(PublicKeyUse::Encryption) {
        return None;
    }
    let id = jwk.common.key_id.clone()?;
    let key = DecodingKey::from_jwk(&jwk).ok()?;
    Some((id, key))
}

/// What the `/mcp` route needs to admit a caller: the verifier and the two challenges.
pub struct Gate {
    verifier: Verifier,
    missing: HeaderValue,
    invalid: HeaderValue,
}

impl Gate {
    /// A gate whose challenges point agents at this server's metadata.
    pub fn new(verifier: Verifier, config: &Config) -> Result<Self, Error> {
        let challenge = format!(
            "Bearer resource_metadata=\"{}\", scope=\"{}\"",
            config.metadata(),
            SCOPES.join(" ")
        );
        Ok(Self {
            verifier,
            missing: HeaderValue::from_str(&challenge)?,
            invalid: HeaderValue::from_str(&format!("{challenge}, error=\"invalid_token\""))?,
        })
    }

    /// Starts reading the realm's keys in the background.
    pub fn warm(&self) {
        self.verifier.warm();
    }
}

/// Admits a request with a customer's valid bearer token and records its caller.
/// Answers 401 to a missing or refused token, 403 with the refusal in plain words
/// to any account but a customer's, and 503 while the realm's keys cannot be read.
///
/// The `Authorization` header is dropped once checked, so the token lives only in the `Caller`.
pub async fn authenticate(
    State(gate): State<Arc<Gate>>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(token) = read_bearer(request.headers()) else {
        return refuse(&gate.missing);
    };
    match gate.verifier.verify(&token).await {
        Ok(customer) => {
            request.headers_mut().remove(AUTHORIZATION);
            request.extensions_mut().insert(Caller { customer, token });
            next.run(request).await
        }
        Err(refusal) if refusal.is_outage() => {
            tracing::warn!(reason = %refusal, "cannot check a token");
            StatusCode::SERVICE_UNAVAILABLE.into_response()
        }
        Err(Refusal::Account(rejection)) => {
            tracing::info!(reason = ?rejection, "account refused");
            forbid()
        }
        Err(refusal) => {
            tracing::info!(reason = %refusal, "token refused");
            refuse(&gate.invalid)
        }
    }
}

/// The token of a `Bearer` authorization header.
fn read_bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    let token = token.trim();
    (scheme.eq_ignore_ascii_case("bearer") && !token.is_empty()).then(|| token.to_string())
}

/// A 403 that tells the person, through the agent, that this account can't be used.
/// It carries no challenge, so the agent does not sign in again with the same account.
fn forbid() -> Response {
    (
        StatusCode::FORBIDDEN,
        [(CONTENT_TYPE, "text/plain; charset=utf-8")],
        REFUSAL,
    )
        .into_response()
}

/// A 401 that tells the agent where to sign in.
fn refuse(challenge: &HeaderValue) -> Response {
    (
        StatusCode::UNAUTHORIZED,
        [(WWW_AUTHENTICATE, challenge.clone())],
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::routing::get;
    use axum::{Json, Router};
    use futures::future::join_all;
    use parking_lot::Mutex;
    use remix_core::identity::{CUSTOMER_ROLE, RealmAccess};
    use serde_json::json;
    use tokio::net::TcpListener;
    use tokio::time::{sleep, timeout};

    use super::*;

    /// A realm that serves a key set the test can change, slowly, and counts its reads.
    #[derive(Clone)]
    struct Fake {
        issuer: String,
        ids: Arc<Mutex<Vec<&'static str>>>,
        reads: Arc<AtomicUsize>,
    }

    impl Fake {
        async fn start(ids: &[&'static str]) -> (Self, Verifier) {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let fake = Fake {
                issuer: format!("http://{}", listener.local_addr().unwrap()),
                ids: Arc::new(Mutex::new(ids.to_vec())),
                reads: Arc::default(),
            };
            let router = Router::new()
                .route("/.well-known/openid-configuration", get(describe))
                .route("/certs", get(list_keys))
                .with_state(fake.clone());
            tokio::spawn(async move { axum::serve(listener, router).await });
            let realm = Realm::new(reqwest::Client::new(), fake.issuer.clone());
            let verifier = Verifier::new(Arc::new(realm), "audience".into());
            (fake, verifier)
        }
    }

    async fn describe(State(fake): State<Fake>) -> Json<Value> {
        let issuer = &fake.issuer;
        Json(json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/auth"),
            "token_endpoint": format!("{issuer}/token"),
            "jwks_uri": format!("{issuer}/certs"),
        }))
    }

    async fn list_keys(State(fake): State<Fake>) -> Json<Value> {
        fake.reads.fetch_add(1, Ordering::SeqCst);
        sleep(Duration::from_millis(150)).await;
        let keys: Vec<Value> = fake
            .ids
            .lock()
            .iter()
            .map(|id| json!({ "kid": id, "kty": "RSA", "alg": "RS256", "use": "sig", "n": "AQAB", "e": "AQAB" }))
            .collect();
        Json(json!({ "keys": keys }))
    }

    #[tokio::test]
    async fn waiters_share_one_read_of_the_keys() {
        let (fake, verifier) = Fake::start(&["first"]).await;
        let found = join_all((0..5).map(|_| verifier.find_key("first"))).await;
        assert!(found.iter().all(Result::is_ok));
        assert!(matches!(
            verifier.find_key("other").await,
            Err(Refusal::UnknownKey(_))
        ));
        assert_eq!(fake.reads.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_waiter_that_leaves_does_not_stop_the_read() {
        let (fake, verifier) = Fake::start(&["first"]).await;
        let gone = timeout(Duration::from_millis(20), verifier.find_key("bogus")).await;
        assert!(gone.is_err());
        assert!(verifier.find_key("first").await.is_ok());
        assert_eq!(fake.reads.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn warming_reads_the_keys_before_the_first_caller() {
        let (fake, verifier) = Fake::start(&["first"]).await;
        verifier.warm();
        sleep(Duration::from_millis(400)).await;
        assert!(verifier.keys.read().known.contains_key("first"));
        assert!(verifier.find_key("first").await.is_ok());
        assert_eq!(fake.reads.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_empty_key_set_keeps_the_old_keys() {
        let (fake, verifier) = Fake::start(&["first"]).await;
        assert!(verifier.find_key("first").await.is_ok());
        fake.ids.lock().clear();
        verifier.keys.write().next = None;
        let refusal = verifier.find_key("second").await.err().unwrap();
        assert!(refusal.is_outage(), "{refusal}");
        assert!(verifier.find_key("first").await.is_ok());
        assert!(verifier.find_key("second").await.err().unwrap().is_outage());
        assert_eq!(fake.reads.load(Ordering::SeqCst), 2);

        *fake.ids.lock() = vec!["second"];
        verifier.keys.write().next = None;
        assert!(verifier.find_key("second").await.is_ok());
        assert!(matches!(
            verifier.find_key("first").await,
            Err(Refusal::UnknownKey(_))
        ));
    }

    #[test]
    fn reads_only_bearer_tokens() {
        let mut headers = HeaderMap::new();
        assert_eq!(read_bearer(&headers), None);
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Basic abc"));
        assert_eq!(read_bearer(&headers), None);
        headers.insert(AUTHORIZATION, HeaderValue::from_static("Bearer "));
        assert_eq!(read_bearer(&headers), None);
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_static("bearer abc.def.ghi"),
        );
        assert_eq!(read_bearer(&headers).as_deref(), Some("abc.def.ghi"));
    }

    #[test]
    fn a_caller_never_prints_its_token() {
        let claims = Claims {
            sub: "person".into(),
            preferred_username: "rc-0b6f3c1e-2d4a-4f8b-9c7e-5a1d3e2f4b6c".into(),
            realm_access: RealmAccess {
                roles: vec![CUSTOMER_ROLE.into(), "offline_access".into()],
            },
            ..Claims::default()
        };
        let caller = Caller {
            customer: Customer::check(claims).unwrap(),
            token: "secret-token".into(),
        };
        assert!(!format!("{caller:?}").contains("secret-token"));
    }

    #[test]
    fn reads_one_audience_or_a_list() {
        assert!(holds_audience(&json!({ "aud": "mcp" }), "mcp"));
        assert!(holds_audience(&json!({ "aud": ["account", "mcp"] }), "mcp"));
        assert!(!holds_audience(&json!({ "aud": ["account"] }), "mcp"));
        assert!(!holds_audience(&json!({}), "mcp"));
    }
}
