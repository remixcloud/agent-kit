//! Sessions for one run: the stored sign-in, refreshed when its access token goes stale.
//!
//! `REMIXCLOUD_CLUSTER` and `REMIXCLOUD_PORTAL` replace the addresses the sign-in names.
//! `REMIXCLOUD_TOKEN` (`rcp_...` or `rco_...`) replaces the token sent to the portal, and works
//! alone, without a sign-in, for the portal's tools.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use remix_core::Error;
use remix_core::config::Endpoints;
use remix_core::identity::{Customer, Person, read_claims};
use remix_core::plan::PlanKey;
use remix_core::portal::PortalClient;
use remix_core::repo::find_root;
use remix_core::tools::{Cluster, Place, Session};
use tokio::sync::Mutex;
use url::Url;

use crate::realm;
use crate::store::{self, Access, Login, Origin};

/// The tenant, organization and project a run works in when a call names none.
#[derive(Debug, Clone, Default)]
pub struct Defaults {
    pub tenant: Option<String>,
    pub organization: Option<String>,
    /// The project app tools work in; the first project when missing.
    pub project: Option<String>,
}

/// Addresses and a token from the environment, over what the sign-in names.
#[derive(Debug, Clone, Default)]
struct Overrides {
    cluster: Option<String>,
    portal: Option<String>,
    token: Option<String>,
}

impl Overrides {
    /// Reads the overrides from the environment.
    fn read() -> Self {
        let read = |name: &str| {
            std::env::var(name)
                .ok()
                .filter(|value| !value.trim().is_empty())
        };
        Self {
            cluster: read("REMIXCLOUD_CLUSTER"),
            portal: read("REMIXCLOUD_PORTAL"),
            token: read("REMIXCLOUD_TOKEN"),
        }
    }
}

/// What a run signed in with.
enum Credential {
    /// Nothing at all.
    Missing,
    /// Only a portal token.
    Token,
    /// A sign-in, and the HTTP client that trusts its cluster.
    Login {
        login: Box<Login>,
        origin: Origin,
        cluster: reqwest::Client,
    },
}

/// The credential and the session built from it, while its token is fresh.
struct State {
    credential: Credential,
    cached: Option<Arc<Session>>,
}

/// Builds sessions for one run of the CLI, the live screen or `remix mcp`.
pub struct Source {
    defaults: Defaults,
    overrides: Overrides,
    plans: PlanKey,
    place: Place,
    web: reqwest::Client,
    state: Mutex<State>,
}

impl Source {
    /// Reads the sign-in and the plan key for a run in the current folder.
    pub fn open(defaults: Defaults) -> anyhow::Result<Self> {
        let overrides = Overrides::read();
        let web = build_client()?;
        let credential = match store::load()? {
            Some((login, origin)) => {
                let cluster = trust_cluster(&login, &overrides)?;
                Credential::Login {
                    login: Box::new(login),
                    origin,
                    cluster,
                }
            }
            None if overrides.token.is_some() => Credential::Token,
            None => Credential::Missing,
        };
        let plans = match credential {
            Credential::Missing => PlanKey::generate(),
            _ => store::load_key()?,
        };
        let root = std::env::current_dir()
            .ok()
            .and_then(|folder| find_root(&folder));
        Ok(Self {
            defaults,
            overrides,
            plans,
            place: Place::Local { root },
            web,
            state: Mutex::new(State {
                credential,
                cached: None,
            }),
        })
    }

    /// True when there is a sign-in or a portal token to work with.
    pub async fn has_credential(&self) -> bool {
        !matches!(self.state.lock().await.credential, Credential::Missing)
    }

    /// The session for this run, made again when the access token goes stale.
    pub async fn session(&self) -> Result<Arc<Session>, Error> {
        let mut state = self.state.lock().await;
        let fresh = match &state.credential {
            Credential::Login { login, .. } => login.fresh_token().is_some(),
            _ => true,
        };
        if let Some(session) = state.cached.as_ref().filter(|_| fresh) {
            return Ok(session.clone());
        }
        let session = Arc::new(self.build(&mut state.credential).await?);
        state.cached = Some(session.clone());
        Ok(session)
    }

    /// A session of its own, for a caller that keeps it, such as one MCP request.
    pub async fn make_session(&self) -> Result<Session, Error> {
        let mut state = self.state.lock().await;
        self.build(&mut state.credential).await
    }

    /// Builds a session, refreshing the access token first when it is stale.
    async fn build(&self, credential: &mut Credential) -> Result<Session, Error> {
        match credential {
            Credential::Missing => Err(Error::SignedOut),
            Credential::Token => self.open_token(),
            Credential::Login {
                login,
                origin,
                cluster,
            } => {
                if login.fresh_token().is_none() {
                    self.refresh(login, origin).await?;
                }
                self.open_login(login, cluster.clone())
            }
        }
    }

    /// Gets a new access token and keeps a rotated refresh token where the sign-in came from.
    async fn refresh(&self, login: &mut Login, origin: &Origin) -> Result<(), Error> {
        let provider = realm::discover(&self.web, &login.issuer).await?;
        let tokens = provider
            .refresh(&self.web, &login.client, &login.refresh_token)
            .await
            .map_err(|error| match error {
                Error::SignIn(reason) => Error::SignIn(format!(
                    "{reason}; your sign-in has ended, run `remix login` again"
                )),
                other => other,
            })?;
        if let Some(rotated) = tokens.refresh_token {
            login.refresh_token = rotated;
        }
        login.access = Some(Access {
            token: tokens.access_token,
            expires_at: tokens.expires_at,
        });
        if let Err(error) = store::keep(login, origin) {
            tracing::warn!("could not keep the refreshed sign-in in {origin}: {error:#}");
        }
        Ok(())
    }

