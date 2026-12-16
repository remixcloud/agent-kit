//! Monthly price estimates at the unit rates, from what an app declares.
//!
//! The rates come from `catalog.json`, a copy of the published price list.
//! The bill itself comes from measured usage, so an estimate is a guide, not an invoice.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::quantity::{cores, from_value, gibibytes};

/// The parts of the price list the estimate needs.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub rates: Rates,
    pub cluster_month: f64,
    pub registry_month: f64,
    pub bucket: Stored,
    /// A static website, which includes some GB of files.
    #[serde(default = "website_month")]
    pub website_month: f64,
    /// The GB of files a static website includes.
    #[serde(default = "website_gb")]
    pub website_gb: f64,
    /// A server's own public address, by the hour.
    #[serde(default = "address_month")]
    pub address_month: f64,
}

/// The monthly price of a static website when the price list names none.
fn website_month() -> f64 {
    5.0
}

/// The GB of files a static website includes when the price list names none.
fn website_gb() -> f64 {
    2.0
}

/// The monthly price of a server's own public address when the price list names none.
fn address_month() -> f64 {
    15.0
}

/// Euros per unit for a full month.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rates {
    pub vcpu_month: f64,
    pub memory_gb_month: f64,
    pub disk_gb_month: f64,
}

/// A price per amount stored.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Stored {
    pub price: f64,
    pub gb: f64,
}

/// The price list built into this program.
pub fn catalog() -> Catalog {
    const BUILT_IN: Catalog = Catalog {
        rates: Rates {
            vcpu_month: 10.0,
            memory_gb_month: 5.0,
            disk_gb_month: 1.0,
        },
        cluster_month: 100.0,
        registry_month: 30.0,
        address_month: 15.0,
        website_month: 5.0,
        website_gb: 2.0,
        bucket: Stored {
            price: 2.0,
            gb: 100.0,
        },
    };
    serde_json::from_str(include_str!("../catalog.json")).unwrap_or(BUILT_IN)
}

/// Declared units: vCPU, GB of memory and GB of disk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Units {
    pub vcpu: f64,
    pub memory_gb: f64,
    pub disk_gb: f64,
}

impl Units {
    fn add(self, other: Units) -> Units {
        Units {
            vcpu: self.vcpu + other.vcpu,
            memory_gb: self.memory_gb + other.memory_gb,
            disk_gb: self.disk_gb + other.disk_gb,
        }
    }

    fn times(self, count: f64) -> Units {
        Units {
            vcpu: self.vcpu * count,
            memory_gb: self.memory_gb * count,
            disk_gb: self.disk_gb * count,
        }
    }

    fn rounded(self) -> Units {
        Units {
            vcpu: round(self.vcpu),
            memory_gb: round(self.memory_gb),
            disk_gb: round(self.disk_gb),
        }
    }
}

/// An app's estimated monthly price and how it was reached.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub units: Units,
    pub monthly_eur: f64,
    pub note: String,
}

/// The estimate for an app of `kind` with these settings.
pub fn estimate(kind: &str, values: &Value) -> Estimate {
    let catalog = catalog();
    let rates = catalog.rates;
    let metered = |units: Units, note: &str| {
        let units = units.rounded();
        let monthly = units.vcpu * rates.vcpu_month
            + units.memory_gb * rates.memory_gb_month
            + units.disk_gb * rates.disk_gb_month;
        Estimate {
            units,
            monthly_eur: round(monthly),
            note: note.to_string(),
        }
    };
    match kind {
        "VMInstance" => metered(
            server(values),
            "the server's vCPU and memory at the unit rates; its disks bill as VMDisk apps",
        ),
        "VMDisk" => metered(
            Units {
                disk_gb: size(values, "storage").unwrap_or(0.0),
                ..Units::default()
            },
            "the disk's size at the unit rate",
        ),
        "Bucket" => Estimate {
            units: Units::default(),
            monthly_eur: 0.0,
            note: format!(
                "€{} per {} GB the bucket holds, measured every hour",
                catalog.bucket.price, catalog.bucket.gb
            ),
        },
        "Kubernetes" => {
            let workers = metered(workers(values), "");
            Estimate {
                units: workers.units,
                monthly_eur: round(catalog.cluster_month + workers.monthly_eur),
                note: format!(
                    "€{} for the cluster, plus its workers at their smallest count at the unit rates",
                    catalog.cluster_month
                ),
            }
        }
        "Zulip" => metered(
            zulip(values),
            "the chat server and its queue and caches at the unit rates; its database bills as its own Postgres app",
        ),
        "ContainerServer" => {
            let server = metered(container_server(values), "");
            let ports = values
                .pointer("/tcp/ports")
                .and_then(Value::as_array)
                .is_some_and(|ports| !ports.is_empty());
            let address = if ports { catalog.address_month } else { 0.0 };
            Estimate {
                units: server.units,
                monthly_eur: round(server.monthly_eur + address),
                note: format!(
                    "the server's vCPU, memory and disks at the unit rates, plus €{} a month for its own address when it opens TCP ports",
                    catalog.address_month
                ),
            }
        }
        "StaticSite" => Estimate {
            units: Units::default(),
            monthly_eur: catalog.website_month,
            note: format!(
                "€{} a month with {} GB of files; files beyond that bill at €{} per {} GB",
                catalog.website_month, catalog.website_gb, catalog.bucket.price, catalog.bucket.gb
            ),
        },
        "Harbor" => Estimate {
            units: Units::default(),
            monthly_eur: catalog.registry_month,
            note: "the private registry's monthly price".into(),
        },
        "Tenant"
        | "Etcd"
        | "Info"
        | "Ingress"
        | "Monitoring"
        | "SeaweedFS"
        | "VirtualPrivateCloud"
        | "VPN" => Estimate {
            units: Units::default(),
            monthly_eur: 0.0,
            note: "no price of its own; what runs inside it bills".into(),
        },
        _ => metered(
            replicated(values),
            "each replica's vCPU, memory and disk at the unit rates",
        ),
    }
}

