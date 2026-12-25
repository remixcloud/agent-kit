//! Monthly price estimates by the price list in force, from what an app declares.
//!
//! The prices come from `catalog.json`, a copy of the published price lists, each with the day it starts.
//! The bill itself comes from measured usage, so an estimate is a guide, not an invoice.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::app::App;
use crate::plan::now;
use crate::quantity::{cores, from_value, gibibytes};

/// The parts of the price lists the estimate needs. Prices are for a full month, in euros.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    /// The oldest price list.
    pub first: List,
    /// Every list after it, by the day it starts.
    pub later: Vec<List>,
    pub cluster_month: f64,
    pub registry_month: f64,
    pub bucket: Stored,
    /// A static website, which includes some GB of files.
    pub website_month: f64,
    /// The GB of files a static website includes.
    pub website_gb: f64,
    /// A server's own public address.
    pub address_month: f64,
}

/// What a server or a copy costs from the day the list starts, in cents for a full month.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    /// The day it starts, as `YYYY-MM-DD`.
    pub from: String,
    /// Midnight UTC of that day, in seconds since the Unix epoch.
    pub starts_at: u64,
    /// One vCPU, beyond what is included.
    pub vcpu_cents: f64,
    pub memory_gb_cents: f64,
    /// One GB of disk, beyond what is included.
    pub disk_gb_cents: f64,
    /// What comes free with memory, or `None` when every vCPU and GB of disk costs its price.
    pub included: Option<Included>,
    /// The most vCPU for each GB of memory, where one vCPU is always allowed, or `None` for no limit.
    pub vcpu_per_gb_most: Option<f64>,
}

/// What comes free with each GB of memory of one server or copy, and the most of it.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Included {
    pub vcpu_per_gb: f64,
    pub disk_gb_per_gb: f64,
    pub vcpu_most: f64,
    pub disk_gb_most: f64,
}

/// A price per amount stored.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct Stored {
    pub price: f64,
    pub gb: f64,
}

/// The price lists built into this program.
pub fn catalog() -> &'static Catalog {
    static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../catalog.json")).unwrap_or_else(|_| built_in())
    });
    &CATALOG
}

/// The same lists as `catalog.json`, for a file that doesn't read. A test holds the two equal.
fn built_in() -> Catalog {
    Catalog {
        first: List {
            from: "2026-11-12".into(),
            starts_at: 1_794_441_600,
            vcpu_cents: 1000.0,
            memory_gb_cents: 500.0,
            disk_gb_cents: 100.0,
            included: None,
            vcpu_per_gb_most: None,
        },
        later: vec![List {
            from: "2026-12-25".into(),
            starts_at: 1_798_156_800,
            vcpu_cents: 300.0,
            memory_gb_cents: 600.0,
            disk_gb_cents: 60.0,
            included: Some(Included {
                vcpu_per_gb: 0.5,
                disk_gb_per_gb: 5.0,
                vcpu_most: 8.0,
                disk_gb_most: 80.0,
            }),
            vcpu_per_gb_most: Some(1.0),
        }],
        cluster_month: 100.0,
        registry_month: 49.0,
        address_month: 15.0,
        website_month: 5.0,
        website_gb: 2.0,
        bucket: Stored {
            price: 2.0,
            gb: 100.0,
        },
    }
}

/// The price list in force at `time`, in seconds since the Unix epoch.
pub fn find_list(time: u64) -> &'static List {
    let catalog = catalog();
    catalog
        .later
        .iter()
        .rev()
        .find(|list| list.starts_at <= time)
        .unwrap_or(&catalog.first)
}

impl List {
    /// The vCPU and the GB of disk that come free with `memory_gb` of one server or copy.
    fn find_free(&self, memory_gb: f64) -> (f64, f64) {
        self.included.map_or((0.0, 0.0), |included| {
            (
                (memory_gb * included.vcpu_per_gb).min(included.vcpu_most),
                (memory_gb * included.disk_gb_per_gb).min(included.disk_gb_most),
            )
        })
    }

    /// What one server or copy of this size costs for a full month, in cents, before any rounding.
    fn price(&self, size: Units) -> f64 {
        let (vcpu, disk_gb) = self.find_free(size.memory_gb);
        let extra_vcpu = (size.vcpu - vcpu).max(0.0);
        let extra_disk = (size.disk_gb - disk_gb).max(0.0);
        size.memory_gb * self.memory_gb_cents
            + extra_vcpu * self.vcpu_cents
            + extra_disk * self.disk_gb_cents
    }

