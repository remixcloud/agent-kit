//! `remix login` and `remix logout`: signing in with the browser or a device code, and signing out.

use std::time::Duration;

use anyhow::{Context, anyhow, bail};
use remix_core::Error;
use remix_core::config::Endpoints;
use remix_core::identity::{Customer, Person, Role, read_claims};
use remix_core::oidc::{Pkce, Provider, Tokens, random_text};
use serde::Deserialize;
use serde_json::json;

use crate::callback;
use crate::exit::Exit;
use crate::kubeconfig;
use crate::options::LoginOptions;
use crate::output::{Format, print_json};
use crate::realm;
use crate::session::build_client;
use crate::store::{self, Access, Login, Origin};

/// Where the platform publishes the settings a sign-in needs.
const DISCOVERY: &str = "https://mcp.remixcloud.com/.well-known/remixcloud";

/// The environment variable that replaces the discovery address.
const DISCOVERY_VARIABLE: &str = "REMIXCLOUD_DISCOVERY";

/// What the CLI asks for: an identity and a sign-in that lasts for weeks.
const SCOPE: &str = "openid offline_access";

/// The settings a sign-in needs, as `/.well-known/remixcloud` answers them.
#[derive(Debug, Clone, Default, Deserialize)]
struct Discovery {
    issuer: Option<String>,
    cluster: Option<String>,
    cluster_ca: Option<String>,
    portal: Option<String>,
    panel: Option<String>,
    client: Option<String>,
}

/// The settings with the built-in addresses for anything the discovery left out.
#[derive(Debug, Clone)]
struct Platform {
    endpoints: Endpoints,
    cluster_ca: Option<String>,
}

impl From<Discovery> for Platform {
    fn from(found: Discovery) -> Self {
        let defaults = Endpoints::default();
        Self {
            endpoints: Endpoints {
                issuer: found.issuer.unwrap_or(defaults.issuer),
                cluster: found.cluster.unwrap_or(defaults.cluster),
                portal: found.portal.unwrap_or(defaults.portal),
                panel: found.panel.unwrap_or(defaults.panel),
                client: found.client.unwrap_or(defaults.client),
            },
            cluster_ca: found.cluster_ca,
        }
    }
}

/// Signs in and keeps the sign-in, or writes it to a file for a CI secret.
pub async fn sign_in(options: LoginOptions, format: Format) -> anyhow::Result<Exit> {
    let web = build_client()?;
    let mut platform = discover(&web).await;
    if let Some(path) = &options.kubeconfig {
        let access = kubeconfig::read_file(path)?;
        platform.endpoints.cluster = access.server;
        platform.cluster_ca = access.authority;
    }
    let provider = realm::discover(&web, &platform.endpoints.issuer).await?;
    let client = platform.endpoints.client.clone();
    let tokens = if options.device {
        ask_device(&web, &provider, &client).await?
    } else {
        ask_browser(&web, &provider, &client).await?
    };
    admit(&web, &provider, &client, &tokens).await?;
    let login = assemble(platform, tokens)?;
    let kept = match &options.save_to {
        Some(path) => {
            store::write_private(path, login.export()?.as_bytes())?;
            Origin::File(path.clone())
        }
        None => store::save(&login)?,
    };
    announce(&login, &kept, options.save_to.is_some(), format)
}

/// Ends the session at the sign-in server and forgets it here. The sign-in is
/// forgotten here even when the server keeps the session, and then the run fails.
pub async fn sign_out(format: Format) -> anyhow::Result<Exit> {
    let Some((login, origin)) = store::load()? else {
        report(
            format,
            json!({ "signed_out": true, "was_signed_in": false }),
            "You were not signed in.",
        );
        return Ok(Exit::Success);
    };
    if origin == Origin::Environment {
        bail!(
            "this sign-in comes from {}; unset it to use this machine's own. To end it, remove RemixCloud CLI under Connected agents on the Agents page at app.remixcloud.com",
            store::LOGIN_VARIABLE
        );
    }
    let web = build_client()?;
    let ended = end_session(&web, &login).await;
    store::forget()?;
    let Err(error) = ended else {
        report(
            format,
            json!({ "signed_out": true, "revoked": true }),
            "Signed out.",
        );
        return Ok(Exit::Success);
    };
    let message = format!(
        "Signed out on this machine, but the session could not be ended on the server ({error}). To end it, remove RemixCloud CLI under Connected agents on the Agents page at app.remixcloud.com."
    );
    report(
        format,
        json!({ "signed_out": true, "revoked": false, "reason": error.to_string() }),
        &message,
    );
    Ok(Exit::Failed)
}

/// Ends the session behind the sign-in at its sign-in server.
async fn end_session(web: &reqwest::Client, login: &Login) -> Result<(), Error> {
    let provider = realm::discover(web, &login.issuer).await?;
    provider
        .revoke(web, &login.client, &login.refresh_token)
        .await
}

/// Reads the platform's settings, or uses the built-in ones when they cannot be read.
async fn discover(web: &reqwest::Client) -> Platform {
    let address = std::env::var(DISCOVERY_VARIABLE).unwrap_or_else(|_| DISCOVERY.to_string());
    match fetch_discovery(web, &address).await {
        Ok(found) => found.into(),
        Err(error) => {
            eprintln!(
                "Could not read the sign-in settings from {address} ({error:#}); using the built-in ones."
            );
            Discovery::default().into()
        }
    }
}

/// Fetches the discovery document.
async fn fetch_discovery(web: &reqwest::Client, address: &str) -> anyhow::Result<Discovery> {
    let response = web
        .get(address)
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?;
    Ok(response.json().await?)
}