    /// A session from a fresh sign-in. A sign-in of any account but a customer's,
    /// such as one kept from before the kit refused it, opens none.
    fn open_login(&self, login: &Login, cluster: reqwest::Client) -> Result<Session, Error> {
        let access = login.fresh_token().ok_or(Error::SignedOut)?;
        let person = Person::from_customer(&Customer::check(read_claims(access)?)?);
        let base = parse_base(self.overrides.cluster.as_deref().unwrap_or(&login.cluster))?;
        let portal = self.connect_portal(&login.portal, &login.panel, access)?;
        let cluster = Cluster {
            http: cluster,
            base,
            token: access.to_string(),
        };
        Ok(self.finish(Session::new(
            person,
            cluster,
            portal,
            self.plans.clone(),
            self.place.clone(),
        )))
    }

    /// A session with only a portal token: the portal's tools work, the apps' tools find no tenant.
    fn open_token(&self) -> Result<Session, Error> {
        let endpoints = Endpoints::default();
        let token = self.overrides.token.as_deref().unwrap_or_default();
        let person = Person {
            subject: String::new(),
            username: "portal token".into(),
            email: None,
            name: None,
            tenants: Vec::new(),
        };
        let cluster = Cluster {
            http: self.web.clone(),
            base: parse_base(
                self.overrides
                    .cluster
                    .as_deref()
                    .unwrap_or(&endpoints.cluster),
            )?,
            token: String::new(),
        };
        let portal = self.connect_portal(&endpoints.portal, &endpoints.panel, token)?;
        Ok(self.finish(Session::new(
            person,
            cluster,
            portal,
            self.plans.clone(),
            self.place.clone(),
        )))
    }

    /// The portal client, with `REMIXCLOUD_TOKEN` over the access token.
    fn connect_portal(&self, base: &str, panel: &str, access: &str) -> Result<PortalClient, Error> {
        let base = parse_base(self.overrides.portal.as_deref().unwrap_or(base))?;
        let token = self
            .overrides
            .token
            .clone()
            .unwrap_or_else(|| access.to_string());
        Ok(PortalClient::new(
            self.web.clone(),
            base,
            panel.to_string(),
            Some(token),
        ))
    }

    /// The project app tools work in, when the run names one.
    pub fn project(&self) -> Option<&str> {
        self.defaults.project.as_deref()
    }

    /// Sets the run's default tenant and organization on a session.
    fn finish(&self, mut session: Session) -> Session {
        session.tenant = self.defaults.tenant.clone();
        session.organization = self.defaults.organization.clone();
        session
    }
}

/// The HTTP client for the sign-in server and the portal.
pub fn build_client() -> Result<reqwest::Client, Error> {
    Ok(reqwest::Client::builder()
        .user_agent(concat!("remix/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

/// The HTTP client for the cluster, trusting only its own certificate authority when it has one.
fn trust_cluster(login: &Login, overrides: &Overrides) -> anyhow::Result<reqwest::Client> {
    let builder =
        reqwest::Client::builder().user_agent(concat!("remix/", env!("CARGO_PKG_VERSION")));
    let authority = match (&overrides.cluster, &login.cluster_ca) {
        (None, Some(authority)) => authority,
        _ => return Ok(builder.build()?),
    };
    let certificates = reqwest::Certificate::from_pem_bundle(&decode_pem(authority)?)?;
    Ok(builder.tls_certs_only(certificates).build()?)
}

/// PEM bytes from PEM text or base64 of it, as kubeconfigs hold them.
fn decode_pem(authority: &str) -> anyhow::Result<Vec<u8>> {
    let text = authority.trim();
    if text.starts_with("-----BEGIN") {
        return Ok(text.as_bytes().to_vec());
    }
    let compact: String = text
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    Ok(STANDARD.decode(compact)?)
}

/// A base address that relative paths join under. Plain HTTP only for this machine.
fn parse_base(text: &str) -> Result<Url, Error> {
    let mut url = Url::parse(text.trim())?;
    if !realm::is_safe(&url) {
        return Err(Error::Input(format!(
            "{text} is not an https address; tokens only travel over https"
        )));
    }
    if !url.path().ends_with('/') {
        let path = format!("{}/", url.path());
        url.set_path(&path);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_end_with_a_slash_and_need_https() {
        assert_eq!(
            parse_base("https://app.example/api")
                .unwrap()
                .join("orgs")
                .unwrap()
                .as_str(),
            "https://app.example/api/orgs"
        );
        assert_eq!(
            parse_base("https://api.example:6443")
                .unwrap()
                .join("apis/x")
                .unwrap()
                .as_str(),
            "https://api.example:6443/apis/x"
        );
        assert!(parse_base("http://127.0.0.1:9000").is_ok());
        assert!(parse_base("http://api.example").is_err());
    }

    #[test]
    fn reads_pem_or_base64_of_it() {
        let text = "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n";
        assert_eq!(decode_pem(text).unwrap(), text.trim().as_bytes());
        let encoded = STANDARD.encode(text);
        assert_eq!(decode_pem(&encoded).unwrap(), text.as_bytes());
    }
}
