//! Sign-in with Keycloak: PKCE in the browser, the device flow, refresh, and token exchange.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::Error;
use crate::plan::now;

/// The endpoints of a realm, from its discovery document.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    #[serde(default)]
    pub device_authorization_endpoint: Option<String>,
    #[serde(default)]
    pub end_session_endpoint: Option<String>,
    #[serde(default)]
    pub revocation_endpoint: Option<String>,
    pub jwks_uri: String,
}

/// Tokens from Keycloak, with the time the access token expires.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    /// Seconds since the Unix epoch.
    pub expires_at: u64,
}

impl Tokens {
    /// True when the access token has under a minute left.
    pub fn stale(&self) -> bool {
        now() + 60 >= self.expires_at
    }
}

/// A PKCE pair: the verifier the CLI keeps and the challenge it sends.
#[derive(Debug, Clone)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl Pkce {
    /// A fresh pair, S256.
    pub fn generate() -> Self {
        let verifier = random_text(32);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        Self {
            verifier,
            challenge,
        }
    }
}

/// What the device flow shows the person.
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    #[serde(default)]
    pub verification_uri_complete: Option<String>,
    #[serde(default = "default_interval")]
    pub interval: u64,
    pub expires_in: u64,
}

fn default_interval() -> u64 {
    5
}

/// The raw answer of the token endpoint.
#[derive(Debug, Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
}

impl From<TokenAnswer> for Tokens {
    fn from(answer: TokenAnswer) -> Self {
        Tokens {
            access_token: answer.access_token,
            refresh_token: answer.refresh_token,
            expires_at: now() + answer.expires_in.unwrap_or(300),
        }
    }
}

/// The error answer of the token endpoint.
#[derive(Debug, Deserialize)]
struct TokenError {
    error: String,
    #[serde(default)]
    error_description: Option<String>,
}

/// How a confidential client proves itself.
#[derive(Debug, Clone)]
pub struct Secret {
    pub client: String,
    pub secret: String,
}

impl Provider {
    /// Reads the realm's discovery document.
    pub async fn discover(http: &reqwest::Client, issuer: &str) -> Result<Self, Error> {
        let url = format!(
            "{}/.well-known/openid-configuration",
            issuer.trim_end_matches('/')
        );
        let response = http.get(url).send().await?;
        if !response.status().is_success() {
            return Err(Error::SignIn(format!(
                "the sign-in server answered {}",
                response.status()
            )));
        }
        Ok(response.json().await?)
    }

    /// The browser address that starts a sign-in with PKCE.
    pub fn authorize_url(
        &self,
        client: &str,
        redirect: &str,
        scope: &str,
        state: &str,
        pkce: &Pkce,
    ) -> Result<Url, Error> {
        let mut url = Url::parse(&self.authorization_endpoint)?;
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", client)
            .append_pair("redirect_uri", redirect)
            .append_pair("scope", scope)
            .append_pair("state", state)
            .append_pair("code_challenge", &pkce.challenge)
            .append_pair("code_challenge_method", "S256");
        Ok(url)
    }

    /// Trades the code from the browser for tokens.
    pub async fn redeem(
        &self,
        http: &reqwest::Client,
        client: &str,
        redirect: &str,
        code: &str,
        pkce: &Pkce,
    ) -> Result<Tokens, Error> {
        let form = [
            ("grant_type", "authorization_code"),
            ("client_id", client),
            ("redirect_uri", redirect),
            ("code", code),
            ("code_verifier", pkce.verifier.as_str()),
        ];
        self.token(http, &form, None).await
    }

    /// Starts the device flow.
    pub async fn start_device(
        &self,
        http: &reqwest::Client,
        client: &str,
        scope: &str,
    ) -> Result<DeviceCode, Error> {
        let endpoint = self
            .device_authorization_endpoint
            .as_deref()
            .ok_or_else(|| Error::SignIn("this realm has no device flow".into()))?;
        let response = http
            .post(endpoint)
            .form(&[("client_id", client), ("scope", scope)])
            .send()
            .await?;
        if !response.status().is_success() {
            return Err(Error::SignIn(token_error(response).await));
        }
        Ok(response.json().await?)
    }

    /// Waits for the person to finish the device flow, polling at the interval Keycloak asks.
    pub async fn finish_device(
        &self,
        http: &reqwest::Client,
        client: &str,
        device: &DeviceCode,
    ) -> Result<Tokens, Error> {
        let deadline = now() + device.expires_in;
        let mut interval = device.interval.max(1);
        loop {
            tokio::time::sleep(Duration::from_secs(interval)).await;
            if now() > deadline {
                return Err(Error::SignIn(
                    "the code expired before sign-in finished".into(),
                ));
            }
            let form = [
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", client),
                ("device_code", device.device_code.as_str()),
            ];
            match self.token(http, &form, None).await {
                Ok(tokens) => return Ok(tokens),
                Err(Error::SignIn(reason)) if reason.starts_with("authorization_pending") => {}
                Err(Error::SignIn(reason)) if reason.starts_with("slow_down") => interval += 5,
                Err(error) => return Err(error),
            }
        }
    }

