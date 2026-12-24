//! The tools that list and make an organization's projects. The portal keeps the list, so a
//! person gets the projects they may see, whichever groups they hold in the cluster.

use serde_json::{Map, Value, json};

use super::portal::{pick, read_organizations};
use super::specs::{InProject, ListProjects, NewProject};
use super::{Session, parse};
use crate::Error;
use crate::portal::explain;

/// What an agent does with a project's name.
const NEXT: &str =
    "Pass a project's name as `project` to the app tools. Leave it out for the first project.";

/// The same for a person who reaches only the projects someone chose for them, never the first one.
const NEXT_CHOSEN: &str = "Pass a project's name as `project` to the app tools. This person reaches only these projects, so always name one. With `access` view they look and change nothing.";

pub async fn list_projects(session: &Session, input: Value) -> Result<Value, Error> {
    let args: ListProjects = parse(input)?;
    let (organization, view) = find_projects(session, args).await?;
    let projects = read_list(&view["projects"]);
    let room = &view["room"];
    let refusal = room["refusal"].as_str();
    let new_project = if room.is_null() {
        Value::Null
    } else {
        json!({
            "possible": refusal.is_none(),
            "why_not": refusal.map(|code| explain(code).unwrap_or(code)),
            "left": read_sizes(&room["most"]["plain"]),
        })
    };
    Ok(json!({
        "organization": organization,
        "tenant": read_tenant(&view),
        "projects": projects.iter().map(brief).collect::<Vec<_>>(),
        "new_project": new_project,
        "next": if read_main(&view).is_null() && !projects.is_empty() { NEXT_CHOSEN } else { NEXT },
    }))
}

pub async fn create_project(session: &Session, input: Value) -> Result<Value, Error> {
    let args: NewProject = parse(input)?;
    check_name(&args.name)?;
    let organization = pick(session, args.organization.clone()).await?;
    let made = session
        .portal
        .create_project(&organization, &write_body(&args))
        .await?;
    let mut answer = brief(&made["project"]);
    answer["organization"] = json!(organization);
    answer["left"] = read_sizes(&made["room"]["most"]["plain"]);
    answer["largest_web_image_disk_gb"] = made["webImageGib"].clone();
    answer["next"] = json!(
        "It is ready in about a minute; list_projects says when. Then pass its name as `project` to the app tools. Importing an image from the web takes about three times the disk's size for a moment, so largest_web_image_disk_gb is the largest such disk it holds now. For a larger one, a person raises the project's disk limit in the panel."
    );
    Ok(answer)
}

/// A project a call names: its organization, and its ID unless it is the first one.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Place {
    pub organization: String,
    pub project: Option<String>,
}

/// The project a call means: the one it names, or the one to work in when it names none. That is the first one,
/// which needs no list, unless the call picks its organization by name or the person may not reach the first.
pub(super) async fn place(session: &Session, args: InProject) -> Result<Place, Error> {
    let wanted = args
        .project
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    if wanted.is_none() && args.tenant.is_none() && session.person.holds_whole() {
        let organization = pick(session, args.organization).await?;
        return Ok(Place {
            organization,
            project: None,
        });
    }
    let list = ListProjects {
        organization: args.organization,
        tenant: args.tenant,
    };
    let (organization, view) = find_projects(session, list).await?;
    let project = match wanted {
        Some(name) => find_id(&view, name)?,
        None => find_default(&view)?,
    };
    Ok(Place {
        organization,
        project,
    })
}

/// The ID of the project called `name`, or nothing when it is the first one.
fn find_id(view: &Value, name: &str) -> Result<Option<String>, Error> {
    let found = read_list(&view["projects"])
        .iter()
        .find(|project| project["name"] == name);
    match found {
        Some(project) if project["main"] == true => Ok(None),
        Some(project) => Ok(project["id"].as_str().map(str::to_string)),
        None => Err(Error::Input(format!(
            "there is no project `{name}` here; list_projects names them"
        ))),
    }
}