    /// How a size is priced, for the customer to read. `what` names it with its parts, as "each replica's vCPU,
    /// memory and disk", and `whose` without them, as "each replica". `when` says for how long.
    fn describe_size(&self, what: &str, whose: &str, when: &str) -> String {
        let Some(included) = self.included else {
            return format!("We price {what} at the unit rates, {when}.");
        };
        format!(
            "We price {whose} at {} for each GB of memory, {when}. With each GB you get {} vCPU and {} GB of disk, up to {} vCPU and {} GB. Beyond that, a vCPU costs {} and a GB of disk {}.",
            euros(self.memory_gb_cents),
            included.vcpu_per_gb,
            included.disk_gb_per_gb,
            included.vcpu_most,
            included.disk_gb_most,
            euros(self.vcpu_cents),
            euros(self.disk_gb_cents),
        )
    }

    /// How a disk is priced, for the customer to read.
    fn describe_disk(&self) -> String {
        let Some(included) = self.included else {
            return "We price the disk's size at the unit rate, as if you keep it all month."
                .into();
        };
        format!(
            "We price each GB of the disk at {}, as if you keep it all month. While a server with this disk runs, you get {} GB of its disks with each GB of its memory.",
            euros(self.disk_gb_cents),
            included.disk_gb_per_gb,
        )
    }
}

/// An amount of cents in euros, for a sentence: "€6", or "€0.60".
fn euros(cents: f64) -> String {
    let cents = cents.round();
    if cents % 100.0 == 0.0 {
        format!("€{}", cents / 100.0)
    } else {
        format!("€{:.2}", cents / 100.0)
    }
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

/// An app's estimated monthly price, and how we reached it, in a sentence for the customer.
/// `ceiling_eur` is the price at the largest size its settings allow, as with a worker pool
/// at its most workers. For an app that doesn't scale, it is the monthly price.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub units: Units,
    pub monthly_eur: f64,
    #[serde(default)]
    pub ceiling_eur: f64,
    pub note: String,
}

impl Estimate {
    /// True when `self` costs more than `before`, now or at its largest size.
    pub fn raises(&self, before: &Estimate) -> bool {
        self.monthly_eur > before.monthly_eur || self.ceiling_eur > before.ceiling_eur
    }

    /// True when the app may grow, so its largest size costs more than its price now.
    pub fn scales(&self) -> bool {
        self.ceiling_eur != self.monthly_eur
    }
}

/// A fixed monthly price with no units.
fn flat(monthly_eur: f64, note: String) -> Estimate {
    Estimate {
        units: Units::default(),
        monthly_eur,
        ceiling_eur: monthly_eur,
        note,
    }
}

/// One size an app runs at, and how many servers or copies of it.
type Run = (Units, f64);

/// The price of `runs` by `list`, on top of `base` cents a month. Each server or copy has its own free part.
fn metered(runs: &[Run], list: &List, base: f64, note: String) -> Estimate {
    let units = runs.iter().fold(Units::default(), |total, (each, count)| {
        total.add(each.times(*count))
    });
    let cents: f64 = runs
        .iter()
        .fold(0.0, |sum, (each, count)| sum + list.price(*each) * count);
    let monthly_eur = (base + cents).round() / 100.0;
    Estimate {
        units: units.rounded(),
        monthly_eur,
        ceiling_eur: monthly_eur,
        note,
    }
}

/// An app that scales: `base` cents a month on top of its workers, at their fewest and at their most.
fn scaled(least: &[Run], most: &[Run], list: &List, base: f64, note: String) -> Estimate {
    Estimate {
        ceiling_eur: metered(most, list, base, String::new()).monthly_eur,
        ..metered(least, list, base, note)
    }
}

/// The estimate for an app of `kind` with these settings, by the price list in force now.
pub fn estimate(kind: &str, values: &Value) -> Estimate {
    estimate_by(kind, values, find_list(now()))
}