/// The estimate for an app as it runs. A server or disk a container server made for itself
/// bills with that container server, so it counts nothing on its own.
pub fn estimate_app(
    kind: &str,
    labels: &serde_json::Map<String, Value>,
    values: &Value,
) -> Estimate {
    let part_of = labels.get("app.kubernetes.io/name").and_then(Value::as_str);
    if part_of == Some("container-server") && matches!(kind, "VMInstance" | "VMDisk") {
        return Estimate {
            units: Units::default(),
            monthly_eur: 0.0,
            note: "billed with its container server".into(),
        };
    }
    if part_of == Some("static-site") && kind == "Bucket" {
        return Estimate {
            units: Units::default(),
            monthly_eur: 0.0,
            note: "billed with its static site".into(),
        };
    }
    estimate(kind, values)
}

/// What a Zulip install's own parts declare: the server, plus its queue and caches, plus its volume.
fn zulip(values: &Value) -> Units {
    const FIXED: Units = Units {
        vcpu: 0.45,
        memory_gb: 0.75,
        disk_gb: 0.0,
    };
    let resources = values.get("resources");
    let named = values
        .get("resourcesPreset")
        .and_then(Value::as_str)
        .unwrap_or("s1.small");
    let base = preset(named).unwrap_or_default();
    let vcpu = resources
        .and_then(|resources| resources.get("cpu"))
        .and_then(|value| from_value(value, cores))
        .unwrap_or(base.vcpu);
    let memory = resources
        .and_then(|resources| resources.get("memory"))
        .and_then(|value| from_value(value, gibibytes))
        .unwrap_or(base.memory_gb);
    let disk = size(values, "size").unwrap_or(5.0);
    Units {
        vcpu,
        memory_gb: memory,
        disk_gb: disk,
    }
    .add(FIXED)
}

/// What a container server declares: its vCPU and memory, its system disk and its data disk.
fn container_server(values: &Value) -> Units {
    let resources = values.get("resources");
    let vcpu = resources
        .and_then(|resources| resources.get("cpu"))
        .and_then(|value| from_value(value, cores))
        .unwrap_or(1.0);
    let memory = resources
        .and_then(|resources| resources.get("memory"))
        .and_then(|value| from_value(value, gibibytes))
        .unwrap_or(1.0);
    let system = size(values, "systemDisk").unwrap_or(10.0);
    let data = values
        .pointer("/data/size")
        .and_then(|value| from_value(value, gibibytes))
        .unwrap_or(0.0);
    Units {
        vcpu,
        memory_gb: memory,
        disk_gb: system + data,
    }
}

/// A server's vCPU and memory, from `resources` or its instance type.
fn server(values: &Value) -> Units {
    let resources = values.get("resources");
    let cpu = resources
        .and_then(|resources| resources.get("cpu"))
        .and_then(|value| from_value(value, cores));
    let memory = resources
        .and_then(|resources| resources.get("memory"))
        .and_then(|value| from_value(value, gibibytes));
    if let (Some(vcpu), Some(memory_gb)) = (cpu, memory) {
        return Units {
            vcpu,
            memory_gb,
            disk_gb: 0.0,
        };
    }
    let instance = values
        .get("instanceType")
        .and_then(Value::as_str)
        .unwrap_or("u1.medium");
    instance_type(instance).unwrap_or_default()
}