/// The ID of the project to work in when a call names none: nothing for the first one, or the only one the
/// person reaches. Several without the first need a name.
fn find_default(view: &Value) -> Result<Option<String>, Error> {
    let projects = read_list(&view["projects"]);
    if projects.is_empty() || !read_main(view).is_null() {
        return Ok(None);
    }
    if let [only] = projects {
        return Ok(only["id"].as_str().map(str::to_string));
    }
    let names: Vec<&str> = projects
        .iter()
        .filter_map(|project| project["name"].as_str())
        .collect();
    Err(Error::Input(format!(
        "you reach several projects of {}, name one as `project`: {}",
        read_tenant(view).as_str().unwrap_or("this organization"),
        names.join(", ")
    )))
}

/// How a call names the organization whose projects it wants.
#[derive(Debug, PartialEq)]
enum Wanted {
    /// Its ID, or nothing for the only one the person belongs to.
    Organization(Option<String>),
    /// Its main project's name.
    Tenant(String),
}

/// What the call itself names comes before the session's defaults, and an ID before a name.
fn choose(args: ListProjects, organization: Option<&str>, tenant: Option<&str>) -> Wanted {
    let named = |id: Option<String>, name: Option<String>| match (id, name) {
        (None, Some(name)) => Some(Wanted::Tenant(name)),
        (None, None) => None,
        (id, _) => Some(Wanted::Organization(id)),
    };
    named(args.organization, args.tenant)
        .or_else(|| named(organization.map(str::to_string), tenant.map(str::to_string)))
        .unwrap_or(Wanted::Organization(None))
}

/// The projects of the organization a call means, with its ID.
async fn find_projects(session: &Session, args: ListProjects) -> Result<(String, Value), Error> {
    let wanted = choose(
        args,
        session.organization.as_deref(),
        session.tenant.as_deref(),
    );
    let tenant = match wanted {
        Wanted::Tenant(tenant) => tenant,
        Wanted::Organization(id) => {
            let organization = pick(session, id).await?;
            let view = session.portal.projects(&organization).await?;
            return Ok((organization, view));
        }
    };
    for organization in read_organizations(session).await? {
        match session.portal.projects(&organization).await {
            Ok(view) if belongs_to(&view, &tenant) => return Ok((organization, view)),
            Ok(_) => {}
            Err(error) if error.is_forbidden() => {}
            Err(error) => return Err(error),
        }
    }
    Err(Error::Input(format!(
        "you have no access to an organization whose first project is `{tenant}`"
    )))
}

/// True when `tenant` names the organization of `view`, by its first project's name or its namespace.
fn belongs_to(view: &Value, tenant: &str) -> bool {
    read_tenant(view)
        .as_str()
        .is_some_and(|name| tenant.rsplit('-').next() == Some(name))
}

/// The organization's name in the cluster, which its first project has too. A person who doesn't reach
/// that one still sees the name in every address, `shop.acme.<zone>`. Null while there is no project.
fn read_tenant(view: &Value) -> Value {
    let main = read_main(view);
    if !main.is_null() {
        return main;
    }
    read_list(&view["projects"])
        .first()
        .and_then(|project| project["address"].as_str()?.split('.').nth(1))
        .map(|name| json!(name))
        .unwrap_or_default()
}

/// The main project's name, or null before the organization ordered.
fn read_main(view: &Value) -> Value {
    read_list(&view["projects"])
        .iter()
        .find(|project| project["main"] == true)
        .map(|project| project["name"].clone())
        .unwrap_or_default()
}

fn read_list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

/// One project as an agent reads it.
fn brief(project: &Value) -> Value {
    let change = &project["change"];
    json!({
        "project": project["name"],
        "first": project["main"],
        "ready": project["phase"] == "ready",
        "state": project["phase"],
        "address": project["address"],
        "limits": read_limits(&project["limits"]),
        "new_limits": if change.is_null() { Value::Null } else { json!({ "limits": read_limits(&change["limits"]), "state": change["state"] }) },
        "message": describe_trouble(project),
        "access": project["access"],
    })
}

