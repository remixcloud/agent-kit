//! What the server holds while it runs, read from its settings and secret files.

use std::fs;
use std::path::Path;
use std::str;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD_NO_PAD, URL_SAFE_NO_PAD};
use remix_core::oidc::Secret;
use remix_core::plan::PlanKey;
use reqwest::Certificate;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::Error;
use crate::auth::{Gate, Verifier};
use crate::config::Config;
use crate::realm::Realm;
use crate::sessions::{Endpoint, RemoteSessions};

/// How long any call to the realm, the cluster or the portal may take.
const TIMEOUT: Duration = Duration::from_secs(30);

/// The running server's parts: the token check, the sessions, the cluster CA and the stop signal.
pub struct Server {
    pub(crate) gate: Arc<Gate>,
    pub(crate) sessions: Arc<RemoteSessions>,
    pub(crate) cluster_ca: String,
    pub(crate) shutdown: CancellationToken,
}

impl Server {
    /// Reads the secret files and builds the clients. Nothing touches the network yet.
    pub fn load(config: &Config) -> Result<Self, Error> {
        load(config)
    }

    /// Starts reading the realm's keys in the background. A failed read only logs,
    /// and the first call tries again. Call it inside the runtime, before serving.
    pub fn warm(&self) {
        self.gate.warm();
    }

    /// The token that, once cancelled, closes every open MCP stream.
    pub fn shutdown(&self) -> CancellationToken {
        self.shutdown.clone()
    }
}

/// Builds the server: the client secret, the plan key, the cluster CA and the HTTP clients.
fn load(config: &Config) -> Result<Server, Error> {
    let secret = Secret {
        client: config.client.clone(),
        secret: read_secret(&config.secret_file)?,
    };
    let plans = read_plan_key(&config.key_file)?;
    let cluster_ca = read_text(&config.cluster_ca)?;
    let certificates = Certificate::from_pem_bundle(cluster_ca.as_bytes())?;
    if certificates.is_empty() {
        return Err(Error::NoCertificate(config.cluster_ca.clone()));
    }
    let agent = concat!("remixcloud-mcp/", env!("CARGO_PKG_VERSION"));
    let http = reqwest::Client::builder()
        .user_agent(agent)
        .timeout(TIMEOUT)
        .build()?;
    let cluster = Endpoint {
        http: reqwest::Client::builder()
            .user_agent(agent)
            .timeout(TIMEOUT)
            .tls_certs_only(certificates)
            .build()?,
        base: add_slash(config.cluster.clone()),
    };
    let portal = Endpoint {
        http: http.clone(),
        base: add_slash(config.portal.clone()),
    };
    let realm = Arc::new(Realm::new(http, config.issuer.clone()));
    let verifier = Verifier::new(realm.clone(), config.audience.clone());
    let sessions = RemoteSessions::new(realm, secret, cluster, portal, config.panel.clone(), plans);
    Ok(Server {
        gate: Arc::new(Gate::new(verifier, config)?),
        sessions: Arc::new(sessions),
        cluster_ca,
        shutdown: CancellationToken::new(),
    })
}

/// A file's text.
fn read_text(path: &Path) -> Result<String, Error> {
    fs::read_to_string(path).map_err(|source| Error::Read {
        path: path.to_path_buf(),
        source,
    })
}

/// A secret file's text without surrounding whitespace, refusing an empty one.
fn read_secret(path: &Path) -> Result<String, Error> {
    let text = read_text(path)?.trim().to_string();
    if text.is_empty() {
        return Err(Error::Empty(path.to_path_buf()));
    }
    Ok(text)
}

/// The plan key from its file: 32 bytes as 64 hex digits or as base64.
fn read_plan_key(path: &Path) -> Result<PlanKey, Error> {
    let text = read_secret(path)?;
    parse_plan_key(&text)
        .map(PlanKey::from_bytes)
        .ok_or_else(|| Error::PlanKey(path.to_path_buf()))
}

/// 32 bytes from 64 hex digits, or from standard or URL-safe base64 with or without padding.
fn parse_plan_key(text: &str) -> Option<[u8; 32]> {
    let bytes = match decode_hex(text) {
        Some(bytes) => bytes,
        None => {
            let unpadded = text.trim_end_matches('=');
            STANDARD_NO_PAD
                .decode(unpadded)
                .or_else(|_| URL_SAFE_NO_PAD.decode(unpadded))
                .ok()?
        }
    };
    bytes.try_into().ok()
}

/// Bytes from exactly 64 hex digits.
fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    text.as_bytes()
        .chunks(2)
        .map(|pair| {
            str::from_utf8(pair)
                .ok()
                .and_then(|digits| u8::from_str_radix(digits, 16).ok())
        })
        .collect()
}

/// The address with a trailing slash, so relative paths join below it.
fn add_slash(mut url: Url) -> Url {
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    url
}

#[cfg(test)]
mod tests {
    use std::array;

    use base64::engine::general_purpose::STANDARD;

    use super::*;

    #[test]
    fn reads_plan_keys_as_hex_or_base64() {
        let bytes: [u8; 32] = array::from_fn(|index| index as u8 * 7);
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(parse_plan_key(&hex), Some(bytes));
        assert_eq!(parse_plan_key(&hex.to_uppercase()), Some(bytes));
        assert_eq!(parse_plan_key(&STANDARD.encode(bytes)), Some(bytes));
        assert_eq!(parse_plan_key(&URL_SAFE_NO_PAD.encode(bytes)), Some(bytes));
        assert_eq!(parse_plan_key("short"), None);
        assert_eq!(parse_plan_key(&STANDARD.encode([1u8; 16])), None);
    }

    #[test]
    fn joins_below_the_base() {
        let portal = add_slash(Url::parse("http://api.local:3000/api").unwrap());
        assert_eq!(
            portal.join("orgs").unwrap().as_str(),
            "http://api.local:3000/api/orgs"
        );
        let cluster = add_slash(Url::parse("https://cluster.example.test:6443").unwrap());
        assert_eq!(cluster.as_str(), "https://cluster.example.test:6443/");
    }
}