/// The estimate for an app of `kind` with these settings, by `list`.
pub fn estimate_by(kind: &str, values: &Value, list: &List) -> Estimate {
    const WHILE: &str = "as if you keep it all month";
    let catalog = catalog();
    match kind {
        "VMInstance" => {
            let how = list.describe_size("the server's vCPU and memory", "the server", WHILE);
            let note = format!("{how} We price its disks separately.");
            metered(&[(server(values), 1.0)], list, 0.0, note)
        }
        "VMDisk" => metered(&[(disk(values), 1.0)], list, 0.0, list.describe_disk()),
        "Bucket" => flat(
            0.0,
            format!(
                "We bill €{} for each {} GB of files in the bucket, measured every hour.",
                catalog.bucket.price, catalog.bucket.gb
            ),
        ),
        "Kubernetes" => {
            let when = format!("at the fewest each group may run, {WHILE}");
            let how = list.describe_size("its workers", "each worker", &when);
            scaled(
                &workers(values, false),
                &workers(values, true),
                list,
                catalog.cluster_month * 100.0,
                format!(
                    "The cluster costs €{} a month. {how}",
                    catalog.cluster_month
                ),
            )
        }
        "KubernetesNodes" => {
            let (least, most) = counts(values, 0.0, Some(10.0));
            let when = format!("at the fewest workers the pool may run, {WHILE}");
            scaled(
                &[(worker(values), least)],
                &[(worker(values), most)],
                list,
                0.0,
                list.describe_size("each worker's vCPU, memory and disk", "each worker", &when),
            )
        }
        "Zulip" => {
            let parts = "the chat server, its queue and its caches";
            let how = list.describe_size(parts, parts, WHILE);
            let note = format!("{how} We price its database as a separate app.");
            metered(&[(zulip(values), 1.0)], list, 0.0, note)
        }
        "ContainerServer" => {
            let opens = values
                .pointer("/tcp/ports")
                .and_then(Value::as_array)
                .is_some_and(|ports| !ports.is_empty());
            let address = if opens { catalog.address_month } else { 0.0 };
            let how =
                list.describe_size("the server's vCPU, memory and disks", "the server", WHILE);
            let note = format!(
                "{how} When you open TCP ports, we add €{} a month for its own address.",
                catalog.address_month
            );
            let runs = [(container_server(values), 1.0)];
            metered(&runs, list, address * 100.0, note)
        }
        "StaticSite" => flat(
            catalog.website_month,
            format!(
                "The site costs €{} a month with up to {} GB of files, and €{} for each {} GB of files beyond that.",
                catalog.website_month, catalog.website_gb, catalog.bucket.price, catalog.bucket.gb
            ),
        ),
        "Harbor" => flat(
            catalog.registry_month,
            format!(
                "The private registry costs €{} a month. You pay for the parts we run for you, and €{} per {} GB of images.",
                catalog.registry_month, catalog.bucket.price, catalog.bucket.gb
            ),
        ),
        _ if is_free(kind) => flat(
            0.0,
            "This app itself costs nothing. We bill the apps you add inside it.".into(),
        ),
        _ => {
            let note = list.describe_size(
                "each replica's vCPU, memory and disk",
                "each replica",
                "as if you keep the app all month",
            );
            metered(&[replicated(values)], list, 0.0, note)
        }
    }
}

/// True for the kinds that cost nothing themselves: we bill what runs inside them.
fn is_free(kind: &str) -> bool {
    matches!(
        kind,
        "Tenant"
            | "Etcd"
            | "Info"
            | "Ingress"
            | "Monitoring"
            | "SeaweedFS"
            | "VirtualPrivateCloud"
            | "VPN"
    )
}

/// The estimate for an app as it runs, by the price list in force now. A server or disk that a container
/// server made for itself counts nothing here, since we bill it with that container server.
pub fn estimate_app(kind: &str, labels: &Map<String, Value>, values: &Value) -> Estimate {
    estimate_app_by(kind, labels, values, find_list(now()))
}

/// The estimate for an app as it runs, by `list`.
fn estimate_app_by(
    kind: &str,
    labels: &Map<String, Value>,
    values: &Value,
    list: &List,
) -> Estimate {
    match part_of(kind, labels) {
        Some(owner) => flat(0.0, format!("We bill it as part of its {owner}.")),
        None => estimate_by(kind, values, list),
    }
}

/// The estimate of each of `apps`, in their order, by the price list in force now. A disk costs less
/// here than alone when its server is among them, since some GB come free with that server's memory.
pub fn estimate_all(apps: &[App]) -> Vec<Estimate> {
    estimate_all_by(apps, find_list(now()))
}

/// The estimate of each of `apps`, in their order, by `list`.
fn estimate_all_by(apps: &[App], list: &List) -> Vec<Estimate> {
    let free = share_disks(apps, list);
    apps.iter()
        .map(|app| {
            let alone = estimate_app_by(&app.kind, &app.labels, &app.values, list);
            match free.get(app.name.as_str()) {
                Some(free) if is_own_disk(app) => {
                    let whole = disk(&app.values);
                    let paid = Units {
                        disk_gb: whole.disk_gb - free,
                        ..whole
                    };
                    metered(&[(paid, 1.0)], list, 0.0, alone.note)
                }
                _ => alone,
            }
        })
        .collect()
}