/// Limits under the names the tools use, with whether they hold an own cluster.
fn read_limits(limits: &Value) -> Value {
    let mut sizes = read_sizes(limits);
    sizes["cluster"] = limits["cluster"].clone();
    sizes
}

/// What is wrong with a project's limits, in words an agent can pass on, or nothing.
fn describe_trouble(project: &Value) -> Option<&'static str> {
    match (
        project["phase"].as_str(),
        project["change"]["state"].as_str(),
    ) {
        (Some("refused"), _) => Some(
            "not made yet: its limits don't fit what the first project leaves now; a person sets smaller ones in the panel, or frees some room",
        ),
        (_, Some("refused")) => Some(
            "its new limits don't fit what the first project leaves now, so it keeps the ones it has; a person sets others in the panel, or frees some room",
        ),
        (Some("failed"), _) | (_, Some("failed")) => {
            Some("something went wrong on RemixCloud's side; the person writes to us")
        }
        _ => None,
    }
}

/// Limits under the names the tools use, or null when the portal gives none.
fn read_sizes(sizes: &Value) -> Value {
    if sizes.is_null() {
        return Value::Null;
    }
    json!({ "cpu": sizes["cpu"], "memory_gb": sizes["memoryGib"], "disk_gb": sizes["storageGib"] })
}

/// The portal's body for a new project, with only the limits the person gave.
fn write_body(args: &NewProject) -> Value {
    let limits = [
        ("cpu", args.cpu.map(Value::from)),
        ("memoryGib", args.memory_gb.map(Value::from)),
        ("storageGib", args.disk_gb.map(Value::from)),
        ("cluster", args.cluster.map(Value::from)),
    ];
    let mut body = Map::from_iter([("name".to_string(), json!(args.name))]);
    body.extend(
        limits
            .into_iter()
            .filter_map(|(key, value)| Some((key.to_string(), value?))),
    );
    Value::Object(body)
}

