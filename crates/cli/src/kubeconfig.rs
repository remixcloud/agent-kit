//! The cluster's address and certificate from a kubeconfig downloaded from the dashboard.

use std::path::Path;

use serde_json::Value;

use crate::exit::reject;

/// Where the cluster answers, and the certificate it proves itself with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClusterAccess {
    pub server: String,
    /// The certificate authority as PEM text or base64 of it, when the file names one.
    pub authority: Option<String>,
}

/// Reads a kubeconfig file.
pub fn read_file(path: &Path) -> anyhow::Result<ClusterAccess> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| reject(format!("cannot read {}: {error}", path.display())))?;
    let folder = path.parent().unwrap_or(Path::new("."));
    read_text(&text, folder).map_err(|message| reject(format!("{}: {message}", path.display())))
}

/// Reads the cluster of the current context, or the first cluster, from kubeconfig text.
pub fn read_text(text: &str, folder: &Path) -> Result<ClusterAccess, String> {
    let config: Value =
        serde_norway::from_str(text).map_err(|error| format!("not a kubeconfig: {error}"))?;
    let cluster = pick_cluster(&config).ok_or("the file names no cluster")?;
    let server = cluster
        .get("server")
        .and_then(Value::as_str)
        .ok_or("the cluster has no server address")?
        .to_string();
    let authority = match (
        cluster
            .get("certificate-authority-data")
            .and_then(Value::as_str),
        cluster.get("certificate-authority").and_then(Value::as_str),
    ) {
        (Some(data), _) => Some(data.trim().to_string()),
        (None, Some(file)) => Some(
            std::fs::read_to_string(folder.join(file))
                .map_err(|error| format!("cannot read the certificate {file}: {error}"))?,
        ),
        (None, None) => None,
    };
    Ok(ClusterAccess { server, authority })
}

/// The `cluster` entry the current context points at, or the first one.
fn pick_cluster(config: &Value) -> Option<&Value> {
    let clusters = config.get("clusters")?.as_array()?;
    let named = |name: &str| {
        clusters
            .iter()
            .find(|entry| entry.get("name").and_then(Value::as_str) == Some(name))
    };
    let current = config
        .get("current-context")
        .and_then(Value::as_str)
        .and_then(|context| {
            config
                .get("contexts")?
                .as_array()?
                .iter()
                .find(|entry| entry.get("name").and_then(Value::as_str) == Some(context))
        })
        .and_then(|entry| entry.pointer("/context/cluster"))
        .and_then(Value::as_str)
        .and_then(named);
    current.or_else(|| clusters.first())?.get("cluster")
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"
apiVersion: v1
kind: Config
clusters:
  - name: other
    cluster:
      server: https://other.example:6443
  - name: remixcloud
    cluster:
      server: https://api.example:6443
      certificate-authority-data: TFMwdExTMUNSVWRKVGc9PQ==
contexts:
  - name: acme
    context:
      cluster: remixcloud
      user: acme
current-context: acme
users:
  - name: acme
    user: {}
"#;

    #[test]
    fn reads_the_current_cluster() {
        let access = read_text(CONFIG, Path::new(".")).unwrap();
        assert_eq!(access.server, "https://api.example:6443");
        assert_eq!(
            access.authority.as_deref(),
            Some("TFMwdExTMUNSVWRKVGc9PQ==")
        );
    }

    #[test]
    fn falls_back_to_the_first_cluster_and_a_certificate_file() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(
            folder.path().join("ca.crt"),
            "-----BEGIN CERTIFICATE-----\n",
        )
        .unwrap();
        let text = "clusters:\n  - name: one\n    cluster:\n      server: https://one:6443\n      certificate-authority: ca.crt\n";
        let access = read_text(text, folder.path()).unwrap();
        assert_eq!(access.server, "https://one:6443");
        assert!(access.authority.unwrap().starts_with("-----BEGIN"));
    }

    #[test]
    fn refuses_a_file_without_a_cluster() {
        assert!(read_text("kind: Config\n", Path::new(".")).is_err());
        assert!(read_text("clusters:\n  - name: x\n    cluster: {}\n", Path::new(".")).is_err());
    }
}
