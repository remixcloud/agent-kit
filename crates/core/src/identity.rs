//! Who is signed in, read from the access token's claims, and whether the kit serves them.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};

use crate::Error;

/// The realm role RemixCloud gives each account it makes, and no other account.
pub const CUSTOMER_ROLE: &str = "remixcloud-customer";

/// What the kit answers any other account. It names only where to sign in instead.
pub const REFUSAL: &str = "This account can't be used with agents. Sign in with the account you use at app.remixcloud.com.";

/// The start of every group of a customer's tenant.
const CUSTOMERS_PREFIX: &str = "tenant-customers-";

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
    pub realm_access: RealmAccess,
    #[serde(default)]
    pub exp: u64,
}

/// The realm roles a token names.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RealmAccess {
    #[serde(default)]
    pub roles: Vec<String>,
}

/// Why the kit refuses an account. The person reads only [`REFUSAL`]; the reason is for logs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Rejection {
    /// The username is not `rc-` and a UUID, the only kind RemixCloud gives.
    #[error("{}", REFUSAL)]
    Username,
    /// The account lacks the role RemixCloud gives its accounts.
    #[error("{}", REFUSAL)]
    Role,
    /// The account is in a group other than those of a customer's own tenants.
    #[error("{}", REFUSAL)]
    Group,
}

/// The claims of an account RemixCloud made, the only kind the kit serves.
///
/// Only [`Customer::check`] makes one, so holding a `Customer` means the claims passed:
/// a username of `rc-` and a UUID, the role [`CUSTOMER_ROLE`], and only groups of tenants
/// under customers, never one of the parent tenant's own. The server checks verified claims;
/// the CLI checks its own sign-in's claims without the signature, as a guard on the client.
#[derive(Debug, Clone)]
pub struct Customer(Claims);

impl Customer {
    /// The customer behind these claims, or why the kit refuses the account.
    pub fn check(claims: Claims) -> Result<Self, Rejection> {
        match find_rejection(&claims) {
            Some(rejection) => Err(rejection),
            None => Ok(Self(claims)),
        }
    }

    /// The claims that passed the check.
    pub fn claims(&self) -> &Claims {
        &self.0
    }
}

/// What makes the kit refuse an account, or nothing for a customer.
fn find_rejection(claims: &Claims) -> Option<Rejection> {
    if !is_customer_name(&claims.preferred_username) {
        return Some(Rejection::Username);
    }
    if !claims
        .realm_access
        .roles
        .iter()
        .any(|role| role == CUSTOMER_ROLE)
    {
        return Some(Rejection::Role);
    }
    if !claims.groups.iter().all(|group| is_customer_group(group)) {
        return Some(Rejection::Group);
    }
    None
}

/// True for `rc-` and a UUID in lower case, the only username RemixCloud gives an account.
fn is_customer_name(username: &str) -> bool {
    let Some(id) = username.strip_prefix("rc-") else {
        return false;
    };
    let parts: Vec<&str> = id.split('-').collect();
    let hex = |part: &str| {
        part.bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    };
    parts.len() == 5
        && parts
            .iter()
            .zip([8, 4, 4, 4, 12])
            .all(|(part, length)| part.len() == length && hex(part))
}

/// True for a group of a tenant under customers, never one of the parent tenant's own four.
fn is_customer_group(group: &str) -> bool {
    let group = group.trim_start_matches('/');
    let Some(rest) = group.strip_prefix(CUSTOMERS_PREFIX) else {
        return false;
    };
    if Role::parse(rest).is_some() {
        return false;
    }
    parse_group(group).is_some_and(|tenant| {
        tenant
            .namespace
            .strip_prefix(CUSTOMERS_PREFIX)
            .is_some_and(|names| names.split('-').all(is_tenant_name))
    })
}

/// True for one part of a tenant's name: a lower case letter, then lower case letters or digits.
fn is_tenant_name(part: &str) -> bool {
    part.starts_with(|first: char| first.is_ascii_lowercase())
        && part
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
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
///
/// It is an organization's own tenant, whose role holds in every project of it, or one project alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tenant {
    pub namespace: String,
    pub role: Role,
}

impl Tenant {
    /// The organization's name: `acme` for `tenant-customers-acme` and for its project `tenant-customers-acme-shop`.
    pub fn short_name(&self) -> &str {
        self.split().0
    }

    /// The project's name when this is one project alone, `shop` for `tenant-customers-acme-shop`.
    pub fn project(&self) -> Option<&str> {
        self.split().1
    }

