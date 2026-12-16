//! The files of the repo path: one app per file in the folder Connect GitHub reads.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::Error;
use crate::app::build_object;
use crate::config::SOURCE_LABEL;

/// Where an app's file goes: `<folder>/<kind>-<name>.yaml`, all lower case.
pub fn file_path(folder: &str, kind: &str, name: &str) -> String {
    format!(
        "{}/{}-{}.yaml",
        folder.trim_end_matches('/'),
        kind.to_lowercase(),
        name
    )
}

/// The text of an app's file. It carries no namespace: the deploy applies it in the tenant's own.
pub fn render(kind: &str, name: &str, values: &Value) -> Result<String, Error> {
    let mut labels = Map::new();
    labels.insert(SOURCE_LABEL.into(), Value::String("repo".into()));
    let mut object = build_object(kind, name, "", labels, None, values);
    if let Some(metadata) = object.get_mut("metadata").and_then(Value::as_object_mut) {
        metadata.remove("namespace");
    }
    let body = serde_norway::to_string(&object)?;
    Ok(format!(
        "# Deployed from this repo. Plan a change with `remix plan`, then edit here.\n{body}"
    ))
}

/// Writes an app's file under `root`, refusing to replace a file unless `replace` is set.
pub fn write(root: &Path, relative: &str, text: &str, replace: bool) -> Result<PathBuf, Error> {
    if relative.split('/').any(|part| part == "..") || Path::new(relative).is_absolute() {
        return Err(Error::Input("the file must stay inside the repo".into()));
    }
    let path = root.join(relative);
    if path.exists() && !replace {
        return Err(Error::Refused(format!(
            "{relative} exists; pass replace to overwrite it"
        )));
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, text)?;
    Ok(path)
}

/// The `.sops.yaml` rule that encrypts secret fields of files in `folder` for the tenant's key.
pub fn sops_rule(folder: &str, recipient: &str) -> String {
    let folder = folder.trim_end_matches('/');
    format!(
        "# Encrypts the secret fields of RemixCloud app files for your tenant's encryption key.\ncreation_rules:\n  - path_regex: ^{folder}/.*\\.yaml$\n    encrypted_regex: ^(cloudInit|password|token|secret|key)$\n    age: {recipient}\n"
    )
}

/// Finds the root of the git checkout that holds `start`, if any.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|dir| dir.join(".git").exists())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_the_file() {
        assert_eq!(
            file_path("deploy/", "Postgres", "main"),
            "deploy/postgres-main.yaml"
        );
    }

    #[test]
    fn renders_a_file_with_the_repo_label() {
        let text = render("Postgres", "main", &json!({"replicas": 2, "size": "10Gi"})).unwrap();
        let object: Value = serde_norway::from_str(&text).unwrap();
        assert_eq!(object["apiVersion"], "apps.cozystack.io/v1alpha1");
        assert_eq!(
            object["metadata"]["labels"]["remixcloud.com/source"],
            "repo"
        );
        assert!(object["metadata"].get("namespace").is_none());
        assert_eq!(object["spec"]["size"], "10Gi");
    }

    #[test]
    fn writes_inside_the_repo_only() {
        let dir = tempfile::tempdir().unwrap();
        assert!(write(dir.path(), "../x.yaml", "a", false).is_err());
        let path = write(dir.path(), "deploy/a.yaml", "a", false).unwrap();
        assert!(path.exists());
        assert!(write(dir.path(), "deploy/a.yaml", "b", false).is_err());
        assert!(write(dir.path(), "deploy/a.yaml", "b", true).is_ok());
    }

    #[test]
    fn the_sops_rule_names_the_folder_and_key() {
        let rule = sops_rule("deploy", "age1abc");
        assert!(rule.contains("path_regex: ^deploy/.*\\.yaml$"));
        assert!(rule.contains("age: age1abc"));
    }
}