/// Signs in through the browser with PKCE and a loopback address.
async fn ask_browser(
    web: &reqwest::Client,
    provider: &Provider,
    client: &str,
) -> anyhow::Result<Tokens> {
    let (listener, port) = callback::bind().await?;
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let state = random_text(16);
    let pkce = Pkce::generate();
    let url = provider.authorize_url(client, &redirect, SCOPE, &state, &pkce)?;
    eprintln!("Opening your browser to sign in. If it does not open, visit:\n\n  {url}\n");
    if open::that_detached(url.as_str()).is_err() {
        eprintln!("Could not open a browser; open the address above yourself.");
    }
    let code = callback::wait(&listener, &state).await?;
    Ok(provider
        .redeem(web, client, &redirect, &code, &pkce)
        .await?)
}

/// Signs in with a code the person enters on another device.
async fn ask_device(
    web: &reqwest::Client,
    provider: &Provider,
    client: &str,
) -> anyhow::Result<Tokens> {
    let device = provider.start_device(web, client, SCOPE).await?;
    eprintln!(
        "To sign in, open {} on any device and enter the code\n\n  {}\n",
        device.verification_uri, device.user_code
    );
    if let Some(complete) = &device.verification_uri_complete {
        eprintln!("Or open {complete}\n");
    }
    eprintln!("Waiting for you to finish signing in...");
    Ok(provider.finish_device(web, client, &device).await?)
}

/// Lets in only a customer's sign-in. Any other account's sign-in is ended
/// at the sign-in server before the refusal, so it is kept nowhere.
async fn admit(
    web: &reqwest::Client,
    provider: &Provider,
    client: &str,
    tokens: &Tokens,
) -> anyhow::Result<()> {
    let checked = read_claims(&tokens.access_token).and_then(|claims| Ok(Customer::check(claims)?));
    let Err(error) = checked else {
        return Ok(());
    };
    if let Some(lasting) = &tokens.refresh_token
        && let Err(ended) = provider.revoke(web, client, lasting).await
    {
        tracing::warn!("could not end the refused sign-in at the sign-in server: {ended}");
    }
    Err(error.into())
}

/// The sign-in from the platform's settings and the tokens.
fn assemble(platform: Platform, tokens: Tokens) -> anyhow::Result<Login> {
    let refresh_token = tokens
        .refresh_token
        .ok_or_else(|| anyhow!("the sign-in server gave no lasting sign-in; ask RemixCloud to allow offline access for the CLI"))?;
    let endpoints = platform.endpoints;
    Ok(Login {
        issuer: endpoints.issuer,
        client: endpoints.client,
        refresh_token,
        cluster: endpoints.cluster,
        cluster_ca: platform.cluster_ca,
        portal: endpoints.portal,
        panel: endpoints.panel,
        access: Some(Access {
            token: tokens.access_token,
            expires_at: tokens.expires_at,
        }),
    })
}

/// Says who signed in and where the sign-in is kept, never the tokens.
fn announce(login: &Login, kept: &Origin, saved: bool, format: Format) -> anyhow::Result<Exit> {
    let token = login
        .fresh_token()
        .context("the sign-in server gave an expired token")?;
    let person = Person::from_customer(&Customer::check(read_claims(token)?)?);
    let tenants: Vec<String> = person
        .tenants
        .iter()
        .map(|tenant| {
            let project = tenant
                .project()
                .map(|name| format!("/{name}"))
                .unwrap_or_default();
            format!(
                "{}{project} ({})",
                tenant.short_name(),
                name_role(tenant.role)
            )
        })
        .collect();
    let mut message = format!("Signed in as {}.", person.username);
    if !tenants.is_empty() {
        message.push_str(&format!(" Tenants: {}.", tenants.join(", ")));
    }
    if saved {
        message.push_str(&format!(
            "\nWrote the sign-in to {kept}. Keep it as the CI secret {} and delete the file; it is not kept on this machine.",
            store::LOGIN_VARIABLE
        ));
    } else {
        message.push_str(&format!("\nKept in {kept}."));
    }
    report(
        format,
        json!({
            "signed_in": true,
            "username": person.username,
            "tenants": person.tenants.iter().map(|tenant| json!({"tenant": tenant.short_name(), "project": tenant.project(), "role": tenant.role})).collect::<Vec<_>>(),
            "kept_in": kept.to_string(),
        }),
        &message,
    );
    Ok(Exit::Success)
}

/// A role as the platform writes it, such as `super-admin`.
fn name_role(role: Role) -> String {
    serde_json::to_value(role)
        .ok()
        .and_then(|word| word.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Prints JSON or a line of text.
fn report(format: Format, value: serde_json::Value, message: &str) {
    match format {
        Format::Json => print_json(&value),
        Format::Text => println!("{message}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_what_the_discovery_left_out() {
        let found: Discovery = serde_json::from_str(
            r#"{"cluster": "https://api.example:6443", "cluster_ca": "QUJD"}"#,
        )
        .unwrap();
        let platform = Platform::from(found);
        assert_eq!(platform.endpoints.cluster, "https://api.example:6443");
        assert_eq!(platform.endpoints.client, "remixcloud-cli");
        assert_eq!(platform.cluster_ca.as_deref(), Some("QUJD"));
    }

    #[test]
    fn a_sign_in_needs_a_lasting_token() {
        let tokens = Tokens {
            access_token: "a".into(),
            refresh_token: None,
            expires_at: 0,
        };
        assert!(assemble(Discovery::default().into(), tokens).is_err());
    }
}