    /// The namespace of the organization's own tenant, which its projects' namespaces start with.
    fn home(&self) -> &str {
        match self.project() {
            Some(project) => &self.namespace[..self.namespace.len() - project.len() - 1],
            None => &self.namespace,
        }
    }

    /// The organization's name and the project's, if any.
    fn split(&self) -> (&str, Option<&str>) {
        match self.namespace.strip_prefix(CUSTOMERS_PREFIX) {
            Some(names) => match names.split_once('-') {
                Some((organization, project)) => (organization, Some(project)),
                None => (names, None),
            },
            None => (
                self.namespace.rsplit('-').next().unwrap_or(&self.namespace),
                None,
            ),
        }
    }
}

/// What the person holds in one organization: a role in all of it, projects alone, or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holding {
    /// The organization's name, which is its first project's too.
    pub name: String,
    /// The namespace of the organization's own tenant.
    pub namespace: String,
    /// The role in every project of the organization, when the person holds its own tenant.
    pub role: Option<Role>,
    /// The projects the person holds alone, by name.
    pub projects: Vec<(String, Role)>,
}

impl Holding {
    /// The role in a project, or in the first one when it is `None`, if the person reaches it.
    pub fn role_in(&self, project: Option<&str>) -> Option<Role> {
        let alone = project.and_then(|name| {
            self.projects
                .iter()
                .find(|(held, _)| held == name)
                .map(|(_, role)| *role)
        });
        self.role.max(alone)
    }

    /// The project to work in when a call names none: the first one, or the only one the person holds.
    /// `None` is the first one.
    pub fn default_project(&self) -> Result<Option<&str>, Error> {
        match (self.role, self.projects.as_slice()) {
            (Some(_), _) => Ok(None),
            (None, [(only, _)]) => Ok(Some(only)),
            (None, _) => Err(Error::Input(format!(
                "you reach several projects of {}, name one as `project`: {}",
                self.name,
                self.list_projects()
            ))),
        }
    }

    /// The refusal for a project the person doesn't reach, with the ones they do.
    pub fn refuse(&self, project: &str) -> Error {
        Error::Input(format!(
            "you have no access to the project `{project}`; you reach these of {}: {}",
            self.name,
            self.list_projects()
        ))
    }

