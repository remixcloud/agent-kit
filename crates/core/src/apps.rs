//! The CozyStack apps API, called with the person's own token.

use reqwest::{Method, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::OnceCell;
use url::Url;

use crate::Error;
use crate::app::App;
use crate::names::{address, check_app};

/// The API group of every CozyStack app.
const API_GROUP: &str = "apps.cozystack.io";

/// The version of that API group.
const API_RELEASE: &str = "v1alpha1";

/// One kind of app the apps API serves, from its discovery document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kind {
    pub kind: String,
    pub plural: String,
    pub singular: String,
    pub verbs: Vec<String>,
}

impl Kind {
    /// True when the name a person or agent typed means this kind.
    pub fn matches(&self, name: &str) -> bool {
        let name = name.trim();
        self.kind.eq_ignore_ascii_case(name)
            || self.plural.eq_ignore_ascii_case(name)
            || self.singular.eq_ignore_ascii_case(name)
    }

    /// The prefix CozyStack gives this kind's releases, `postgres-` for Postgres.
    pub fn release_prefix(&self) -> String {
        match self.kind.as_str() {
            "VMInstance" => "vm-instance-".into(),
            "VMDisk" => "vm-disk-".into(),
            _ => format!("{}-", self.singular),
        }
    }
}

/// The answer to a write: the object the server returned and its warnings.
#[derive(Debug, Clone)]
pub struct Written {
    pub object: Value,
    pub warnings: Vec<String>,
}

/// What a server's power button can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Power {
    Start,
    Stop,
    Restart,
}

impl Power {
    fn verb(self) -> &'static str {
        match self {
            Power::Start => "start",
            Power::Stop => "stop",
            Power::Restart => "restart",
        }
    }
}

/// A client of the apps API in one tenant namespace.
#[derive(Debug)]
pub struct AppsClient {
    http: reqwest::Client,
    base: Url,
    token: String,
    namespace: String,
    kinds: OnceCell<Vec<Kind>>,
}

impl AppsClient {
    /// A client for `namespace` at `base`, sending `token` as the bearer.
    pub fn new(http: reqwest::Client, base: Url, token: String, namespace: String) -> Self {
        Self {
            http,
            base,
            token,
            namespace,
            kinds: OnceCell::new(),
        }
    }

    /// The namespace this client works in.
    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    /// Every kind of app the apps API serves, read once per client.
    pub async fn kinds(&self) -> Result<&[Kind], Error> {
        let kinds = self.kinds.get_or_try_init(|| self.read_kinds()).await?;
        Ok(kinds.as_slice())
    }

    /// The kind a name means, `postgres`, `Postgres` or `postgreses` alike.
    pub async fn find_kind(&self, name: &str) -> Result<Kind, Error> {
        let kinds = self.kinds().await?;
        kinds
            .iter()
            .find(|kind| kind.matches(name))
            .cloned()
            .ok_or_else(|| {
                Error::Input(format!(
                    "there is no app kind `{name}`; list_kinds names them"
                ))
            })
    }

    /// The JSON schema of a kind's settings, or nothing when this person may not read it.
    pub async fn schema(&self, kind: &Kind) -> Result<Option<Value>, Error> {
        let path = [
            "apis",
            "cozystack.io",
            "v1alpha1",
            "applicationdefinitions",
            kind.singular.as_str(),
        ];
        let definition = match self.read(Method::GET, &path).await {
            Ok(definition) => definition,
            Err(error) if error.is_forbidden() || error.is_missing() => return Ok(None),
            Err(error) => return Err(error),
        };
        let text = definition
            .pointer("/spec/application/openAPISchema")
            .and_then(Value::as_str);
        Ok(match text {
            Some(text) => Some(serde_json::from_str(text)?),
            None => None,
        })
    }

    /// Every app of one kind in the namespace.
    pub async fn list(&self, kind: &Kind) -> Result<Vec<App>, Error> {
        let list = self.read(Method::GET, &self.collection(kind)).await?;
        let items = list
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(items
            .iter()
            .map(|item| {
                let mut app = App::from_object(item);
                if app.kind.is_empty() {
                    app.kind = kind.kind.clone();
                }
                app
            })
            .collect())
    }

    /// Every app of every kind, skipping kinds this person may not list.
    pub async fn list_all(&self) -> Result<Vec<App>, Error> {
        let kinds = self.kinds().await?;
        let listable: Vec<&Kind> = kinds
            .iter()
            .filter(|kind| kind.verbs.iter().any(|verb| verb == "list"))
            .collect();
        let lists = futures::future::join_all(listable.iter().map(|kind| self.list(kind))).await;
        let mut apps = Vec::new();
        for list in lists {
            match list {
                Ok(found) => apps.extend(found),
                Err(error) if error.is_forbidden() || error.is_missing() => {}
                Err(error) => return Err(error),
            }
        }
        apps.sort_by(|left, right| {
            (left.kind.as_str(), left.name.as_str())
                .cmp(&(right.kind.as_str(), right.name.as_str()))
        });
        Ok(apps)
    }

