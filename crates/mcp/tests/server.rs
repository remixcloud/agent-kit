//! The remote server end to end: its router against a fake Keycloak and a fake apps API.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod fakes;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::Duration;

use fakes::{Apps, CLIENT_SECRET, Realm};
use futures::future::join_all;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use remix_core::tools::specs;
use remix_mcp::{Config, Server, router};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::TcpListener;
use url::Url;

const PROTOCOL: &str = "2025-06-18";

/// The server under test and the fakes behind it.
struct Harness {
    http: reqwest::Client,
    base: String,
    realm: Realm,
    apps: Apps,
    _files: TempDir,
}

impl Harness {
    async fn start() -> Self {
        let realm = Realm::start().await;
        let apps = Apps::start().await;
        let files = tempfile::tempdir().unwrap();
        let secret_file = files.path().join("client-secret");
        fs::write(&secret_file, format!("{CLIENT_SECRET}\n")).unwrap();
        let key_file = files.path().join("plan-key");
        fs::write(&key_file, "ab".repeat(32)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let config = Config {
            listen: address,
            public: Url::parse(&format!("http://{address}")).unwrap(),
            issuer: realm.issuer.clone(),
            audience: "remixcloud-mcp".into(),
            client: "remixcloud-mcp".into(),
            secret_file,
            key_file,
            cluster: Url::parse(&apps.base).unwrap(),
            cluster_ca: find_fixture("ca.crt"),
            public_cluster: "https://api.example.test:6443".into(),
            portal: Url::parse(&format!("{}/api/", apps.base)).unwrap(),
            public_portal: "https://app.example.test/api".into(),
            panel: "https://app.example.test".into(),
        };
        let server = Server::load(&config).unwrap();
        let routes = router(&config, &server);
        tokio::spawn(async move { axum::serve(listener, routes).await });
        Self {
            http: reqwest::Client::new(),
            base: format!("http://{address}"),
            realm,
            apps,
            _files: files,
        }
    }

    /// A raw JSON-RPC POST to `/mcp`.
    async fn post(&self, token: Option<&str>, body: &Value) -> reqwest::Response {
        let mut request = self
            .http
            .post(format!("{}/mcp", self.base))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", PROTOCOL)
            .json(body);
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        request.send().await.unwrap()
    }

    /// A JSON-RPC call that must succeed at the HTTP level; returns its `result`.
    async fn send_rpc(&self, token: &str, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let response = self.post(Some(token), &body).await;
        assert_eq!(response.status(), 200, "{method}");
        let message = read_message(response).await;
        assert!(message.get("error").is_none(), "{method}: {message}");
        message["result"].clone()
    }

    /// Calls a tool and returns its structured answer and whether it failed.
    async fn call(&self, token: &str, tool: &str, arguments: Value) -> (Value, bool) {
        let result = self
            .send_rpc(
                token,
                "tools/call",
                json!({ "name": tool, "arguments": arguments }),
            )
            .await;
        let failed = result["isError"].as_bool().unwrap_or(false);
        (result["structuredContent"].clone(), failed)
    }

    async fn initialize(&self, token: &str) -> Value {
        self.send_rpc(
            token,
            "initialize",
            json!({
                "protocolVersion": PROTOCOL,
                "capabilities": {},
                "clientInfo": { "name": "test", "version": "1.0" },
            }),
        )
        .await
    }

    async fn get(&self, path: &str) -> reqwest::Response {
        self.http
            .get(format!("{}{path}", self.base))
            .send()
            .await
            .unwrap()
    }
}

fn find_fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// The one JSON-RPC message of a response, sent as JSON or as server-sent events.
async fn read_message(response: reqwest::Response) -> Value {
    let streamed = response
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"));
    let text = response.text().await.unwrap();
    if !streamed {
        return serde_json::from_str(&text).unwrap();
    }
    text.lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(str::trim)
        .filter(|data| !data.is_empty())
        .filter_map(|data| serde_json::from_str::<Value>(data).ok())
        .find(|message| message.get("id").is_some())
        .unwrap()
}

fn build_challenge(harness: &Harness) -> String {
    format!(
        "Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\", scope=\"openid remixcloud-mcp offline_access\"",
        harness.base
    )
}

fn read_challenge(response: &reqwest::Response) -> String {
    response.headers()["www-authenticate"]
        .to_str()
        .unwrap()
        .to_string()
}

fn build_listing() -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {} })
}