    fn list_projects(&self) -> String {
        self.projects
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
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
    /// The person a checked customer stands for.
    pub fn from_customer(customer: &Customer) -> Self {
        let claims = customer.claims();
        Self {
            subject: claims.sub.clone(),
            username: claims.preferred_username.clone(),
            email: claims.email.clone(),
            name: claims.name.clone(),
            tenants: tenants_from_groups(&claims.groups),
        }
    }

    /// What the person holds in the organization a call works in: the one named, or the only one they have.
    pub fn pick(&self, wanted: Option<&str>) -> Result<Holding, Error> {
        let holdings = self.list_holdings();
        match wanted {
            Some(name) => holdings
                .into_iter()
                .find(|held| held.name == name || held.namespace == name)
                .ok_or_else(|| {
                    Error::Input(format!("you have no access to a tenant named `{name}`"))
                }),
            None => match holdings.as_slice() {
                [only] => Ok(only.clone()),
                [] => Err(Error::Refused("this sign-in reaches no tenant yet".into())),
                many => Err(Error::Input(format!(
                    "you reach several tenants, name one: {}",
                    many.iter()
                        .map(|held| held.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))),
            },
        }
    }

    /// True when the person's groups give them every organization of theirs whole, its first project included.
    pub fn holds_whole(&self) -> bool {
        let holdings = self.list_holdings();
        !holdings.is_empty() && holdings.iter().all(|held| held.role.is_some())
    }

    /// The person's tenants by organization, in the order of their names.
    fn list_holdings(&self) -> Vec<Holding> {
        let mut holdings: Vec<Holding> = Vec::new();
        for tenant in &self.tenants {
            let index = holdings
                .iter()
                .position(|held| held.namespace == tenant.home())
                .unwrap_or_else(|| {
                    holdings.push(Holding {
                        name: tenant.short_name().to_string(),
                        namespace: tenant.home().to_string(),
                        role: None,
                        projects: Vec::new(),
                    });
                    holdings.len() - 1
                });
            match tenant.project() {
                Some(project) => holdings[index]
                    .projects
                    .push((project.to_string(), tenant.role)),
                None => holdings[index].role = Some(tenant.role),
            }
        }
        holdings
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
        let person = make_person(&["tenant-customers-acme-admin"]);
        assert_eq!(
            person.pick(None).map(|held| held.namespace).ok(),
            Some("tenant-customers-acme".into())
        );
        assert!(person.pick(Some("acme")).is_ok());
        assert!(person.pick(Some("tenant-customers-acme")).is_ok());
        assert!(person.pick(Some("globex")).is_err());
        assert!(make_person(&[]).pick(None).is_err());
    }

    #[test]
    fn a_role_in_the_organization_holds_in_every_project() {
        let held = make_person(&[
            "tenant-customers-acme-view",
            "tenant-customers-acme-shop-admin",
        ])
        .pick(None)
        .unwrap();
        assert_eq!(held.default_project().unwrap(), None);
        assert!(make_person(&["tenant-customers-acme-view"]).holds_whole());
        assert_eq!(held.role_in(None), Some(Role::View));
        assert_eq!(held.role_in(Some("blog")), Some(Role::View));
        assert_eq!(held.role_in(Some("shop")), Some(Role::Admin));
    }

    #[test]
    fn projects_alone_belong_to_their_organization_and_reach_nothing_else() {
        let held = make_person(&[
            "tenant-customers-acme-shop-admin",
            "tenant-customers-acme-blog-view",
        ])
        .pick(Some("acme"))
        .unwrap();
        assert_eq!(held.name, "acme");
        assert_eq!(held.namespace, "tenant-customers-acme");
        assert_eq!(held.role_in(Some("shop")), Some(Role::Admin));
        assert_eq!(held.role_in(Some("blog")), Some(Role::View));
        assert_eq!(held.role_in(Some("art")), None);
        assert_eq!(held.role_in(None), None);
        let question = held.default_project().unwrap_err().to_string();
        assert!(question.contains("blog, shop"), "{question}");

        let only = make_person(&["tenant-customers-acme-shop-view"])
            .pick(None)
            .unwrap();
        assert_eq!(only.default_project().unwrap(), Some("shop"));
    }

    #[test]
    fn two_organizations_are_told_apart_by_their_own_names() {
        let person = make_person(&[
            "tenant-customers-acme-shop-view",
            "tenant-customers-globex-shop-admin",
        ]);
        let question = person.pick(None).unwrap_err().to_string();
        assert!(question.contains("acme, globex"), "{question}");
        // A project's name is no organization's.
        assert!(person.pick(Some("shop")).is_err());
        assert!(!person.holds_whole());
        assert!(
            !make_person(&[
                "tenant-customers-acme-view",
                "tenant-customers-globex-shop-admin"
            ])
            .holds_whole()
        );
        assert!(!make_person(&[]).holds_whole());
    }

    fn make_person(names: &[&str]) -> Person {
        Person {
            subject: "1".into(),
            username: "rc-1".into(),
            email: None,
            name: None,
            tenants: tenants_from_groups(&groups(names)),
        }
    }

    const ID: &str = "rc-0b6f3c1e-2d4a-4f8b-9c7e-5a1d3e2f4b6c";

    /// The realm roles the identity sync gives a customer, and so what a customer's token names.
    const ROLES: [&str; 2] = [CUSTOMER_ROLE, "offline_access"];

    fn make_claims(username: &str, roles: &[&str], names: &[&str]) -> Claims {
        Claims {
            sub: "person-1".into(),
            preferred_username: username.into(),
            groups: groups(names),
            realm_access: RealmAccess {
                roles: groups(roles),
            },
            ..Claims::default()
        }
    }

    fn reject(claims: Claims) -> Option<Rejection> {
        Customer::check(claims).err()
    }

    #[test]
    fn a_customer_passes() {
        let customer =
            Customer::check(make_claims(ID, &ROLES, &["/tenant-customers-acme-admin"])).unwrap();
        let person = Person::from_customer(&customer);
        assert_eq!(person.username, ID);
        assert_eq!(person.tenants[0].namespace, "tenant-customers-acme");
    }

    #[test]
    fn a_customer_in_a_nested_tenant_passes() {
        let customer = Customer::check(make_claims(
            ID,
            &ROLES,
            &[
                "tenant-customers-acme-view",
                "/tenant-customers-acme-staging-admin",
                "tenant-customers-acme2-staging-super-admin",
            ],
        ))
        .unwrap();
        let tenants = Person::from_customer(&customer).tenants;
        assert_eq!(tenants.len(), 3);
        assert_eq!(tenants[1].namespace, "tenant-customers-acme-staging");
        assert_eq!(tenants[2].role, Role::SuperAdmin);
    }

    #[test]
    fn a_customer_with_no_tenant_yet_passes() {
        assert!(Customer::check(make_claims(ID, &ROLES, &[])).is_ok());
    }

    #[test]
    fn a_root_tenant_admin_is_refused() {
        let admin = make_claims("owner", &["default-roles-cozy"], &["tenant-root-admin"]);
        assert_eq!(reject(admin), Some(Rejection::Username));
        for group in [
            "tenant-root-view",
            "tenant-root-use",
            "/tenant-root-admin",
            "tenant-root-super-admin",
        ] {
            let inside = make_claims(ID, &ROLES, &["tenant-customers-acme-admin", group]);
            assert_eq!(reject(inside), Some(Rejection::Group), "{group}");
        }
    }

    #[test]
    fn a_cluster_admin_is_refused() {
        let admin = make_claims("operator", &[], &["cozystack-cluster-admin"]);
        assert_eq!(reject(admin), Some(Rejection::Username));
        let inside = make_claims(ID, &ROLES, &["/cozystack-cluster-admin"]);
        assert_eq!(reject(inside), Some(Rejection::Group));
    }

    #[test]
    fn the_parent_of_all_customers_is_refused() {
        for group in [
            "tenant-customers-view",
            "tenant-customers-use",
            "/tenant-customers-admin",
            "tenant-customers-super-admin",
        ] {
            let inside = make_claims(ID, &ROLES, &["tenant-customers-acme-admin", group]);
            assert_eq!(reject(inside), Some(Rejection::Group), "{group}");
        }
    }

    #[test]
    fn any_tenant_outside_customers_is_refused() {
        for group in [
            "tenant-other-admin",
            "tenant-other-view",
            "tenant-customersacme-admin",
            "tenant-customers--admin",
            "tenant-customers-Acme-admin",
            "tenant-customers-1acme-admin",
            "tenant-customers-acme-owner",
            "tenant-customers-acme",
            "something-else",
            "",
        ] {
            let inside = make_claims(ID, &ROLES, &[group]);
            assert_eq!(reject(inside), Some(Rejection::Group), "{group:?}");
        }
    }

    #[test]
    fn a_hand_made_user_is_refused() {
        let plain = make_claims("alice", &[], &["tenant-customers-acme-admin"]);
        assert_eq!(reject(plain), Some(Rejection::Username));
        let named = make_claims(ID, &[], &["tenant-customers-acme-admin"]);
        assert_eq!(reject(named), Some(Rejection::Role));
        let granted = make_claims("alice", &ROLES, &[]);
        assert_eq!(reject(granted), Some(Rejection::Username));
    }

    #[test]
    fn only_rc_and_a_lower_case_uuid_is_a_customer_name() {
        assert!(is_customer_name(ID));
        for name in [
            "rc-acme",
            "rc-0B6F3C1E-2D4A-4F8B-9C7E-5A1D3E2F4B6C",
            "rc-0b6f3c1e2d4a4f8b9c7e5a1d3e2f4b6c",
            "rc-0b6f3c1e-2d4a-4f8b-9c7e-5a1d3e2f4b6c-x",
            "xrc-0b6f3c1e-2d4a-4f8b-9c7e-5a1d3e2f4b6c",
            "0b6f3c1e-2d4a-4f8b-9c7e-5a1d3e2f4b6c",
            "",
        ] {
            assert!(!is_customer_name(name), "{name}");
        }
    }

    #[test]
    fn the_refusal_names_nothing_internal() {
        let text = Rejection::Group.to_string();
        assert!(text.contains("can't be used with agents"));
        for word in [
            "rc-",
            "role",
            "group",
            "root",
            "admin",
            "realm",
            CUSTOMER_ROLE,
        ] {
            assert!(!text.contains(word), "{word}");
        }
    }

    #[test]
    fn reads_claims_of_an_unsigned_token() {
        let payload = URL_SAFE_NO_PAD.encode(br#"{"sub":"abc","preferred_username":"rc-abc","groups":["tenant-customers-acme-admin"],"realm_access":{"roles":["remixcloud-customer","offline_access"]},"exp":10}"#);
        let claims = read_claims(&format!("e30.{payload}.sig")).unwrap_or_default();
        assert_eq!(claims.preferred_username, "rc-abc");
        assert_eq!(claims.groups.len(), 1);
        assert_eq!(claims.realm_access.roles, ROLES);
    }
}