    /// Gets a fresh access token with a refresh token.
    pub async fn refresh(
        &self,
        http: &reqwest::Client,
        client: &str,
        refresh: &str,
    ) -> Result<Tokens, Error> {
        let form = [
            ("grant_type", "refresh_token"),
            ("client_id", client),
            ("refresh_token", refresh),
        ];
        let mut tokens = self.token(http, &form, None).await?;
        if tokens.refresh_token.is_none() {
            tokens.refresh_token = Some(refresh.to_string());
        }
        Ok(tokens)
    }

    /// Exchanges a person's token for one with `audience`, as the confidential client `secret`.
    pub async fn exchange(
        &self,
        http: &reqwest::Client,
        secret: &Secret,
        subject: &str,
        audience: &str,
    ) -> Result<Tokens, Error> {
        let form = [
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange",
            ),
            ("subject_token", subject),
            (
                "subject_token_type",
                "urn:ietf:params:oauth:token-type:access_token",
            ),
            (
                "requested_token_type",
                "urn:ietf:params:oauth:token-type:access_token",
            ),
            ("audience", audience),
        ];
        self.token(http, &form, Some(secret)).await
    }

    /// Ends the session behind a refresh token, so it stops working everywhere.
    pub async fn revoke(
        &self,
        http: &reqwest::Client,
        client: &str,
        refresh: &str,
    ) -> Result<(), Error> {
        let Some(endpoint) = &self.revocation_endpoint else {
            return Ok(());
        };
        let form = [
            ("client_id", client),
            ("token", refresh),
            ("token_type_hint", "refresh_token"),
        ];
        http.post(endpoint)
            .form(&form)
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// Calls the token endpoint.
    async fn token(
        &self,
        http: &reqwest::Client,
        form: &[(&str, &str)],
        secret: Option<&Secret>,
    ) -> Result<Tokens, Error> {
        let mut request = http.post(&self.token_endpoint).form(form);
        if let Some(secret) = secret {
            request = request.basic_auth(&secret.client, Some(&secret.secret));
        }
        let response = request.send().await?;
        if !response.status().is_success() {
            return Err(Error::SignIn(token_error(response).await));
        }
        let answer: TokenAnswer = response.json().await?;
        Ok(answer.into())
    }
}

/// The token endpoint's error code and description, as `code: description`.
async fn token_error(response: reqwest::Response) -> String {
    let status = response.status();
    match response.json::<TokenError>().await {
        Ok(error) => match error.error_description {
            Some(description) => format!("{}: {description}", error.error),
            None => error.error,
        },
        Err(_) => format!("the sign-in server answered {status}"),
    }
}

/// Random base64url text from `bytes` random bytes.
pub fn random_text(bytes: usize) -> String {
    let mut buffer = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut buffer);
    URL_SAFE_NO_PAD.encode(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider() -> Provider {
        Provider {
            issuer: "https://id.example/realms/cozy".into(),
            authorization_endpoint: "https://id.example/realms/cozy/protocol/openid-connect/auth"
                .into(),
            token_endpoint: "https://id.example/realms/cozy/protocol/openid-connect/token".into(),
            device_authorization_endpoint: None,
            end_session_endpoint: None,
            revocation_endpoint: None,
            jwks_uri: "https://id.example/realms/cozy/protocol/openid-connect/certs".into(),
        }
    }

    #[test]
    fn the_challenge_is_the_verifier_hash() {
        let pkce = Pkce::generate();
        assert_eq!(
            pkce.challenge,
            URL_SAFE_NO_PAD.encode(Sha256::digest(pkce.verifier.as_bytes()))
        );
        assert!(pkce.verifier.len() >= 43);
    }

    #[test]
    fn builds_the_authorize_address() {
        let url = provider()
            .authorize_url(
                "remixcloud-cli",
                "http://127.0.0.1:8250/callback",
                "openid offline_access",
                "st",
                &Pkce::generate(),
            )
            .unwrap();
        let query: Vec<(String, String)> = url.query_pairs().into_owned().collect();
        assert!(query.contains(&("code_challenge_method".into(), "S256".into())));
        assert!(query.contains(&("client_id".into(), "remixcloud-cli".into())));
    }
}
