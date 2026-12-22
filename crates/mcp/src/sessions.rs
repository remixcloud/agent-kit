//! Sessions for verified callers, their token exchanged for the cluster and the portal.
//!
//! The caller's own token never leaves this server. Exchanged tokens stay
//! in memory, keyed by a hash of the caller's token, for a minute at most and
//! never past shortly before they expire. A failed exchange is never kept.
//! So an agent whose person removes it on the Agents page is refused within
//! a minute: the realm ended its sessions, and the next exchange fails.

use std::collections::HashMap;
use std::sync::Arc;

use http::request::Parts;
use parking_lot::Mutex;
use remix_core::Error as CoreError;
use remix_core::config::{CLUSTER_AUDIENCE, PORTAL_AUDIENCE};
use remix_core::identity::Person;
use remix_core::mcp::Sessions;
use remix_core::oidc::{Secret, Tokens};
use remix_core::plan::{PlanKey, now};
use remix_core::portal::PortalClient;
use remix_core::tools::{Cluster, Place, Session};
use sha2::{Digest, Sha256};
use url::Url;

use crate::auth::Caller;
use crate::realm::Realm;

/// Seconds before its expiry at which a cached token is dropped.
const MARGIN: u64 = 30;

/// Seconds a cached token serves at most before the realm is asked again.
const HOLD: u64 = 60;

/// An address and the HTTP client that reaches it.
pub struct Endpoint {
    pub http: reqwest::Client,
    pub base: Url,
}

/// One exchanged token, and until when it serves.
#[derive(Clone)]
struct Lease {
    token: String,
    until: u64,
}

impl Lease {
    /// True while the token still serves at `moment`.
    fn serves(&self, moment: u64) -> bool {
        self.until > moment
    }
}

/// The tokens one caller's token was exchanged for. The portal's is missing while
/// the realm refuses that exchange, and each call asks for it again, once.
#[derive(Clone)]
struct Exchanged {
    cluster: Lease,
    portal: Option<Lease>,
}

/// Sessions for callers the HTTP layer verified.
pub struct RemoteSessions {
    realm: Arc<Realm>,
    secret: Secret,
    cluster: Endpoint,
    portal: Endpoint,
    panel: String,
    plans: PlanKey,
    cache: Mutex<HashMap<[u8; 32], Exchanged>>,
}

impl RemoteSessions {
    /// Sessions that exchange tokens at `realm` as the client `secret`.
    pub fn new(
        realm: Arc<Realm>,
        secret: Secret,
        cluster: Endpoint,
        portal: Endpoint,
        panel: String,
        plans: PlanKey,
    ) -> Self {
        Self {
            realm,
            secret,
            cluster,
            portal,
            panel,
            plans,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The exchanged tokens for a caller: each from the cache while it serves, or fresh
    /// from the realm. With no cluster token there is no session. With no portal token,
    /// the portal tools answer that they are not available to agents yet.
    async fn find_tokens(&self, caller: &Caller) -> Result<Exchanged, CoreError> {
        let key: [u8; 32] = Sha256::digest(caller.token.as_bytes()).into();
        let moment = now();
        let (cluster, portal) = self.read_cache(&key, moment);
        let (cluster, portal) = tokio::join!(
            self.renew(caller, CLUSTER_AUDIENCE, cluster),
            self.renew(caller, PORTAL_AUDIENCE, portal),
        );
        let fresh = Exchanged {
            cluster: cluster?,
            portal: portal.ok(),
        };
        let mut cache = self.cache.lock();
        cache.retain(|_, entry| entry.cluster.serves(moment));
        cache.insert(key, fresh.clone());
        Ok(fresh)
    }

    /// The cached tokens under `key` that still serve at `moment`.
    fn read_cache(&self, key: &[u8; 32], moment: u64) -> (Option<Lease>, Option<Lease>) {
        let cache = self.cache.lock();
        let Some(entry) = cache.get(key) else {
            return (None, None);
        };
        let serving = |lease: &Lease| lease.serves(moment).then(|| lease.clone());
        (
            serving(&entry.cluster),
            entry.portal.as_ref().and_then(serving),
        )
    }

    /// The token already held, or the caller's token exchanged for `audience`.
    async fn renew(
        &self,
        caller: &Caller,
        audience: &str,
        held: Option<Lease>,
    ) -> Result<Lease, CoreError> {
        if let Some(lease) = held {
            return Ok(lease);
        }
        let tokens = self.exchange(caller, audience).await.inspect_err(|error| {
            tracing::warn!(audience, reason = %error, "token exchange failed");
        })?;
        Ok(Lease {
            until: find_until(&tokens, caller.customer.claims().exp, now()),
            token: tokens.access_token,
        })
    }

    /// Exchanges the caller's token for one with `audience`.
    async fn exchange(&self, caller: &Caller, audience: &str) -> Result<Tokens, CoreError> {
        let provider = self.realm.provider().await?;
        provider
            .exchange(self.realm.http(), &self.secret, &caller.token, audience)
            .await
    }

    /// A session for the caller with their exchanged tokens.
    fn open(&self, caller: &Caller, tokens: Exchanged) -> Session {
        let person = Person::from_customer(&caller.customer);
        let cluster = Cluster {
            http: self.cluster.http.clone(),
            base: self.cluster.base.clone(),
            token: tokens.cluster.token,
        };
        let portal = PortalClient::new(
            self.portal.http.clone(),
            self.portal.base.clone(),
            self.panel.clone(),
            tokens.portal.map(|lease| lease.token),
        );
        Session::new(person, cluster, portal, self.plans.clone(), Place::Remote)
    }
}

impl Sessions for RemoteSessions {
    async fn session(&self, parts: Option<&Parts>) -> Result<Session, CoreError> {
        let caller = parts
            .and_then(|parts| parts.extensions.get::<Caller>())
            .ok_or(CoreError::SignedOut)?;
        let tokens = self.find_tokens(caller).await?;
        Ok(self.open(caller, tokens))
    }
}

/// When a cached token stops serving: a minute after `moment`,
/// or shortly before it, or the caller's own, expires, whichever comes first.
fn find_until(tokens: &Tokens, caller: u64, moment: u64) -> u64 {
    let first = match caller {
        0 => tokens.expires_at,
        caller => tokens.expires_at.min(caller),
    };
    first
        .saturating_sub(MARGIN)
        .min(moment.saturating_add(HOLD))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(expires_at: u64) -> Tokens {
        Tokens {
            access_token: String::new(),
            refresh_token: None,
            expires_at,
        }
    }

    #[test]
    fn a_token_serves_until_shortly_before_the_first_expiry() {
        assert_eq!(find_until(&tokens(1000), 2000, 950), 970);
        assert_eq!(find_until(&tokens(1000), 800, 750), 770);
        assert_eq!(find_until(&tokens(1000), 0, 950), 970);
        assert_eq!(find_until(&tokens(10), 0, 0), 0);
        let lease = Lease {
            token: String::new(),
            until: 970,
        };
        assert!(lease.serves(969));
        assert!(!lease.serves(970));
    }

    #[test]
    fn a_token_serves_a_minute_at_most() {
        assert_eq!(find_until(&tokens(1300), 0, 1000), 1060);
        assert_eq!(find_until(&tokens(1300), 1200, 1000), 1060);
        assert_eq!(find_until(&tokens(1050), 0, 1000), 1020);
    }
}
