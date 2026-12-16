//! An app as the CozyStack apps API returns it, and which path manages it.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::{FLUX_LABEL, SOURCE_LABEL};

/// The API group and version of every CozyStack app.
pub const API_VERSION: &str = "apps.cozystack.io/v1alpha1";

/// Which path manages an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Flux applies it from the customer's repo. Change it in the repo.
    Repo,
    /// An agent applied it through the apps API.
    Direct,
    /// Someone made it in the dashboard.
    Dashboard,
}

impl Source {
    /// Reads the path from an app's labels.
    pub fn from_labels(labels: &Map<String, Value>) -> Self {
        if labels.contains_key(FLUX_LABEL) {
            return Source::Repo;
        }
        match labels.get(SOURCE_LABEL).and_then(Value::as_str) {
            Some("repo") => Source::Repo,
            Some("direct") => Source::Direct,
            _ => Source::Dashboard,
        }
    }

    /// The word for the label a file or a direct change writes.
    pub fn label(self) -> &'static str {
        match self {
            Source::Repo => "repo",
            Source::Direct => "direct",
            Source::Dashboard => "dashboard",
        }
    }
}

/// One condition of an app's status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Condition {
    #[serde(rename = "type")]
    pub kind: String,
    pub status: String,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

/// An app: its kind, name, labels, settings and status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct App {
    pub kind: String,
    pub name: String,
    pub namespace: String,
    pub labels: Map<String, Value>,
    pub resource_version: Option<String>,
    pub values: Value,
    pub conditions: Vec<Condition>,
    pub version: Option<String>,
}

impl App {
    /// Reads an object of the apps API.
    pub fn from_object(object: &Value) -> Self {
        let metadata = object.get("metadata");
        let text = |value: Option<&Value>| value.and_then(Value::as_str).map(str::to_string);
        let status = object.get("status");
        let conditions = status
            .and_then(|status| status.get("conditions"))
            .and_then(|conditions| serde_json::from_value(conditions.clone()).ok())
            .unwrap_or_default();
        Self {
            kind: text(object.get("kind")).unwrap_or_default(),
            name: text(metadata.and_then(|metadata| metadata.get("name"))).unwrap_or_default(),
            namespace: text(metadata.and_then(|metadata| metadata.get("namespace")))
                .unwrap_or_default(),
            labels: metadata
                .and_then(|metadata| metadata.get("labels"))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
            resource_version: text(metadata.and_then(|metadata| metadata.get("resourceVersion"))),
            values: object
                .get("spec")
                .cloned()
                .unwrap_or_else(|| Value::Object(Map::new())),
            conditions,
            version: text(status.and_then(|status| status.get("version")))
                .or_else(|| text(object.get("appVersion"))),
        }
    }

    /// Which path manages this app.
    pub fn source(&self) -> Source {
        Source::from_labels(&self.labels)
    }

    /// True once the app's Ready condition is true.
    pub fn ready(&self) -> bool {
        self.conditions
            .iter()
            .any(|condition| condition.kind == "Ready" && condition.status == "True")
    }

    /// The message of the Ready condition, or of the first condition that is not true.
    pub fn message(&self) -> Option<String> {
        let ready = self
            .conditions
            .iter()
            .find(|condition| condition.kind == "Ready");
        let failing = self
            .conditions
            .iter()
            .find(|condition| condition.status != "True");
        ready
            .or(failing)
            .and_then(|condition| condition.message.clone())
    }
}

/// Builds the object the apps API takes for a create or a replace.
pub fn build_object(
    kind: &str,
    name: &str,
    namespace: &str,
    labels: Map<String, Value>,
    resource_version: Option<&str>,
    values: &Value,
) -> Value {
    let mut metadata = Map::new();
    metadata.insert("name".into(), Value::String(name.into()));
    metadata.insert("namespace".into(), Value::String(namespace.into()));
    if !labels.is_empty() {
        metadata.insert("labels".into(), Value::Object(labels));
    }
    if let Some(version) = resource_version {
        metadata.insert("resourceVersion".into(), Value::String(version.into()));
    }
    let mut object = Map::new();
    object.insert("apiVersion".into(), Value::String(API_VERSION.into()));
    object.insert("kind".into(), Value::String(kind.into()));
    object.insert("metadata".into(), Value::Object(metadata));
    object.insert("spec".into(), values.clone());
    Value::Object(object)
}

/// Applies a JSON merge patch (RFC 7386): objects merge, `null` removes a key, anything else replaces.
pub fn merge(base: &Value, patch: &Value) -> Value {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            let mut merged = base.clone();
            for (key, value) in patch {
                if value.is_null() {
                    merged.remove(key);
                } else {
                    let next = merged
                        .get(key)
                        .map_or_else(|| strip_nulls(value), |old| merge(old, value));
                    merged.insert(key.clone(), next);
                }
            }
            Value::Object(merged)
        }
        (_, patch) => strip_nulls(patch),
    }
}

/// Drops `null` members from objects, as a merge patch does for new keys.
fn strip_nulls(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .filter(|(_, value)| !value.is_null())
                .map(|(key, value)| (key.clone(), strip_nulls(value)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A JSON text with keys sorted at every level, so two equal values hash the same.
pub fn canonical(value: &Value) -> String {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let members: Vec<String> = keys
                .into_iter()
                .map(|key| format!("{}:{}", Value::String(key.clone()), canonical(&map[key])))
                .collect();
            format!("{{{}}}", members.join(","))
        }
        Value::Array(items) => format!(
            "[{}]",
            items.iter().map(canonical).collect::<Vec<_>>().join(",")
        ),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tells_the_paths_apart() {
        let flux = json!({"kustomize.toolkit.fluxcd.io/name": "acme"});
        let direct = json!({"remixcloud.com/source": "direct"});
        assert_eq!(Source::from_labels(flux.as_object().unwrap()), Source::Repo);
        assert_eq!(
            Source::from_labels(direct.as_object().unwrap()),
            Source::Direct
        );
        assert_eq!(Source::from_labels(&Map::new()), Source::Dashboard);
    }

    #[test]
    fn merges_like_a_merge_patch() {
        let base = json!({"replicas": 2, "size": "10Gi", "users": {"app": {}}});
        let patch =
            json!({"size": "20Gi", "users": null, "databases": {"main": {"extensions": null}}});
        assert_eq!(
            merge(&base, &patch),
            json!({"replicas": 2, "size": "20Gi", "databases": {"main": {}}})
        );
    }

    #[test]
    fn canonical_text_ignores_key_order() {
        let left = json!({"b": 1, "a": {"y": [1, {"d": 2, "c": 3}], "x": "s"}});
        let right = json!({"a": {"x": "s", "y": [1, {"c": 3, "d": 2}]}, "b": 1});
        assert_eq!(canonical(&left), canonical(&right));
    }

    #[test]
    fn reads_an_object() {
        let app = App::from_object(&json!({
            "kind": "Postgres",
            "metadata": {"name": "main", "namespace": "tenant-customers-acme", "resourceVersion": "7"},
            "spec": {"replicas": 2},
            "status": {"conditions": [{"type": "Ready", "status": "True", "message": "ok"}], "version": "0.7.1"}
        }));
        assert!(app.ready());
        assert_eq!(app.source(), Source::Dashboard);
        assert_eq!(app.resource_version.as_deref(), Some("7"));
        assert_eq!(app.version.as_deref(), Some("0.7.1"));
    }
}