#[tokio::test]
async fn a_call_without_a_token_gets_the_challenge() {
    let harness = Harness::start().await;
    let response = harness.post(None, &build_listing()).await;
    assert_eq!(response.status(), 401);
    assert_eq!(read_challenge(&response), build_challenge(&harness));
}

#[tokio::test]
async fn a_token_for_another_audience_is_refused() {
    let harness = Harness::start().await;
    let mut claims = harness.realm.build_claims();
    claims["aud"] = json!(["account", "kubernetes"]);
    let response = harness
        .post(Some(&harness.realm.sign(&claims)), &build_listing())
        .await;
    assert_eq!(response.status(), 401);
    assert_eq!(
        read_challenge(&response),
        format!("{}, error=\"invalid_token\"", build_challenge(&harness))
    );
}

#[tokio::test]
async fn a_token_from_another_issuer_is_refused() {
    let harness = Harness::start().await;
    let mut claims = harness.realm.build_claims();
    claims["iss"] = json!("https://elsewhere.example/realms/test");
    let response = harness
        .post(Some(&harness.realm.sign(&claims)), &build_listing())
        .await;
    assert_eq!(response.status(), 401);
    assert!(read_challenge(&response).contains("error=\"invalid_token\""));
}

#[tokio::test]
async fn expired_unsigned_and_symmetric_tokens_are_refused() {
    let harness = Harness::start().await;
    let mut expired = harness.realm.build_claims();
    expired["exp"] = json!(fakes::now() - 120);
    let mut header = Header::new(Algorithm::HS256);
    header.kid = Some("rsa-1".into());
    let symmetric = encode(
        &header,
        &harness.realm.build_claims(),
        &EncodingKey::from_secret(b"guess").unwrap(),
    )
    .unwrap();
    let valid = harness.realm.issue_token();
    let (unsigned, _) = valid.rsplit_once('.').unwrap();
    for token in [
        harness.realm.sign(&expired),
        symmetric,
        format!("{unsigned}.AAAA"),
        "not-a-jwt".into(),
    ] {
        let response = harness.post(Some(&token), &build_listing()).await;
        assert_eq!(response.status(), 401);
        assert!(read_challenge(&response).contains("error=\"invalid_token\""));
    }
}

#[tokio::test]
async fn only_access_tokens_that_name_a_person_pass() {
    let harness = Harness::start().await;
    let mut identity = harness.realm.build_claims();
    identity["typ"] = json!("ID");
    let mut untyped = harness.realm.build_claims();
    untyped.as_object_mut().unwrap().remove("typ");
    let mut nobody = harness.realm.build_claims();
    nobody.as_object_mut().unwrap().remove("sub");
    let mut blank = harness.realm.build_claims();
    blank["sub"] = json!("");
    for claims in [identity, untyped, nobody, blank] {
        let token = harness.realm.sign(&claims);
        let response = harness.post(Some(&token), &build_listing()).await;
        assert_eq!(response.status(), 401, "{claims}");
        assert!(read_challenge(&response).contains("error=\"invalid_token\""));
    }
    let response = harness
        .post(Some(&harness.realm.issue_token()), &build_listing())
        .await;
    assert_eq!(response.status(), 200);
}

