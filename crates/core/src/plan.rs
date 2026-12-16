//! Plan IDs: proof that a change was priced and shown before it is applied.
//!
//! An ID is `p1.<expiry>.<signature>`, an HMAC over who planned what. It holds no state, so any
//! replica of the remote server, or the CLI on the same machine, can check it.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::Error;

/// How long a plan stays good, in seconds.
pub const PLAN_LIFETIME: u64 = 15 * 60;

/// The key plans are signed with.
#[derive(Clone)]
pub struct PlanKey([u8; 32]);

impl std::fmt::Debug for PlanKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("PlanKey(..)")
    }
}

/// What a plan covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change<'change> {
    pub subject: &'change str,
    pub namespace: &'change str,
    pub kind: &'change str,
    pub name: &'change str,
    /// The canonical text of the full settings to apply.
    pub values: &'change str,
    /// The app's resource version when planned, empty for a create.
    pub version: &'change str,
}

impl PlanKey {
    /// A key from 32 bytes.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// A fresh random key.
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        rand::rng().fill_bytes(&mut bytes);
        Self(bytes)
    }

    /// The key's bytes, for keeping it in a file.
    pub fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    /// Signs a change, good until `now + PLAN_LIFETIME`.
    pub fn sign(&self, change: &Change<'_>, now: u64) -> String {
        let expiry = now + PLAN_LIFETIME;
        format!("p1.{expiry}.{}", self.signature(change, expiry))
    }

    /// Checks that `plan` signs exactly this change and has not expired.
    pub fn verify(&self, plan: &str, change: &Change<'_>, now: u64) -> Result<(), Error> {
        let mut parts = plan.trim().split('.');
        let (Some("p1"), Some(expiry), Some(signature), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(Error::Refused(
                "the plan ID is not one plan_app gave; plan the change again".into(),
            ));
        };
        let expiry: u64 = expiry
            .parse()
            .map_err(|_| Error::Refused("the plan ID is damaged; plan the change again".into()))?;
        if now > expiry {
            return Err(Error::Refused(
                "the plan expired; plan the change again and show the person its price".into(),
            ));
        }
        if !constant_eq(
            signature.as_bytes(),
            self.signature(change, expiry).as_bytes(),
        ) {
            return Err(Error::Refused(
                "the change differs from the one planned, or the app changed since; plan it again and show the person its price".into(),
            ));
        }
        Ok(())
    }

    /// The HMAC of a change and its expiry, as 22 base64url characters.
    fn signature(&self, change: &Change<'_>, expiry: u64) -> String {
        let values = Sha256::digest(change.values.as_bytes());
        let text = format!(
            "p1\n{}\n{}\n{}\n{}\n{}\n{}\n{expiry}",
            change.subject,
            change.namespace,
            change.kind,
            change.name,
            URL_SAFE_NO_PAD.encode(values),
            change.version
        );
        let mut mac = match Hmac::<Sha256>::new_from_slice(&self.0) {
            Ok(mac) => mac,
            Err(_) => return String::new(),
        };
        mac.update(text.as_bytes());
        let full = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        full.chars().take(22).collect()
    }
}

/// Compares two byte strings in constant time.
fn constant_eq(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

/// Seconds since the Unix epoch.
pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change<'change>(values: &'change str) -> Change<'change> {
        Change {
            subject: "s",
            namespace: "tenant-customers-acme",
            kind: "Postgres",
            name: "main",
            values,
            version: "7",
        }
    }

    #[test]
    fn a_plan_holds_for_the_same_change_only() {
        let key = PlanKey::generate();
        let plan = key.sign(&change("{\"size\":\"10Gi\"}"), 1000);
        assert!(plan.starts_with("p1.1900."));
        assert!(
            key.verify(&plan, &change("{\"size\":\"10Gi\"}"), 1100)
                .is_ok()
        );
        assert!(
            key.verify(&plan, &change("{\"size\":\"20Gi\"}"), 1100)
                .is_err()
        );
        assert!(
            key.verify(&plan, &change("{\"size\":\"10Gi\"}"), 2000)
                .is_err()
        );
        assert!(
            PlanKey::generate()
                .verify(&plan, &change("{\"size\":\"10Gi\"}"), 1100)
                .is_err()
        );
        assert!(key.verify("p1.x.y", &change("{}"), 0).is_err());
    }
}