/// The workers of a cluster at each group's smallest count.
fn workers(values: &Value) -> Units {
    let Some(groups) = values.get("nodeGroups").and_then(Value::as_object) else {
        return Units::default();
    };
    groups.values().fold(Units::default(), |total, group| {
        let count = group
            .get("minReplicas")
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let instance = group
            .get("instanceType")
            .and_then(Value::as_str)
            .unwrap_or("u1.medium");
        let disk = group
            .get("ephemeralStorage")
            .and_then(|value| from_value(value, gibibytes))
            .unwrap_or(20.0);
        let each = Units {
            disk_gb: disk,
            ..instance_type(instance).unwrap_or_default()
        };
        total.add(each.times(count))
    })
}

/// A managed service: replicas times each one's preset or resources, plus its volume.
fn replicated(values: &Value) -> Units {
    let replicas = values
        .get("replicas")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    let resources = values.get("resources");
    let preset = values
        .get("resourcesPreset")
        .and_then(Value::as_str)
        .and_then(preset)
        .unwrap_or_default();
    let vcpu = resources
        .and_then(|resources| resources.get("cpu"))
        .and_then(|value| from_value(value, cores))
        .unwrap_or(preset.vcpu);
    let memory = resources
        .and_then(|resources| resources.get("memory"))
        .and_then(|value| from_value(value, gibibytes))
        .unwrap_or(preset.memory_gb);
    let disk = size(values, "size").unwrap_or(0.0);
    Units {
        vcpu,
        memory_gb: memory,
        disk_gb: disk,
    }
    .times(replicas)
}

/// A size field in GiB.
fn size(values: &Value, field: &str) -> Option<f64> {
    values
        .get(field)
        .and_then(|value| from_value(value, gibibytes))
}

/// CozyStack's resource presets: `<series>.<size>`, plus the older flat names.
pub fn preset(name: &str) -> Option<Units> {
    let legacy = match name {
        "nano" => Some((0.25, 0.125)),
        "micro" => Some((0.5, 0.25)),
        "small" => Some((1.0, 0.5)),
        "medium" => Some((1.0, 1.0)),
        "large" => Some((2.0, 2.0)),
        "xlarge" => Some((4.0, 4.0)),
        "2xlarge" => Some((8.0, 8.0)),
        _ => None,
    };
    if let Some((vcpu, memory_gb)) = legacy {
        return Some(Units {
            vcpu,
            memory_gb,
            disk_gb: 0.0,
        });
    }
    let (series, size) = name.split_once('.')?;
    let ratio = match series {
        "t1" => 0.5,
        "c1" => 1.0,
        "s1" => 2.0,
        "u1" => 4.0,
        "m1" => 8.0,
        _ => return None,
    };
    let vcpu = match size {
        "nano" => 0.25,
        "micro" => 0.5,
        "small" => 1.0,
        "medium" => 2.0,
        "large" => 4.0,
        "xlarge" => 8.0,
        "2xlarge" => 16.0,
        "4xlarge" => 32.0,
        _ => return None,
    };
    Some(Units {
        vcpu,
        memory_gb: vcpu * ratio,
        disk_gb: 0.0,
    })
}

/// The KubeVirt instance types servers and workers use.
pub fn instance_type(name: &str) -> Option<Units> {
    let (series, size) = name.split_once('.')?;
    let (vcpu, memory_gb) = match (series, size) {
        ("u1", "nano") => (1.0, 0.5),
        ("u1", "micro") => (1.0, 1.0),
        ("u1", "small") => (1.0, 2.0),
        ("u1", "medium") => (1.0, 4.0),
        ("u1", "2xmedium") => (2.0, 4.0),
        ("u1", "large") => (2.0, 8.0),
        ("u1", "xlarge") => (4.0, 16.0),
        ("u1", "2xlarge") => (8.0, 32.0),
        ("u1", "4xlarge") => (16.0, 64.0),
        ("u1", "8xlarge") => (32.0, 128.0),
        ("cx1", "medium") => (1.0, 2.0),
        ("cx1", "large") => (2.0, 4.0),
        ("cx1", "xlarge") => (4.0, 8.0),
        ("cx1", "2xlarge") => (8.0, 16.0),
        ("cx1", "4xlarge") => (16.0, 32.0),
        ("cx1", "8xlarge") => (32.0, 64.0),
        ("m1", "large") => (2.0, 16.0),
        ("m1", "xlarge") => (4.0, 32.0),
        ("m1", "2xlarge") => (8.0, 64.0),
        ("m1", "4xlarge") => (16.0, 128.0),
        ("m1", "8xlarge") => (32.0, 256.0),
        ("o1", "nano") => (1.0, 0.5),
        ("o1", "micro") => (1.0, 1.0),
        ("o1", "small") => (1.0, 2.0),
        ("o1", "medium") => (1.0, 4.0),
        ("o1", "large") => (2.0, 8.0),
        ("o1", "xlarge") => (4.0, 16.0),
        ("o1", "2xlarge") => (8.0, 32.0),
        ("o1", "4xlarge") => (16.0, 64.0),
        ("o1", "8xlarge") => (32.0, 128.0),
        _ => return None,
    };
    Some(Units {
        vcpu,
        memory_gb,
        disk_gb: 0.0,
    })
}