/// The price of an app before and after a change, by the price list in force now, with every disk whose price
/// moves with it. A server's memory pays for a part of its disks, so a smaller server, or one without a disk
/// it had, makes disks cost more. `before` is `None` for a new app, and `beside` holds the other apps.
pub fn estimate_change(before: Option<&App>, after: &App, beside: &[App]) -> (Estimate, Estimate) {
    estimate_change_by(before, after, beside, find_list(now()))
}

/// The price of an app before and after a change, by `list`.
fn estimate_change_by(
    before: Option<&App>,
    after: &App,
    beside: &[App],
    list: &List,
) -> (Estimate, Estimate) {
    /// The most disks a note names one by one.
    const NAMED: usize = 5;
    let together = |app: Option<&App>| {
        let apps: Vec<App> = beside.iter().chain(app).cloned().collect();
        let mut prices = estimate_all_by(&apps, list);
        let own = prices.split_off(beside.len()).pop().unwrap_or_default();
        (own, prices)
    };
    let (mut old, all_old) = together(before);
    let (mut new, all_new) = together(Some(after));
    let moved: Vec<(&str, f64, f64)> = beside
        .iter()
        .zip(all_old.iter().zip(&all_new))
        .filter(|(_, (from, to))| from.monthly_eur != to.monthly_eur)
        .map(|(app, (from, to))| (app.name.as_str(), from.monthly_eur, to.monthly_eur))
        .collect();
    for (name, from, to) in moved.iter().take(NAMED) {
        new.note += &format!(
            " With this change you pay {} a month for disk {name}, and {} now.",
            euros(to * 100.0),
            euros(from * 100.0),
        );
    }
    if moved.len() > NAMED {
        new.note += &format!(
            " The prices of {} more disks change too.",
            moved.len() - NAMED
        );
    }
    for (_, from, to) in moved {
        old.monthly_eur = round(old.monthly_eur + from);
        old.ceiling_eur = round(old.ceiling_eur + from);
        new.monthly_eur = round(new.monthly_eur + to);
        new.ceiling_eur = round(new.ceiling_eur + to);
    }
    (old, new)
}

/// True for a server or a disk that is an app by itself. Such apps share the free part of a server's memory.
pub fn shares_disks(app: &App) -> bool {
    matches!(app.kind.as_str(), "VMInstance" | "VMDisk")
        && part_of(&app.kind, &app.labels).is_none()
}

/// Those of `apps` whose price a change of `changed` may move: the servers that have one of its disks, the disks
/// of those servers, and so on.
pub fn find_beside(changed: &[&App], apps: &[App]) -> Vec<App> {
    let mut disks: BTreeSet<&str> = BTreeSet::new();
    for app in changed {
        match app.kind.as_str() {
            "VMDisk" => disks.extend([app.name.as_str()]),
            _ => disks.extend(disk_names(&app.values)),
        }
    }
    let servers = || apps.iter().filter(|app| app.kind == "VMInstance");
    loop {
        let known = disks.len();
        let more: Vec<&str> = servers()
            .map(|server| disk_names(&server.values))
            .filter(|names| !names.is_disjoint(&disks))
            .flatten()
            .collect();
        disks.extend(more);
        if disks.len() == known {
            break;
        }
    }
    apps.iter()
        .filter(|app| shares_disks(app))
        .filter(|app| {
            !changed
                .iter()
                .any(|own| own.kind == app.kind && own.name == app.name)
        })
        .filter(|app| match app.kind.as_str() {
            "VMDisk" => disks.contains(app.name.as_str()),
            _ => !disk_names(&app.values).is_disjoint(&disks),
        })
        .cloned()
        .collect()
}

/// The settings of a server or a disk that its price reads, and no other, since the rest may hold secrets.
pub fn price_settings(app: &App) -> Value {
    if app.kind == "VMDisk" {
        return json!({ "storage": app.values.get("storage") });
    }
    let resources = app.values.get("resources");
    let size = |name: &str| resources.and_then(|resources| resources.get(name));
    let disks: Vec<Value> = disk_names(&app.values)
        .into_iter()
        .map(|name| json!({ "name": name }))
        .collect();
    json!({
        "instanceType": app.values.get("instanceType"),
        "resources": { "cpu": size("cpu"), "memory": size("memory") },
        "disks": disks,
    })
}

/// True for a disk that is an app by itself, and no part of a container server.
fn is_own_disk(app: &App) -> bool {
    app.kind == "VMDisk" && part_of(&app.kind, &app.labels).is_none()
}

