//! The tools that reach the portal API, and `whoami`.

use serde_json::{Value, json};

use super::projects::{Place, place};
use super::specs::{AddDomain, InOrganization, InProject, RemoveDomain};
use super::{Session, parse};
use crate::Error;
use crate::names::{check_host, check_organization};

pub async fn whoami(session: &Session) -> Result<Value, Error> {
    let person = &session.person;
    let organizations = match session.portal.organizations().await {
        Ok(found) => found,
        Err(Error::NotAvailable { .. }) => Value::Null,
        Err(error) => json!({ "error": error.to_string() }),
    };
    let token = match session.portal.current_token().await {
        Ok(found) => found,
        Err(_) => Value::Null,
    };
    Ok(json!({
        "token": token,
        "person": { "username": person.username, "email": person.email, "name": person.name },
        "tenants": person.tenants.iter().map(|tenant| json!({ "tenant": tenant.short_name(), "project": tenant.project(), "namespace": tenant.namespace, "role": tenant.role })).collect::<Vec<_>>(),
        "organizations": organizations,
    }))
}

pub async fn deploy_status(session: &Session, input: Value) -> Result<Value, Error> {
    let args: InProject = parse(input)?;
    let Place {
        organization,
        project,
    } = place(session, args).await?;
    match project {
        Some(project) => session.portal.project_git(&organization, &project).await,
        None => session.portal.git(&organization).await,
    }
}

pub async fn connect_repo(session: &Session, input: Value) -> Result<Value, Error> {
    let args: InProject = parse(input)?;
    let link = match place(session, args).await {
        Ok(place) => session.portal.panel_link(&connect_page(&place)),
        Err(Error::NotAvailable { .. }) => session.portal.panel_link(""),
        Err(error) => return Err(error),
    };
    Ok(json!({
        "link": link,
        "next": "Give the person this link. In the browser they install the RemixCloud GitHub App on the repo, then pick the repo, the branch and the folder (deploy by default). After that, files in that folder deploy on every push.",
    }))
}

/// The panel page that connects a repo to a project.
fn connect_page(place: &Place) -> String {
    let organization = &place.organization;
    match &place.project {
        Some(project) => format!("orgs/{organization}/projects/{project}/github"),
        None => format!("orgs/{organization}/tenant/github"),
    }
}

pub async fn list_domains(session: &Session, input: Value) -> Result<Value, Error> {
    let organization = organization(session, input).await?;
    session.portal.domains(&organization).await
}

pub async fn add_domain(session: &Session, input: Value) -> Result<Value, Error> {
    let args: AddDomain = parse(input)?;
    let organization = pick(session, args.organization.clone()).await?;
    let host = args.host.trim().to_lowercase();
    check_host(&host)?;
    let body = json!({ "host": host, "target": args.target, "to": args.to, "way": args.way });
    session.portal.add_domain(&organization, &body).await
}

pub async fn remove_domain(session: &Session, input: Value) -> Result<Value, Error> {
    let args: RemoveDomain = parse(input)?;
    if args.confirm_host != args.host {
        return Err(Error::Refused(
            "confirm_host must repeat the domain exactly; ask the person to confirm".into(),
        ));
    }
    let organization = pick(session, args.organization.clone()).await?;
    session
        .portal
        .remove_domain(&organization, &args.host.to_lowercase())
        .await
}

pub async fn list_people(session: &Session, input: Value) -> Result<Value, Error> {
    let organization = organization(session, input).await?;
    session.portal.people(&organization).await
}

pub async fn usage(session: &Session, input: Value) -> Result<Value, Error> {
    let organization = organization(session, input).await?;
    session.portal.usage(&organization).await
}

pub async fn list_invoices(session: &Session, input: Value) -> Result<Value, Error> {
    let organization = organization(session, input).await?;
    session.portal.invoices(&organization).await
}

/// The organization a call works in, from its input.
async fn organization(session: &Session, input: Value) -> Result<String, Error> {
    let args: InOrganization = parse(input)?;
    pick(session, args.organization).await
}

/// The organization named, the session's default, or the only one the person belongs to.
pub(super) async fn pick(session: &Session, wanted: Option<String>) -> Result<String, Error> {
    let organization = find(session, wanted).await?;
    check_organization(&organization)?;
    Ok(organization)
}

/// The organization named, the session's default, or the only one the person belongs to, unchecked.
async fn find(session: &Session, wanted: Option<String>) -> Result<String, Error> {
    if let Some(organization) = wanted.or_else(|| session.organization.clone()) {
        return Ok(organization);
    }
    let ids = read_organizations(session).await?;
    match ids.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(Error::Refused(
            "this sign-in belongs to no organization yet".into(),
        )),
        _ => Err(Error::Input(format!(
            "you belong to several organizations; pass organization, one of: {}",
            ids.join(", ")
        ))),
    }
}

/// The IDs of the organizations the person or token reaches.
pub(super) async fn read_organizations(session: &Session) -> Result<Vec<String>, Error> {
    let found = session.portal.organizations().await?;
    let list = found.get("organizations").unwrap_or(&found);
    Ok(list
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|organization| organization["id"].as_str().map(str::to_string))
        .collect())
}