/// Rounds to the cent.
fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_built_in_catalog_reads() {
        let catalog = catalog();
        assert_eq!(catalog.rates.vcpu_month, 10.0);
        assert_eq!(catalog.cluster_month, 100.0);
    }

    #[test]
    fn prices_a_postgres_by_replica() {
        let estimate = estimate(
            "Postgres",
            &json!({"replicas": 2, "resourcesPreset": "s1.micro", "size": "10Gi"}),
        );
        assert_eq!(
            estimate.units,
            Units {
                vcpu: 1.0,
                memory_gb: 2.0,
                disk_gb: 20.0
            }
        );
        assert_eq!(estimate.monthly_eur, 40.0);
    }

    #[test]
    fn prices_a_server_from_its_type_or_resources() {
        assert_eq!(
            estimate("VMInstance", &json!({"instanceType": "u1.medium"})).monthly_eur,
            30.0
        );
        assert_eq!(
            estimate(
                "VMInstance",
                &json!({"resources": {"cpu": "2", "memory": "2Gi"}})
            )
            .monthly_eur,
            30.0
        );
        assert_eq!(
            estimate("VMDisk", &json!({"storage": "10Gi"})).monthly_eur,
            10.0
        );
    }

    #[test]
    fn prices_a_cluster_with_its_fee() {
        let values = json!({"nodeGroups": {"md0": {"minReplicas": 2, "instanceType": "u1.xlarge", "ephemeralStorage": "20Gi"}}});
        let estimate = estimate("Kubernetes", &values);
        assert_eq!(estimate.monthly_eur, 100.0 + 2.0 * (40.0 + 80.0 + 20.0));
    }

    #[test]
    fn prices_marketplace_kinds_by_their_own_parts() {
        let zulip = estimate("Zulip", &json!({}));
        assert_eq!(
            zulip.units,
            Units {
                vcpu: 1.45,
                memory_gb: 2.75,
                disk_gb: 5.0
            }
        );
        assert_eq!(zulip.monthly_eur, 33.25);
        assert_eq!(estimate("ContainerServer", &json!({})).monthly_eur, 25.0);
        let open = json!({"tcp": {"ports": [25565]}, "data": {"size": "20Gi"}});
        assert_eq!(
            estimate("ContainerServer", &open).monthly_eur,
            25.0 + 20.0 + 15.0
        );
    }

    #[test]
    fn a_static_site_is_flat_and_its_bucket_counts_once() {
        assert_eq!(
            estimate("StaticSite", &json!({"size": "10Gi"})).monthly_eur,
            5.0
        );
        let labels = json!({"app.kubernetes.io/name": "static-site"});
        let labels = labels.as_object().unwrap();
        assert_eq!(
            estimate_app("Bucket", labels, &json!({})).note,
            "billed with its static site"
        );
    }

    #[test]
    fn a_container_servers_parts_count_once() {
        let labels = json!({"app.kubernetes.io/name": "container-server"});
        let labels = labels.as_object().unwrap();
        let part = estimate_app("VMInstance", labels, &json!({"instanceType": "u1.medium"}));
        assert_eq!(part.monthly_eur, 0.0);
        assert_eq!(
            estimate_app("VMInstance", &serde_json::Map::new(), &json!({})).monthly_eur,
            30.0
        );
    }

    #[test]
    fn reads_presets() {
        assert_eq!(
            preset("t1.nano"),
            Some(Units {
                vcpu: 0.25,
                memory_gb: 0.125,
                disk_gb: 0.0
            })
        );
        assert_eq!(
            preset("m1.2xlarge"),
            Some(Units {
                vcpu: 16.0,
                memory_gb: 128.0,
                disk_gb: 0.0
            })
        );
        assert_eq!(
            preset("medium"),
            Some(Units {
                vcpu: 1.0,
                memory_gb: 1.0,
                disk_gb: 0.0
            })
        );
        assert_eq!(preset("z9.huge"), None);
    }
}