/// The GB of each disk that come free with the memory of the server that has it, by the disk's name. Each disk
/// counts once, with the first server that has it, and a server's disks share its free part, both by name.
fn share_disks<'apps>(apps: &'apps [App], list: &List) -> BTreeMap<&'apps str, f64> {
    let sizes: BTreeMap<&str, f64> = apps
        .iter()
        .filter(|app| is_own_disk(app))
        .map(|app| (app.name.as_str(), disk(&app.values).disk_gb))
        .collect();
    let servers: BTreeMap<&str, &App> = apps
        .iter()
        .filter(|app| app.kind == "VMInstance" && part_of(&app.kind, &app.labels).is_none())
        .map(|app| (app.name.as_str(), app))
        .collect();
    let mut free = BTreeMap::new();
    for owner in servers.values() {
        let (_, mut left) = list.find_free(server(&owner.values).memory_gb);
        for name in disk_names(&owner.values) {
            if let Some((name, size)) = sizes.get_key_value(name)
                && !free.contains_key(name)
            {
                let taken = left.min(*size);
                free.insert(*name, taken);
                left -= taken;
            }
        }
    }
    free
}

/// The names of the disks a server's settings give it.
fn disk_names(values: &Value) -> BTreeSet<&str> {
    let disks = values.get("disks").and_then(Value::as_array);
    disks
        .into_iter()
        .flatten()
        .filter_map(|disk| disk.get("name").and_then(Value::as_str))
        .collect()
}

/// A size with more vCPU than its memory allows, and the most vCPU it may have.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shape {
    pub vcpu: f64,
    pub memory_gb: f64,
    pub most: f64,
}

/// The first size in `after` with more vCPU than the price list in force now allows for its memory.
/// An app that is above the limit already keeps its size, so its other settings can still change:
/// `before` holds its settings now, or `None` for a new app.
pub fn check_shape(kind: &str, after: &Value, before: Option<&Value>) -> Option<Shape> {
    check_shape_by(kind, after, before, find_list(now()))
}

/// The first size in `after` with more vCPU than `list` allows for its memory.
fn check_shape_by(kind: &str, after: &Value, before: Option<&Value>, list: &List) -> Option<Shape> {
    let per_gb = list.vcpu_per_gb_most?;
    let most = |size: &Units| (size.memory_gb * per_gb).max(1.0);
    let had = before
        .map(|values| list_chosen(kind, values))
        .unwrap_or_default();
    let keeps = |size: &Units| {
        had.iter()
            .any(|old| size.vcpu <= old.vcpu && size.memory_gb >= old.memory_gb)
    };
    list_chosen(kind, after)
        .into_iter()
        .find(|size| size.memory_gb > 0.0 && size.vcpu > most(size) && !keeps(size))
        .map(|size| Shape {
            vcpu: size.vcpu,
            memory_gb: size.memory_gb,
            most: most(&size),
        })
}

/// The size of each server or copy that an app's settings choose. An app whose parts we size has none.
fn list_chosen(kind: &str, values: &Value) -> Vec<Units> {
    match kind {
        "VMInstance" | "KubernetesNodes" => vec![server(values)],
        "Kubernetes" => node_groups(values).map(read_type).collect(),
        "ContainerServer" => vec![container_server(values)],
        "Zulip" => vec![replica(values, "s1.small")],
        "VMDisk" | "Bucket" | "StaticSite" | "Harbor" => Vec::new(),
        _ if is_free(kind) => Vec::new(),
        _ => vec![replica(values, "")],
    }
}

/// The app a part bills with, by its `app.kubernetes.io/name` label: a container server's own
/// server and disks, or a static site's bucket. `None` for any other app.
pub fn part_of(kind: &str, labels: &Map<String, Value>) -> Option<&'static str> {
    let label = labels.get("app.kubernetes.io/name").and_then(Value::as_str);
    match (label, kind) {
        (Some("container-server"), "VMInstance" | "VMDisk") => Some("container server"),
        (Some("static-site"), "Bucket") => Some("static site"),
        _ => None,
    }
}

/// A disk's size, as units.
fn disk(values: &Value) -> Units {
    Units {
        disk_gb: size(values, "storage").unwrap_or(0.0),
        ..Units::default()
    }
}

/// The vCPU and memory of one replica, from `resources` and, for what it leaves out, the preset.
fn replica(values: &Value, fallback: &str) -> Units {
    let named = values
        .get("resourcesPreset")
        .and_then(Value::as_str)
        .unwrap_or(fallback);
    let base = preset(named).unwrap_or_default();
    let resources = values.get("resources");
    let vcpu = resources
        .and_then(|resources| resources.get("cpu"))
        .and_then(|value| from_value(value, cores))
        .unwrap_or(base.vcpu);
    let memory_gb = resources
        .and_then(|resources| resources.get("memory"))
        .and_then(|value| from_value(value, gibibytes))
        .unwrap_or(base.memory_gb);
    Units {
        vcpu,
        memory_gb,
        disk_gb: 0.0,
    }
}

