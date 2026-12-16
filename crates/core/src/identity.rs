//! Who is signed in, read from the access token's claims.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::Error;

/// The claims the toolkit reads from a Keycloak access token.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Claims {
    #[serde(default)]
    pub sub: String,
    #[serde(default)]
    pub preferred_username: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub groups: Vec<String>,
    #[serde(default)]
    pub exp: u64,
}

/// What a person may do in one tenant, from the weakest to the strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Role {
    View,
    Use,
    Admin,
    SuperAdmin,
}

impl Role {
    /// Reads the suffix CozyStack puts on a tenant's groups.
    fn parse(suffix: &str) -> Option<Self> {
        match suffix {
            "view" => Some(Role::View),
            "use" => Some(Role::Use),
            "admin" => Some(Role::Admin),
            "super-admin" => Some(Role::SuperAdmin),
            _ => None,
        }
    }

    /// True when the role may create and change apps.
    pub fn can_change(self) -> bool {
        self >= Role::Admin
    }
}

/// A tenant the person reaches: its namespace and their strongest role there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tenant {
    pub namespace: String,
    pub role: Role,
}

impl Tenant {
    /// The short name, `acme` for `tenant-customers-acme`.
    pub fn short_name(&self) -> &str {
        self.namespace.rsplit('-').next().unwrap_or(&self.namespace)
    }
}

/// The person behind a token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Person {
    pub subject: String,
    pub username: String,
    pub email: Option<String>,
    pub name: Option<String>,
    pub tenants: Vec<Tenant>,
}

impl Person {
    /// Builds the person from verified or locally held claims.
    pub fn from_claims(claims: &Claims) -> Self {
        Self {
            subject: claims.sub.clone(),
            username: claims.preferred_username.clone(),
            email: claims.email.clone(),
            name: claims.name.clone(),
            tenants: tenants_from_groups(&claims.groups),
        }
    }

    /// The tenant a call works in: the one named, or the only one the person has.
    pub fn pick_tenant(&self, wanted: Option<&str>) -> Result<Tenant, Error> {
        match wanted {
            Some(name) => self
                .tenants
                .iter()
                .find(|tenant| tenant.namespace == name || tenant.short_name() == name)
                .cloned()
                .ok_or_else(|| {
                    Error::Input(format!("you have no access to a tenant named `{name}`"))
                }),
            None => match self.tenants.as_slice() {
                [only] => Ok(only.clone()),
                [] => Err(Error::Refused("this sign-in reaches no tenant yet".into())),
                many => Err(Error::Input(format!(
                    "you reach several tenants, name one: {}",
                    many.iter()
                        .map(|tenant| tenant.short_name())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))),
            },
        }
    }
}

/// Turns groups such as `tenant-customers-acme-admin` into tenants with their strongest role.
pub fn tenants_from_groups(groups: &[String]) -> Vec<Tenant> {
    let mut tenants: Vec<Tenant> = Vec::new();
    for group in groups {
        let group = group.trim_start_matches('/');
        let Some(parsed) = parse_group(group) else {
            continue;
        };
        match tenants
            .iter_mut()
            .find(|tenant| tenant.namespace == parsed.namespace)
        {
            Some(known) if parsed.role > known.role => known.role = parsed.role,
            Some(_) => {}
            None => tenants.push(parsed),
        }
    }
    tenants.sort_by(|left, right| left.namespace.cmp(&right.namespace));
    tenants
}

/// Splits one group into a namespace and a role, or nothing for other groups.
fn parse_group(group: &str) -> Option<Tenant> {
    if !group.starts_with("tenant-") {
        return None;
    }
    let (namespace, suffix) = match group.strip_suffix("-super-admin") {
        Some(namespace) => (namespace, "super-admin"),
        None => group.rsplit_once('-')?,
    };
    let role = Role::parse(suffix)?;
    Some(Tenant {
        namespace: namespace.to_string(),
        role,
    })
}

/// Reads a JWT's claims without checking its signature. Only for a token this program holds.
pub fn read_claims(token: &str) -> Result<Claims, Error> {
    let payload = token
        .split('.')
        .nth(1)
        .ok_or_else(|| Error::SignIn("the token is not a JWT".into()))?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .map_err(|error| Error::SignIn(format!("the token's claims are not base64: {error}")))?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn groups(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn reads_tenants_and_keeps_the_strongest_role() {
        let tenants = tenants_from_groups(&groups(&[
            "tenant-customers-acme-use",
            "tenant-customers-acme-admin",
            "/tenant-customers-globex-super-admin",
            "cozystack-cluster-admin",
            "tenant-root-view",
            "something-else",
        ]));
        assert_eq!(
            tenants,
            vec![
                Tenant {
                    namespace: "tenant-customers-acme".into(),
                    role: Role::Admin
                },
                Tenant {
                    namespace: "tenant-customers-globex".into(),
                    role: Role::SuperAdmin
                },
                Tenant {
                    namespace: "tenant-root".into(),
                    role: Role::View
                },
            ]
        );
    }

    #[test]
    fn picks_the_only_tenant_or_asks() {
        let person = Person {
            subject: "1".into(),
            username: "rc-1".into(),
            email: None,
            name: None,
            tenants: tenants_from_groups(&groups(&["tenant-customers-acme-admin"])),
        };
        assert_eq!(
            person.pick_tenant(None).map(|tenant| tenant.namespace).ok(),
            Some("tenant-customers-acme".into())
        );
        assert!(person.pick_tenant(Some("acme")).is_ok());
        assert!(person.pick_tenant(Some("globex")).is_err());
    }

    #[test]
    fn reads_claims_of_an_unsigned_token() {
        let payload = URL_SAFE_NO_PAD.encode(br#"{"sub":"abc","preferred_username":"rc-abc","groups":["tenant-customers-acme-admin"],"exp":10}"#);
        let claims = read_claims(&format!("e30.{payload}.sig")).unwrap_or_default();
        assert_eq!(claims.preferred_username, "rc-abc");
        assert_eq!(claims.groups.len(), 1);
    }
}