/// Checks a project's name as the portal does: 3 to 20 lower case letters and digits, starting with a letter.
fn check_name(name: &str) -> Result<(), Error> {
    let fine = (3..=20).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    if fine {
        Ok(())
    } else {
        Err(Error::Input(
            "a project name has 3 to 20 lower case letters and digits, starting with a letter"
                .into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_view() -> Value {
        json!({ "projects": [
            { "name": "acme", "main": true, "address": "acme.example.net", "phase": "ready", "access": "admin",
              "limits": { "cpu": 16, "memoryGib": 32, "storageGib": 100, "cluster": false, "website": false } },
            { "name": "shop", "main": false, "address": "shop.acme.example.net", "phase": "pending", "access": "admin",
              "limits": { "cpu": 4, "memoryGib": 8, "storageGib": 25, "cluster": false, "website": false } },
        ], "room": null })
    }

    #[test]
    fn a_project_reads_in_the_tools_own_words() {
        let shop = brief(&make_view()["projects"][1]);
        assert_eq!(
            shop,
            json!({
                "project": "shop", "first": false, "ready": false, "state": "pending", "address": "shop.acme.example.net",
                "limits": { "cpu": 4, "memory_gb": 8, "disk_gb": 25, "cluster": false }, "new_limits": null, "message": null, "access": "admin",
            })
        );
    }

    #[test]
    fn limits_that_do_not_fit_say_so_beside_the_ones_that_apply() {
        let mut shop = make_view()["projects"][1].clone();
        shop["phase"] = json!("ready");
        shop["change"] = json!({ "state": "refused", "limits": { "cpu": 9, "memoryGib": 8, "storageGib": 25, "cluster": false } });
        let seen = brief(&shop);
        assert_eq!(seen["ready"], true);
        assert_eq!(seen["limits"]["cpu"], 4);
        assert_eq!(seen["new_limits"]["limits"]["cpu"], 9);
        assert!(
            seen["message"]
                .as_str()
                .unwrap()
                .contains("keeps the ones it has")
        );
    }

    #[test]
    fn what_a_call_names_comes_before_the_defaults() {
        let named = |organization: Option<&str>, tenant: Option<&str>| ListProjects {
            organization: organization.map(str::to_string),
            tenant: tenant.map(str::to_string),
        };
        let by_name = |name: &str| Wanted::Tenant(name.into());
        let by_id = |id: &str| Wanted::Organization(Some(id.into()));
        assert_eq!(
            choose(named(None, Some("acme")), Some("org-9"), None),
            by_name("acme")
        );
        assert_eq!(
            choose(named(Some("org-1"), Some("acme")), Some("org-9"), None),
            by_id("org-1")
        );
        assert_eq!(
            choose(named(None, None), Some("org-9"), Some("acme")),
            by_id("org-9")
        );
        assert_eq!(
            choose(named(None, None), None, Some("acme")),
            by_name("acme")
        );
        assert_eq!(
            choose(named(None, None), None, None),
            Wanted::Organization(None)
        );
    }

    #[test]
    fn the_main_project_is_found_by_its_name_or_its_namespace() {
        assert_eq!(read_main(&make_view()), "acme");
        assert_eq!(read_main(&json!({ "projects": [] })), Value::Null);
        assert!(belongs_to(&make_view(), "acme"));
        assert!(belongs_to(&make_view(), "tenant-customers-acme"));
        assert!(!belongs_to(&make_view(), "shop"));
    }

    #[test]
    fn a_call_without_a_project_means_the_first_or_the_only_one() {
        let project = |id: &str, name: &str| json!({ "id": id, "name": name, "main": false, "address": format!("{name}.acme.example.net") });
        let view = |projects: Vec<Value>| json!({ "projects": projects });
        assert_eq!(find_default(&make_view()).unwrap(), None);
        assert_eq!(find_default(&view(vec![])).unwrap(), None);
        let only = view(vec![project("id-7", "shop")]);
        assert_eq!(find_default(&only).unwrap().as_deref(), Some("id-7"));
        let several = view(vec![project("id-7", "blog"), project("id-8", "shop")]);
        let question = find_default(&several).unwrap_err().to_string();
        assert!(question.contains("of acme"), "{question}");
        assert!(question.contains("blog, shop"), "{question}");
    }

    #[test]
    fn projects_without_the_first_one_still_name_their_organization() {
        let chosen = json!({ "projects": [make_view()["projects"][1]], "room": null });
        assert_eq!(read_main(&chosen), Value::Null);
        assert_eq!(read_tenant(&chosen), "acme");
        assert!(belongs_to(&chosen, "acme"));
        assert!(!belongs_to(&chosen, "shop"));
        assert_eq!(read_tenant(&json!({ "projects": [] })), Value::Null);
    }

    #[test]
    fn a_project_is_named_by_its_id_and_the_first_one_by_none() {
        let mut view = make_view();
        view["projects"][0]["id"] = json!("id-1");
        view["projects"][1]["id"] = json!("id-2");
        assert_eq!(find_id(&view, "acme").unwrap(), None);
        assert_eq!(find_id(&view, "shop").unwrap().as_deref(), Some("id-2"));
        let missing = find_id(&view, "staging").unwrap_err().to_string();
        assert!(missing.contains("no project `staging`"), "{missing}");
    }

    #[test]
    fn a_new_project_sends_only_the_limits_given() {
        let plain: NewProject = parse(json!({ "name": "shop" })).unwrap();
        assert_eq!(write_body(&plain), json!({ "name": "shop" }));
        let sized: NewProject =
            parse(json!({ "name": "shop", "cpu": 2, "memory_gb": 4, "cluster": false })).unwrap();
        assert_eq!(
            write_body(&sized),
            json!({ "name": "shop", "cpu": 2, "memoryGib": 4, "cluster": false })
        );
    }

    #[test]
    fn project_names() {
        assert!(check_name("shop2").is_ok());
        for bad in ["", "ab", "Shop", "my-shop", "2shop", &"a".repeat(21)] {
            assert!(check_name(bad).is_err(), "{bad}");
        }
    }
}
