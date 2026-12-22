//! Plan IDs: proof that a change was priced and shown before it is applied.
//!
//! An ID is an HMAC over who planned what. It holds no state, so any replica of the remote
//! server, or the CLI on the same machine, can check it. There are two kinds:
//!
//! - `p1.<expiry>.<signature>`: a change that doesn't raise the bill. The person's yes in the chat applies it.
//! - `a1.<expiry>.<change>.<signature>`: a change that raises the bill. An owner or an admin approves it
//!   in the panel, on the page for `change`. The signature also covers the API's digest of what it keeps
//!   for that change, so the plan holds only with the approval the API reads back.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, Mac};
use rand::RngCore;
use sha2::{Digest, Sha256};

use crate::Error;

/// How long a plan the person approves in the chat stays good, in seconds.
pub const PLAN_LIFETIME: u64 = 15 * 60;

/// How long a plan waiting for its approval on the portal stays good, in seconds.
/// The portal keeps the approval as long, so the person has time to open the link.
pub const APPROVAL_LIFETIME: u64 = 60 * 60;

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
    /// The canonical text of the app's settings when planned, empty for a new app. A write
    /// that leaves the settings as they were, such as a status update, keeps the plan good.
    /// So a chat plan can apply twice if the settings return to exactly this within its
    /// lifetime. That is accepted: a chat plan never raises the bill, and an approval in the
    /// panel makes one change only.
    pub before: &'change str,
}

/// Who says yes to a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent<'plan> {
    /// The person, in the chat, after the agent showed the price.
    Chat,
    /// An owner or an admin, in the panel. The plan holds only once [`PlanKey::confirm`] passes.
    Portal(Waiting<'plan>),
}

/// A plan that waits for its approval in the panel: its expiry checked, its signature not yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting<'plan> {
    approval: &'plan str,
    expiry: u64,
    signature: &'plan str,
}

impl<'plan> Waiting<'plan> {
    /// The approval's ID in the panel.
    pub fn approval(&self) -> &'plan str {
        self.approval
    }
}

/// What the API keeps for a change that waits: the approval's ID, and its digest of the change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approval<'answer> {
    pub id: &'answer str,
    pub digest: &'answer str,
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

    /// Signs a change the person approves in the chat, good until `now + PLAN_LIFETIME`.
    pub fn sign(&self, change: &Change<'_>, now: u64) -> String {
        let expiry = now + PLAN_LIFETIME;
        format!("p1.{expiry}.{}", self.signature(change, None, expiry))
    }

    /// Signs a change that waits for its approval in the panel, good until `now + APPROVAL_LIFETIME`.
    pub fn sign_for_portal(
        &self,
        change: &Change<'_>,
        approval: &Approval<'_>,
        now: u64,
    ) -> Result<String, Error> {
        check_approval(approval.id)?;
        check_digest(approval.digest)?;
        let expiry = now + APPROVAL_LIFETIME;
        let signature = self.signature(change, Some(approval), expiry);
        Ok(format!("a1.{expiry}.{}.{signature}", approval.id))
    }

    /// Checks a plan's shape and expiry, and says who approves it. A chat plan must sign exactly
    /// this change. A plan that waits for the panel is checked against it with [`PlanKey::confirm`].
    pub fn verify<'plan>(
        &self,
        plan: &'plan str,
        change: &Change<'_>,
        now: u64,
    ) -> Result<Consent<'plan>, Error> {
        let parts: Vec<&str> = plan.trim().split('.').collect();
        match parts.as_slice() {
            ["p1", expiry, signature] => {
                let expiry = read_expiry(expiry, now)?;
                self.check(signature, self.signature(change, None, expiry))?;
                Ok(Consent::Chat)
            }
            ["a1", expiry, approval, signature] => {
                check_approval(approval)?;
                Ok(Consent::Portal(Waiting {
                    approval,
                    expiry: read_expiry(expiry, now)?,
                    signature,
                }))
            }
            _ => Err(Error::Refused(
                "the plan ID is not one plan_app gave; plan the change again".into(),
            )),
        }
    }

    /// Checks that a waiting plan signs exactly this change and the approval the API keeps for it.
    pub fn confirm(
        &self,
        waiting: &Waiting<'_>,
        change: &Change<'_>,
        digest: &str,
    ) -> Result<(), Error> {
        check_digest(digest)?;
        let approval = Approval {
            id: waiting.approval,
            digest,
        };
        self.check(
            waiting.signature,
            self.signature(change, Some(&approval), waiting.expiry),
        )
    }

    /// Refuses a signature that differs from the one this key makes.
    fn check(&self, signature: &str, expected: String) -> Result<(), Error> {
        if constant_eq(signature.as_bytes(), expected.as_bytes()) {
            Ok(())
        } else {
            Err(Error::Refused(
                "the change differs from the one planned, or the app changed since; plan it again and show the person its price".into(),
            ))
        }
    }

    /// The HMAC of a change, its approval in the panel if it has one, and its expiry, as 22 base64url characters.
    fn signature(
        &self,
        change: &Change<'_>,
        approval: Option<&Approval<'_>>,
        expiry: u64,
    ) -> String {
        let fields = describe(change);
        let text = match approval {
            None => format!("p1\n{fields}\n{expiry}"),
            Some(approval) => format!(
                "a1\n{fields}\n{}\n{}\n{expiry}",
                approval.id, approval.digest
            ),
        };
        let mut mac = match Hmac::<Sha256>::new_from_slice(&self.0) {
            Ok(mac) => mac,
            Err(_) => return String::new(),
        };
        mac.update(text.as_bytes());
        let full = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        full.chars().take(22).collect()
    }
}

