//! An app's settings from the command line: a YAML or JSON file, then `--set path=value` on top.

use std::io::Read;
use std::path::Path;
use std::str::FromStr;

use serde_json::{Map, Value};

use crate::exit::reject;

/// One `--set path=value`: a dotted path and the value it sets.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    path: Vec<String>,
    value: Value,
}

impl FromStr for Assignment {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        parse(text)
    }
}

impl Assignment {
    /// Sets the value at the path, making the objects on the way.
    pub fn apply(&self, settings: &mut Map<String, Value>) {
        place(settings, &self.path, self.value.clone());
    }
}

/// The settings from an optional file with the assignments over it.
pub fn collect(
    file: Option<&Path>,
    assignments: &[Assignment],
) -> anyhow::Result<Map<String, Value>> {
    let mut settings = match file {
        Some(path) => read_file(path)?,
        None => Map::new(),
    };
    for assignment in assignments {
        assignment.apply(&mut settings);
    }
    Ok(settings)
}

/// Reads a settings file, or standard input for `-`.
fn read_file(path: &Path) -> anyhow::Result<Map<String, Value>> {
    let text = if path == Path::new("-") {
        let mut text = String::new();
        std::io::stdin().read_to_string(&mut text)?;
        text
    } else {
        std::fs::read_to_string(path)
            .map_err(|error| reject(format!("cannot read {}: {error}", path.display())))?
    };
    read_text(&text).map_err(|message| reject(format!("{}: {message}", path.display())))
}

/// Reads settings from JSON or YAML text: an object of settings, or an app file whose `spec` holds them.
pub fn read_text(text: &str) -> Result<Map<String, Value>, String> {
    let value: Value = match serde_json::from_str(text) {
        Ok(value) => value,
        Err(_) => {
            serde_norway::from_str(text).map_err(|error| format!("not YAML or JSON: {error}"))?
        }
    };
    let value = match value.get("spec") {
        Some(spec) if value.get("apiVersion").is_some() => spec.clone(),
        _ => value,
    };
    match value {
        Value::Object(settings) => Ok(settings),
        Value::Null => Ok(Map::new()),
        _ => Err("the settings must be an object of setting: value".into()),
    }
}

/// Splits `a.b=c` and reads `c` as JSON when it parses, as text otherwise.
fn parse(text: &str) -> Result<Assignment, String> {
    let (path, raw) = text
        .split_once('=')
        .ok_or_else(|| format!("`{text}` is not path=value, such as storage.size=20Gi"))?;
    let path: Vec<String> = path
        .split('.')
        .map(|part| part.trim().to_string())
        .collect();
    if path.iter().any(String::is_empty) {
        return Err(format!("`{text}` has an empty part in its path"));
    }
    let value = serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()));
    Ok(Assignment { path, value })
}

/// Puts `value` at `path` inside `settings`, replacing anything that is not an object on the way.
fn place(settings: &mut Map<String, Value>, path: &[String], value: Value) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut current = settings;
    for key in parents {
        let entry = current
            .entry(key.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        let Value::Object(next) = entry else {
            return;
        };
        current = next;
    }
    current.insert(last.clone(), value);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn assign(text: &str) -> Assignment {
        text.parse().unwrap()
    }

    #[test]
    fn reads_values_as_json_or_text() {
        assert_eq!(assign("replicas=3").value, json!(3));
        assert_eq!(assign("backup.enabled=true").value, json!(true));
        assert_eq!(assign("size=20Gi").value, json!("20Gi"));
        assert_eq!(assign("users={\"app\":{}}").value, json!({"app": {}}));
        assert_eq!(assign("version=\"16\"").value, json!("16"));
        assert_eq!(assign("note=").value, json!(""));
        assert_eq!(assign("users=null").value, Value::Null);
        assert_eq!(assign("a.b.c=1").path, vec!["a", "b", "c"]);
        assert!("size".parse::<Assignment>().is_err());
        assert!("a..b=1".parse::<Assignment>().is_err());
        assert!("=1".parse::<Assignment>().is_err());
    }

    #[test]
    fn sets_apply_over_the_file() {
        let mut settings = read_text("replicas: 2\nsize: 10Gi\nresources:\n  cpu: 1\n").unwrap();
        for text in ["size=20Gi", "resources.memory=2Gi", "backup.enabled=true"] {
            assign(text).apply(&mut settings);
        }
        assert_eq!(
            Value::Object(settings),
            json!({
                "replicas": 2,
                "size": "20Gi",
                "resources": {"cpu": 1, "memory": "2Gi"},
                "backup": {"enabled": true},
            })
        );
    }

    #[test]
    fn a_set_replaces_a_value_that_is_not_an_object() {
        let mut settings = read_text("{\"storage\": \"10Gi\"}").unwrap();
        assign("storage.size=20Gi").apply(&mut settings);
        assert_eq!(
            Value::Object(settings),
            json!({"storage": {"size": "20Gi"}})
        );
    }

    #[test]
    fn reads_json_yaml_and_app_files() {
        assert_eq!(
            read_text("{\"replicas\": 2}").unwrap()["replicas"],
            json!(2)
        );
        let file = "apiVersion: apps.cozystack.io/v1alpha1\nkind: Postgres\nmetadata:\n  name: main\nspec:\n  size: 10Gi\n";
        assert_eq!(
            Value::Object(read_text(file).unwrap()),
            json!({"size": "10Gi"})
        );
        assert!(read_text("- a\n- b\n").is_err());
        assert!(read_text("").unwrap().is_empty());
    }

    #[test]
    fn collects_from_a_file_and_sets() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("main.yaml");
        std::fs::write(&path, "replicas: 2\n").unwrap();
        let settings = collect(Some(&path), &[assign("replicas=3"), assign("size=5Gi")]).unwrap();
        assert_eq!(
            Value::Object(settings),
            json!({"replicas": 3, "size": "5Gi"})
        );
        let missing = collect(Some(&folder.path().join("none.yaml")), &[]).unwrap_err();
        assert!(missing.downcast_ref::<crate::exit::Usage>().is_some());
    }
}