#[tokio::test]
async fn calls_during_a_slow_read_of_the_keys_all_pass() {
    let harness = Harness::start().await;
    harness.realm.key_delay.store(300, Ordering::SeqCst);
    let token = harness.realm.issue_token();
    let listing = build_listing();
    let calls = (0..6).map(|_| harness.post(Some(&token), &listing));
    for response in join_all(calls).await {
        assert_eq!(response.status(), 200);
    }
    assert_eq!(harness.realm.key_reads.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_caller_that_leaves_does_not_stop_the_read_of_the_keys() {
    let harness = Harness::start().await;
    harness.realm.key_delay.store(600, Ordering::SeqCst);
    let hasty = reqwest::Client::builder()
        .timeout(Duration::from_millis(100))
        .build()
        .unwrap();
    let gone = hasty
        .post(format!("{}/mcp", harness.base))
        .bearer_auth(
            harness
                .realm
                .sign_as("bogus", &harness.realm.build_claims()),
        )
        .json(&build_listing())
        .send()
        .await;
    assert!(gone.is_err_and(|error| error.is_timeout()));
    let response = harness
        .post(Some(&harness.realm.issue_token()), &build_listing())
        .await;
    assert_eq!(response.status(), 200);
    assert_eq!(harness.realm.key_reads.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn an_unknown_key_is_refused_only_after_a_good_read() {
    let harness = Harness::start().await;
    let stranger = harness
        .realm
        .sign_as("bogus", &harness.realm.build_claims());
    harness.realm.fail_keys.store(true, Ordering::SeqCst);
    for token in [&stranger, &harness.realm.issue_token()] {
        let response = harness.post(Some(token), &build_listing()).await;
        assert_eq!(response.status(), 503);
    }
    assert_eq!(harness.realm.key_reads.load(Ordering::SeqCst), 1);

    let harness = Harness::start().await;
    let response = harness.post(Some(&stranger), &build_listing()).await;
    assert_eq!(response.status(), 401);
    assert!(read_challenge(&response).contains("error=\"invalid_token\""));
    let response = harness
        .post(Some(&harness.realm.issue_token()), &build_listing())
        .await;
    assert_eq!(response.status(), 200);
    assert_eq!(harness.realm.key_reads.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn serves_the_protected_resource_metadata() {
    let harness = Harness::start().await;
    let expected = json!({
        "resource": format!("{}/mcp", harness.base),
        "authorization_servers": [harness.realm.issuer],
        "scopes_supported": ["openid", "remixcloud-mcp", "offline_access"],
        "bearer_methods_supported": ["header"],
        "resource_name": "RemixCloud",
    });
    for path in [
        "/.well-known/oauth-protected-resource/mcp",
        "/.well-known/oauth-protected-resource",
    ] {
        let response = harness.get(path).await;
        assert_eq!(response.status(), 200);
        assert_eq!(response.json::<Value>().await.unwrap(), expected);
    }
}

#[tokio::test]
async fn serves_the_discovery_document_and_health() {
    let harness = Harness::start().await;
    let document: Value = harness
        .get("/.well-known/remixcloud")
        .await
        .json()
        .await
        .unwrap();
    let pem = fs::read_to_string(find_fixture("ca.crt")).unwrap();
    assert_eq!(
        document,
        json!({
            "issuer": harness.realm.issuer,
            "cluster": "https://api.example.test:6443",
            "cluster_ca": pem,
            "portal": "https://app.example.test/api",
            "panel": "https://app.example.test",
            "client": "remixcloud-cli",
            "mcp": format!("{}/mcp", harness.base),
        })
    );
    let health = harness.get("/healthz").await;
    assert_eq!(health.status(), 200);
    assert_eq!(health.text().await.unwrap(), "ok");
}

#[tokio::test]
async fn initializes_and_lists_every_tool_with_its_hints() {
    let harness = Harness::start().await;
    let token = harness.realm.issue_token();
    let info = harness.initialize(&token).await;
    assert_eq!(info["serverInfo"]["name"], "remixcloud");
    assert!(info["instructions"].as_str().unwrap().contains("whoami"));
    let tools = harness.send_rpc(&token, "tools/list", json!({})).await["tools"].clone();
    let tools = tools.as_array().unwrap();
    let names: Vec<&str> = specs().iter().map(|spec| spec.name).collect();
    assert!(names.len() >= 18);
    assert_eq!(tools.len(), names.len());
    assert!(
        tools
            .iter()
            .all(|tool| names.contains(&tool["name"].as_str().unwrap()))
    );
    let hints =
        |name: &str| tools.iter().find(|tool| tool["name"] == name).unwrap()["annotations"].clone();
    assert_eq!(hints("delete_app")["destructiveHint"], true);
    assert_eq!(hints("list_apps")["readOnlyHint"], true);
    assert_eq!(hints("apply_app")["readOnlyHint"], false);
}

#[tokio::test]
async fn lists_the_tenants_apps_with_an_exchanged_token() {
    let harness = Harness::start().await;
    let (answer, failed) = harness
        .call(&harness.realm.issue_token(), "list_apps", json!({}))
        .await;
    assert!(!failed, "{answer}");
    assert_eq!(answer["tenant"], "acme");
    let apps = answer["apps"].as_array().unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0]["name"], "existing");
    assert_eq!(apps[0]["kind"], "Postgres");
}

#[tokio::test]
async fn accepts_tokens_signed_with_es256() {
    let harness = Harness::start().await;
    let token = harness.realm.sign_ec(&harness.realm.build_claims());
    let (answer, failed) = harness.call(&token, "list_apps", json!({})).await;
    assert!(!failed, "{answer}");
}

#[tokio::test]
async fn applies_only_the_change_that_was_planned() {
    let harness = Harness::start().await;
    let token = harness.realm.issue_token();
    let change = json!({ "kind": "Postgres", "name": "main", "values": { "size": "20Gi" } });
    let (plan, failed) = harness.call(&token, "plan_app", change.clone()).await;
    assert!(!failed, "{plan}");
    assert_eq!(plan["action"], "create");
    let plan_id = plan["plan_id"].as_str().unwrap().to_string();
    assert!(plan_id.starts_with("p1."));
    assert!(
        harness.apps.stored("main").is_none(),
        "a plan must write nothing"
    );

    let mut altered = change.clone();
    altered["values"]["size"] = json!("50Gi");
    altered["plan_id"] = json!(plan_id);
    let (refusal, failed) = harness.call(&token, "apply_app", altered).await;
    assert!(failed, "{refusal}");
    assert_eq!(refusal["error"], "refused");
    assert!(harness.apps.stored("main").is_none());

    let mut planned = change;
    planned["plan_id"] = json!(plan_id);
    let (applied, failed) = harness.call(&token, "apply_app", planned).await;
    assert!(!failed, "{applied}");
    assert_eq!(applied["applied"], true);
    let stored = harness.apps.stored("main").unwrap();
    assert_eq!(stored["spec"]["size"], "20Gi");
    assert_eq!(
        stored["metadata"]["labels"]["remixcloud.com/source"],
        "direct"
    );
}

#[tokio::test]
async fn portal_tools_answer_not_available_without_a_portal_token() {
    let harness = Harness::start().await;
    let (answer, failed) = harness
        .call(
            &harness.realm.issue_token(),
            "usage",
            json!({ "organization": "org-1" }),
        )
        .await;
    assert!(!failed, "{answer}");
    assert_eq!(answer["available"], false);
    assert!(
        answer["panel"]
            .as_str()
            .unwrap()
            .starts_with("https://app.example.test/")
    );
}

#[tokio::test]
async fn exchanges_each_token_once_while_it_lasts() {
    let harness = Harness::start().await;
    harness.realm.refuse_portal.store(false, Ordering::SeqCst);
    let token = harness.realm.issue_token();
    for _ in 0..3 {
        let (answer, failed) = harness.call(&token, "list_apps", json!({})).await;
        assert!(!failed, "{answer}");
    }
    assert_eq!(harness.realm.exchanges.load(Ordering::SeqCst), 2);
    let mut other = harness.realm.build_claims();
    other["jti"] = json!("another");
    harness
        .call(&harness.realm.sign(&other), "list_apps", json!({}))
        .await;
    assert_eq!(harness.realm.exchanges.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn a_refused_portal_exchange_is_asked_again_on_the_next_call() {
    let harness = Harness::start().await;
    let token = harness.realm.issue_token();
    let count = || harness.realm.exchanges.load(Ordering::SeqCst);
    harness.call(&token, "list_apps", json!({})).await;
    assert_eq!(count(), 2);
    harness.call(&token, "list_apps", json!({})).await;
    assert_eq!(count(), 3, "only the portal's half is asked again");
    harness.realm.refuse_portal.store(false, Ordering::SeqCst);
    harness.call(&token, "list_apps", json!({})).await;
    assert_eq!(count(), 4);
    for _ in 0..2 {
        let (answer, failed) = harness.call(&token, "list_apps", json!({})).await;
        assert!(!failed, "{answer}");
    }
    assert_eq!(count(), 4, "both halves are kept once both worked");
}

#[tokio::test]
async fn refuses_requests_for_another_host() {
    let harness = Harness::start().await;
    let response = harness
        .http
        .post(format!("{}/mcp", harness.base))
        .header("Host", "evil.example")
        .header("Content-Type", "application/json")
        .header("Accept", "application/json, text/event-stream")
        .bearer_auth(harness.realm.issue_token())
        .json(&build_listing())
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 403);
}