/// A plan's expiry, refused once `now` is past it.
fn read_expiry(expiry: &str, now: u64) -> Result<u64, Error> {
    let expiry: u64 = expiry
        .parse()
        .map_err(|_| Error::Refused("the plan ID is damaged; plan the change again".into()))?;
    if now > expiry {
        return Err(Error::Refused(
            "the plan expired; plan the change again and show the person its price".into(),
        ));
    }
    Ok(expiry)
}

/// The API's digest of a change: 43 base64url characters.
fn check_digest(digest: &str) -> Result<(), Error> {
    let fits = digest.len() == 43
        && digest.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        });
    if fits {
        Ok(())
    } else {
        Err(Error::Refused(
            "the panel's answer holds no digest of the change; plan the change again".into(),
        ))
    }
}

/// The signed fields of a change, one a line, with both sets of settings as their SHA-256.
fn describe(change: &Change<'_>) -> String {
    let values = Sha256::digest(change.values.as_bytes());
    let before = Sha256::digest(change.before.as_bytes());
    format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        change.subject,
        change.namespace,
        change.kind,
        change.name,
        URL_SAFE_NO_PAD.encode(values),
        URL_SAFE_NO_PAD.encode(before)
    )
}

/// An approval's ID is the portal's UUID: hex digits and dashes, so it never holds a dot.
pub(crate) fn check_approval(approval: &str) -> Result<(), Error> {
    let fits = approval.len() == 36
        && approval
            .chars()
            .all(|character| character.is_ascii_hexdigit() || character == '-');
    if fits {
        Ok(())
    } else {
        Err(Error::Refused(
            "the plan ID names no approval; plan the change again".into(),
        ))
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
            before: "{\"size\":\"5Gi\"}",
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

    #[test]
    fn a_plan_holds_while_the_settings_before_it_hold() {
        let key = PlanKey::generate();
        let planned = change("{\"size\":\"10Gi\"}");
        let plan = key.sign(&planned, 1000);
        let moved = Change {
            before: "{\"size\":\"8Gi\"}",
            ..planned.clone()
        };
        assert!(key.verify(&plan, &moved, 1100).is_err());
        let created = Change {
            before: "",
            ..planned.clone()
        };
        assert!(
            key.verify(&key.sign(&created, 1000), &planned, 1100)
                .is_err()
        );
        let empty = Change {
            before: "{}",
            ..planned
        };
        assert!(key.verify(&key.sign(&created, 1000), &empty, 1100).is_err());
    }

    const APPROVAL: &str = "7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e01";
    const DIGEST: &str = "abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG";

    fn approval(digest: &str) -> Approval<'_> {
        Approval {
            id: APPROVAL,
            digest,
        }
    }

    fn waiting<'plan>(
        key: &PlanKey,
        plan: &'plan str,
        planned: &Change<'_>,
        now: u64,
    ) -> Waiting<'plan> {
        let waiting = match key.verify(plan, planned, now).unwrap() {
            Consent::Portal(waiting) => Some(waiting),
            Consent::Chat => None,
        };
        waiting.unwrap()
    }

    #[test]
    fn a_portal_plan_names_its_approval_and_holds_for_an_hour() {
        let key = PlanKey::generate();
        let planned = change("{\"size\":\"20Gi\"}");
        let plan = key
            .sign_for_portal(&planned, &approval(DIGEST), 1000)
            .unwrap();
        assert_eq!(plan.split('.').count(), 4);
        assert!(plan.starts_with(&format!("a1.4600.{APPROVAL}.")));
        let found = waiting(&key, &plan, &planned, 4500);
        assert_eq!(found.approval(), APPROVAL);
        assert!(key.confirm(&found, &planned, DIGEST).is_ok());
        assert!(key.verify(&plan, &planned, 4700).is_err());
        let bigger = change("{\"size\":\"50Gi\"}");
        assert!(
            key.confirm(&waiting(&key, &plan, &bigger, 1100), &bigger, DIGEST)
                .is_err()
        );
    }

    #[test]
    fn a_portal_plan_holds_only_with_the_digest_the_api_keeps() {
        let key = PlanKey::generate();
        let planned = change("{}");
        let plan = key
            .sign_for_portal(&planned, &approval(DIGEST), 1000)
            .unwrap();
        let found = waiting(&key, &plan, &planned, 1100);
        let other = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefg";
        assert!(key.confirm(&found, &planned, other).is_err());
        assert!(key.confirm(&found, &planned, "short").is_err());
        assert!(
            key.sign_for_portal(&planned, &approval("short"), 1000)
                .is_err()
        );
    }

    #[test]
    fn a_portal_plan_cannot_pass_for_a_chat_plan_or_another_approval() {
        let key = PlanKey::generate();
        let planned = change("{}");
        let plan = key
            .sign_for_portal(&planned, &approval(DIGEST), 1000)
            .unwrap();
        let parts: Vec<&str> = plan.split('.').collect();
        let as_chat = format!("p1.{}.{}", parts[1], parts[3]);
        assert!(key.verify(&as_chat, &planned, 1100).is_err());
        let other = plan.replace(APPROVAL, "7c1d2e3f-4a5b-4c6d-8e9f-0a1b2c3d4e02");
        assert!(
            key.confirm(&waiting(&key, &other, &planned, 1100), &planned, DIGEST)
                .is_err()
        );
        let chat = key.sign(&planned, 1000);
        assert_eq!(key.verify(&chat, &planned, 1100).unwrap(), Consent::Chat);
        let wrong = Approval {
            id: "not.an.id",
            digest: DIGEST,
        };
        assert!(key.sign_for_portal(&planned, &wrong, 1000).is_err());
    }
}
