//! The Keycloak realm, its endpoints read once on first use.

use remix_core::Error as CoreError;
use remix_core::oidc::Provider;
use tokio::sync::OnceCell;

/// The realm that signs callers' tokens and exchanges them.
pub struct Realm {
    http: reqwest::Client,
    issuer: String,
    provider: OnceCell<Provider>,
}

impl Realm {
    /// A realm at `issuer`, reached with `http`. Nothing is fetched until first use.
    pub fn new(http: reqwest::Client, issuer: String) -> Self {
        Self {
            http,
            issuer,
            provider: OnceCell::new(),
        }
    }

    /// The issuer every token must name.
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// The client that talks to the realm.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// The realm's endpoints. A failed read is tried again on the next call.
    pub async fn provider(&self) -> Result<&Provider, CoreError> {
        self.provider.get_or_try_init(|| self.discover()).await
    }

    /// Reads the discovery document and checks that it names the same issuer.
    async fn discover(&self) -> Result<Provider, CoreError> {
        let provider = Provider::discover(&self.http, &self.issuer).await?;
        if provider.issuer != self.issuer {
            return Err(CoreError::SignIn(format!(
                "the realm calls itself {}, not {}",
                provider.issuer, self.issuer
            )));
        }
        Ok(provider)
    }
}