/// What a Zulip install's own parts declare: the server, plus its queue and caches, plus its volume.
fn zulip(values: &Value) -> Units {
    const FIXED: Units = Units {
        vcpu: 0.45,
        memory_gb: 0.75,
        disk_gb: 0.0,
    };
    Units {
        disk_gb: size(values, "size").unwrap_or(5.0),
        ..replica(values, "s1.small")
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
    read_type(values)
}

/// The vCPU and memory of the instance type `values` name, or of the usual one.
fn read_type(values: &Value) -> Units {
    let instance = values
        .get("instanceType")
        .and_then(Value::as_str)
        .unwrap_or("u1.medium");
    instance_type(instance).unwrap_or_default()
}

/// The fewest and the most workers a pool may run. `maxReplicas` never counts below `minReplicas`.
fn counts(values: &Value, least: f64, most: Option<f64>) -> (f64, f64) {
    let floor = values
        .get("minReplicas")
        .and_then(Value::as_f64)
        .unwrap_or(least);
    let ceiling = values
        .get("maxReplicas")
        .and_then(Value::as_f64)
        .or(most)
        .unwrap_or(floor);
    (floor, ceiling.max(floor))
}

/// The node groups a cluster's settings declare.
fn node_groups(values: &Value) -> impl Iterator<Item = &Value> {
    let groups = values.get("nodeGroups").and_then(Value::as_object);
    groups.into_iter().flat_map(Map::values)
}

/// The workers of a cluster's node groups, at each group's fewest or most workers.
fn workers(values: &Value, largest: bool) -> Vec<Run> {
    node_groups(values)
        .map(|group| {
            let (least, most) = counts(group, 0.0, None);
            let disk_gb = group
                .get("ephemeralStorage")
                .and_then(|value| from_value(value, gibibytes))
                .unwrap_or(20.0);
            let each = Units {
                disk_gb,
                ..read_type(group)
            };
            (each, if largest { most } else { least })
        })
        .collect()
}

/// One worker of a worker pool: its vCPU and memory, from `resources` or its instance type,
/// and its system disk.
fn worker(values: &Value) -> Units {
    Units {
        disk_gb: size(values, "diskSize").unwrap_or(20.0),
        ..server(values)
    }
}

/// A managed service: one replica with its volume, and how many of them.
fn replicated(values: &Value) -> Run {
    let replicas = values
        .get("replicas")
        .and_then(Value::as_f64)
        .unwrap_or(1.0);
    let each = Units {
        disk_gb: size(values, "size").unwrap_or(0.0),
        ..replica(values, "")
    };
    (each, replicas)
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

    /// Every price list, oldest first.
    fn lists() -> impl Iterator<Item = &'static List> {
        std::iter::once(&catalog().first).chain(&catalog().later)
    }

    #[test]
    fn the_file_reads_and_equals_the_built_in_lists() {
        let file: Catalog = serde_json::from_str(include_str!("../catalog.json")).unwrap();
        assert_eq!(file, built_in());
        let starts: Vec<u64> = lists().map(|list| list.starts_at).collect();
        assert!(starts.is_sorted_by(|left, right| left < right));
    }

    #[test]
    fn a_list_counts_from_its_first_second() {
        let next = &catalog().later[0];
        assert_eq!(find_list(0), &catalog().first);
        assert_eq!(find_list(next.starts_at - 1), &catalog().first);
        assert_eq!(find_list(next.starts_at), next);
        assert_eq!(find_list(u64::MAX), catalog().later.last().unwrap());
    }

    #[test]
    fn counts_the_units_of_every_replica_and_part() {
        let units = |vcpu, memory_gb, disk_gb| Units {
            vcpu,
            memory_gb,
            disk_gb,
        };
        let postgres = json!({"replicas": 2, "resourcesPreset": "s1.micro", "size": "10Gi"});
        assert_eq!(estimate("Postgres", &postgres).units, units(1.0, 2.0, 20.0));
        assert_eq!(estimate("Zulip", &json!({})).units, units(1.45, 2.75, 5.0));
    }

    #[test]
    fn a_part_counts_once() {
        let site = json!({"app.kubernetes.io/name": "static-site"});
        assert_eq!(
            estimate_app("Bucket", site.as_object().unwrap(), &json!({})).note,
            "We bill it as part of its static site."
        );
        let owner = json!({"app.kubernetes.io/name": "container-server"});
        let part = estimate_app("VMInstance", owner.as_object().unwrap(), &json!({}));
        assert_eq!(part.monthly_eur, 0.0);
        assert!(estimate_app("VMInstance", &Map::new(), &json!({})).monthly_eur > 0.0);
    }

    #[test]
    fn says_how_a_price_was_reached() {
        let notes: Vec<String> = lists()
            .map(|list| estimate_by("Postgres", &json!({}), list).note)
            .collect();
        assert_eq!(
            notes,
            [
                "We price each replica's vCPU, memory and disk at the unit rates, as if you keep the app all month.",
                "We price each replica at €6 for each GB of memory, as if you keep the app all month. With each GB you get 0.5 vCPU and 5 GB of disk, up to 8 vCPU and 80 GB. Beyond that, a vCPU costs €3 and a GB of disk €0.60.",
            ]
        );
    }

    #[test]
    fn names_the_app_a_part_bills_with() {
        let server = json!({"app.kubernetes.io/name": "container-server"});
        let site = json!({"app.kubernetes.io/name": "static-site"});
        let server = server.as_object().unwrap();
        let site = site.as_object().unwrap();
        assert_eq!(part_of("VMDisk", server), Some("container server"));
        assert_eq!(part_of("VMInstance", server), Some("container server"));
        assert_eq!(part_of("Bucket", site), Some("static site"));
        assert_eq!(part_of("Postgres", server), None);
        assert_eq!(part_of("VMDisk", &serde_json::Map::new()), None);
    }

    /// The cases that this estimate and the portal's price alike.
    #[derive(Deserialize)]
    struct Shared {
        apps: Vec<Case>,
        projects: Vec<Project>,
        shapes: Vec<Shaped>,
        changes: Vec<Changed>,
    }

    /// One app, and its price by each list.
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Case {
        kind: String,
        values: Value,
        part_of: Option<String>,
        prices: BTreeMap<String, Price>,
    }

    /// `ceiling` is `monthly` when absent.
    #[derive(Deserialize)]
    struct Price {
        monthly: f64,
        ceiling: Option<f64>,
    }

    /// Apps that run together, and the price of each by each list.
    #[derive(Deserialize)]
    struct Project {
        about: String,
        apps: Vec<Named>,
        monthly: BTreeMap<String, Vec<f64>>,
    }

    #[derive(Deserialize)]
    struct Named {
        kind: String,
        name: String,
        values: Value,
    }

    /// A change, the price before and after by each list, and the disks whose price moves with it.
    #[derive(Deserialize)]
    struct Changed {
        about: String,
        kind: String,
        name: String,
        before: Option<Value>,
        after: Value,
        beside: Vec<Named>,
        prices: BTreeMap<String, (Option<f64>, f64)>,
        moves: Vec<String>,
    }

    /// An app with these settings and nothing else.
    fn make_app(kind: &str, name: &str, values: Value) -> App {
        App {
            kind: kind.into(),
            name: name.into(),
            namespace: "tenant-acme".into(),
            labels: Map::new(),
            resource_version: None,
            values,
            conditions: Vec::new(),
            version: None,
        }
    }

    /// A size, and the most vCPU it may have when it is refused.
    #[derive(Deserialize)]
    struct Shaped {
        kind: String,
        before: Option<Value>,
        after: Value,
        most: Option<f64>,
    }

    fn shared() -> Shared {
        serde_json::from_str(include_str!("../estimates.json")).unwrap()
    }

    #[test]
    fn prices_the_apps_the_portal_shares() {
        for case in shared().apps {
            let mut labels = Map::new();
            if let Some(part_of) = &case.part_of {
                labels.insert("app.kubernetes.io/name".into(), json!(part_of));
            }
            assert_eq!(case.prices.len(), lists().count());
            for list in lists() {
                let price = &case.prices[&list.from];
                let estimate = estimate_app_by(&case.kind, &labels, &case.values, list);
                let named = format!("{} {} by {}", case.kind, case.values, list.from);
                assert_eq!(estimate.monthly_eur, price.monthly, "{named}");
                assert_eq!(
                    estimate.ceiling_eur,
                    price.ceiling.unwrap_or(price.monthly),
                    "{named}"
                );
            }
        }
    }

    #[test]
    fn prices_the_projects_the_portal_shares() {
        for project in shared().projects {
            let apps: Vec<App> = project
                .apps
                .into_iter()
                .map(|app| make_app(&app.kind, &app.name, app.values))
                .collect();
            for list in lists() {
                let monthly: Vec<f64> = estimate_all_by(&apps, list)
                    .iter()
                    .map(|estimate| estimate.monthly_eur)
                    .collect();
                assert_eq!(monthly, project.monthly[&list.from], "{}", project.about);
            }
        }
    }

    #[test]
    fn prices_the_changes_the_portal_shares() {
        for changed in shared().changes {
            let make = |values: Value| make_app(&changed.kind, &changed.name, values);
            let before = changed.before.clone().map(make);
            let after = make(changed.after.clone());
            let named = changed.beside.into_iter();
            let all: Vec<App> = named
                .map(|app| make_app(&app.kind, &app.name, app.values))
                .collect();
            let apps: Vec<&App> = before.iter().chain([&after]).collect();
            // The settings a price reads are enough, and an app far from the change moves nothing.
            let mut near = find_beside(&apps, &all);
            for app in &mut near {
                app.values = price_settings(app);
            }
            for list in lists() {
                let (from, to) = changed.prices[&list.from];
                for beside in [&all, &near] {
                    let (old, new) = estimate_change_by(before.as_ref(), &after, beside, list);
                    let prices = (old.monthly_eur, new.monthly_eur);
                    assert_eq!(prices, (from.unwrap_or(0.0), to), "{}", changed.about);
                    let words = |name: &String| new.note.contains(&format!("for disk {name},"));
                    let moves = list.included.is_some() && !changed.moves.is_empty();
                    assert_eq!(changed.moves.iter().any(words), moves, "{}", new.note);
                }
            }
        }
    }

    #[test]
    fn finds_what_shares_a_free_part_and_nothing_else() {
        let server = |name: &str, disks: &[&str]| {
            let disks: Vec<Value> = disks.iter().map(|disk| json!({ "name": disk })).collect();
            make_app("VMInstance", name, json!({ "disks": disks }))
        };
        let disk = |name: &str| make_app("VMDisk", name, json!({ "storage": "10Gi" }));
        let mut made = disk("a");
        made.labels
            .insert("app.kubernetes.io/name".into(), json!("container-server"));
        let apps = [
            server("one", &["a", "b"]),
            server("two", &["b", "c"]),
            server("far", &["d"]),
            disk("a"),
            disk("b"),
            disk("c"),
            disk("d"),
            made,
        ];
        let names = |changed: &App| -> Vec<String> {
            find_beside(&[changed], &apps)
                .into_iter()
                .map(|app| app.name)
                .collect()
        };
        assert_eq!(names(&disk("a")), ["one", "two", "b", "c"]);
        assert_eq!(names(&server("far", &["d"])), ["d"]);
        assert!(names(&disk("new")).is_empty());
    }

    #[test]
    fn refuses_the_sizes_the_portal_refuses() {
        let next = &catalog().later[0];
        for shaped in shared().shapes {
            let before = shaped.before.as_ref();
            let found = check_shape_by(&shaped.kind, &shaped.after, before, next);
            let named = format!("{} {}", shaped.kind, shaped.after);
            assert_eq!(found.map(|shape| shape.most), shaped.most, "{named}");
            let first = check_shape_by(&shaped.kind, &shaped.after, before, &catalog().first);
            assert_eq!(first, None, "{named}");
        }
    }

    #[test]
    fn a_higher_maximum_of_workers_raises_the_bill() {
        let pool = json!({"minReplicas": 1, "maxReplicas": 3, "instanceType": "u1.large"});
        let before = estimate("KubernetesNodes", &pool);
        let mut grown = pool.clone();
        grown["maxReplicas"] = json!(5);
        let mut shrunk = pool.clone();
        shrunk["maxReplicas"] = json!(2);
        assert!(estimate("KubernetesNodes", &grown).raises(&before));
        assert!(!estimate("KubernetesNodes", &shrunk).raises(&before));
        assert!(before.scales());
        assert!(!estimate("Postgres", &json!({"replicas": 2})).scales());
    }

    #[test]
    fn names_no_app_kind_in_its_notes() {
        let kinds = [
            "VMInstance",
            "VMDisk",
            "Bucket",
            "Kubernetes",
            "KubernetesNodes",
            "Zulip",
            "ContainerServer",
            "StaticSite",
            "Harbor",
            "Tenant",
            "Postgres",
        ];
        let named = [
            "VMInstance",
            "VMDisk",
            "KubernetesNodes",
            "ContainerServer",
            "StaticSite",
            "Harbor",
            "Postgres",
        ];
        for kind in kinds {
            let note = estimate(kind, &json!({})).note;
            assert!(!named.iter().any(|name| note.contains(name)), "{note}");
        }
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