    /// One app, or nothing when it does not exist.
    pub async fn get(&self, kind: &Kind, name: &str) -> Result<Option<App>, Error> {
        check_app(name)?;
        match self.read(Method::GET, &self.item(kind, name)).await {
            Ok(object) => Ok(Some(App::from_object(&object))),
            Err(error) if error.is_missing() => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Creates an app, or only checks the create when `dry_run` is true.
    pub async fn create(
        &self,
        kind: &Kind,
        object: &Value,
        dry_run: bool,
    ) -> Result<Written, Error> {
        let request = self
            .request(Method::POST, &self.collection(kind), dry_run)?
            .json(object);
        self.write(request).await
    }

    /// Replaces an app's settings, or only checks the change when `dry_run` is true.
    pub async fn replace(
        &self,
        kind: &Kind,
        name: &str,
        object: &Value,
        dry_run: bool,
    ) -> Result<Written, Error> {
        check_app(name)?;
        let request = self
            .request(Method::PUT, &self.item(kind, name), dry_run)?
            .json(object);
        self.write(request).await
    }

    /// Deletes an app. Its data goes with it.
    pub async fn delete(&self, kind: &Kind, name: &str) -> Result<(), Error> {
        check_app(name)?;
        let request = self.request(Method::DELETE, &self.item(kind, name), false)?;
        self.write(request).await.map(|_| ())
    }

    /// Starts, stops or restarts the virtual machine of a VMInstance app.
    pub async fn power(&self, server: &str, power: Power) -> Result<(), Error> {
        check_app(server)?;
        let machine = format!("vm-instance-{server}");
        let path = [
            "apis",
            "subresources.kubevirt.io",
            "v1",
            "namespaces",
            self.namespace.as_str(),
            "virtualmachines",
            machine.as_str(),
            power.verb(),
        ];
        let request = self
            .request(Method::PUT, &path, false)?
            .json(&serde_json::json!({}));
        self.write(request).await.map(|_| ())
    }

    /// Reads the discovery document of the apps API.
    async fn read_kinds(&self) -> Result<Vec<Kind>, Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Resource {
            name: String,
            #[serde(default)]
            singular_name: String,
            kind: String,
            #[serde(default)]
            verbs: Vec<String>,
        }
        #[derive(Deserialize)]
        struct Discovery {
            resources: Vec<Resource>,
        }
        let document: Discovery = serde_json::from_value(
            self.read(Method::GET, &["apis", API_GROUP, API_RELEASE])
                .await?,
        )?;
        let mut kinds: Vec<Kind> = document
            .resources
            .into_iter()
            .filter(|resource| !resource.name.contains('/'))
            .map(|resource| Kind {
                singular: if resource.singular_name.is_empty() {
                    resource.kind.to_lowercase()
                } else {
                    resource.singular_name
                },
                kind: resource.kind,
                plural: resource.name,
                verbs: resource.verbs,
            })
            .collect();
        kinds.sort_by(|left, right| left.kind.cmp(&right.kind));
        Ok(kinds)
    }

    /// The path of a kind's collection in this namespace.
    fn collection<'kind>(&'kind self, kind: &'kind Kind) -> [&'kind str; 6] {
        [
            "apis",
            API_GROUP,
            API_RELEASE,
            "namespaces",
            self.namespace.as_str(),
            kind.plural.as_str(),
        ]
    }

    /// The path of one app, whose name was checked.
    fn item<'kind>(&'kind self, kind: &'kind Kind, name: &'kind str) -> [&'kind str; 7] {
        let [apis, group, release, namespaces, namespace, plural] = self.collection(kind);
        [apis, group, release, namespaces, namespace, plural, name]
    }

    /// A request to the path `segments` with the bearer token, and `dryRun=All` when asked.
    fn request(
        &self,
        method: Method,
        segments: &[&str],
        dry_run: bool,
    ) -> Result<RequestBuilder, Error> {
        let mut url = address(&self.base, segments)?;
        if dry_run {
            url.query_pairs_mut().append_pair("dryRun", "All");
        }
        Ok(self
            .http
            .request(method, url)
            .bearer_auth(&self.token)
            .header("Accept", "application/json"))
    }

    /// Sends a read and returns its JSON.
    async fn read(&self, method: Method, segments: &[&str]) -> Result<Value, Error> {
        let response = self.request(method, segments, false)?.send().await?;
        Ok(checked(response).await?.json().await?)
    }

    /// Sends a write and returns the object and the server's warnings.
    async fn write(&self, request: RequestBuilder) -> Result<Written, Error> {
        let response = checked(request.send().await?).await?;
        let warnings = response
            .headers()
            .get_all("warning")
            .iter()
            .filter_map(|value| value.to_str().ok())
            .map(clean_warning)
            .collect();
        let text = response.text().await?;
        let object = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text)?
        };
        Ok(Written { object, warnings })
    }
}

/// Turns an error answer into `Error::Api` with the Status object's message.
async fn checked(response: Response) -> Result<Response, Error> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let text = response.text().await.unwrap_or_default();
    let body: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let field = |name: &str| body.get(name).and_then(Value::as_str).map(str::to_string);
    Err(Error::Api {
        service: "the apps API",
        status: status.as_u16(),
        reason: field("reason")
            .unwrap_or_else(|| status.canonical_reason().unwrap_or("error").to_string()),
        rule: None,
        message: field("message").unwrap_or_else(|| text.chars().take(300).collect()),
    })
}

/// Strips the `299 - "..."` frame from a Warning header.
fn clean_warning(value: &str) -> String {
    let text = value.trim();
    let text = text.strip_prefix("299 - ").unwrap_or(text);
    text.trim_matches('"').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_kind_names() {
        let kind = Kind {
            kind: "Postgres".into(),
            plural: "postgreses".into(),
            singular: "postgres".into(),
            verbs: vec![],
        };
        assert!(kind.matches("postgres"));
        assert!(kind.matches("Postgreses"));
        assert!(!kind.matches("mariadb"));
        assert_eq!(kind.release_prefix(), "postgres-");
    }

    #[test]
    fn cleans_warnings() {
        assert_eq!(
            clean_warning(r#"299 - "storageClass is immutable""#),
            "storageClass is immutable"
        );
    }
}
