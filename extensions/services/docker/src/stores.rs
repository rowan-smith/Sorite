//! Volumes and networks: what uses them, and making, joining and removing
//! them. Nothing is removed that was not named to the person: what nobody
//! uses is looked up first and removed by its name, never with `prune`,
//! which would take what came to be unused since.

use std::collections::BTreeMap;

use ide_contracts::services::{ConnectionContext, ExecRequest, OperationSink};
use ide_contracts::{
    ActionNeeds, CallContext, Cell, ContractError, DetailField, DetailSection, NodeId,
    OperationEnd, ProgramCall,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::hash::{Hash, hex};
use crate::inspect::{self, Container, nothing, said};
use crate::tree::{self, Target};
use crate::work::{self, Ran, completed, uncertain};

/// Most removed at once: a question holds that many lines, and nothing is
/// removed that it does not name.
pub const MAX_AT_ONCE: usize = 30;
/// Described with one command.
const MAX_ASKED: usize = 64;
/// Containers told of one volume or network.
const MAX_USERS: usize = 200;
/// Networks every engine has. They cannot be removed.
pub const BUILT_IN: [&str; 3] = ["bridge", "host", "none"];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Volume {
    name: String,
    driver: String,
    scope: String,
    created_at: String,
    mountpoint: String,
    #[serde(deserialize_with = "nothing")]
    options: BTreeMap<String, String>,
    #[serde(deserialize_with = "nothing")]
    labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Network {
    id: String,
    name: String,
    driver: String,
    scope: String,
    created: String,
    internal: bool,
    attachable: bool,
    #[serde(rename = "EnableIPv6")]
    has_v6: bool,
    #[serde(rename = "IPAM", deserialize_with = "nothing")]
    addresses: Addresses,
    #[serde(deserialize_with = "nothing")]
    options: BTreeMap<String, String>,
    #[serde(deserialize_with = "nothing")]
    labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Addresses {
    #[serde(deserialize_with = "nothing")]
    config: Vec<Range>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Range {
    subnet: String,
    gateway: String,
}

/// These, without those that are gone.
fn describe<T: DeserializeOwned>(
    to: &ConnectionContext,
    command: &str,
    names: &[String],
) -> Result<Vec<T>, ContractError> {
    let mut out = Vec::new();
    for some in names.chunks(MAX_ASKED) {
        let args = std::iter::once("--").chain(some.iter().map(String::as_str));
        let end = to
            .program
            .run(ExecRequest::new(ProgramCall::new(command, args)))?;
        // `no such volume: x`, `network x not found`
        let missing = end.errors.iter().all(|e| {
            let e = e.to_lowercase();
            e.trim().is_empty() || e.contains("no such") || e.contains("not found")
        });
        if end.code != Some(0) && !missing {
            return Err(said("Docker could not describe it", &end.errors));
        }
        let found: Vec<T> =
            serde_json::from_slice(&end.output).map_err(|_| inspect::unreadable())?;
        out.extend(found);
    }
    Ok(out)
}

fn volume(to: &ConnectionContext, name: &str) -> Result<Option<Volume>, ContractError> {
    let mut all: Vec<Volume> = describe(to, "volume", &[name.to_owned()])?;
    Ok(all.pop().filter(|v| v.name == name))
}

fn network(to: &ConnectionContext, id: &str) -> Result<Option<Network>, ContractError> {
    let mut all: Vec<Network> = describe(to, "network", &[id.to_owned()])?;
    Ok(all.pop().filter(|n| n.id == id))
}

/// The containers these filters find, also those that do not run.
fn users(to: &ConnectionContext, filters: &[String]) -> Result<Vec<Container>, ContractError> {
    let ids = tree::ids(to, filters)?;
    describe(to, "inspect", &ids)
}

/// The containers that have one of these volumes. Docker's filter takes a
/// part of a name and a folder in the container too.
fn users_of_volumes(
    to: &ConnectionContext,
    names: &[String],
) -> Result<Vec<Container>, ContractError> {
    let filters: Vec<String> = names.iter().map(|n| format!("volume={n}")).collect();
    let mut all = users(to, &filters)?;
    all.retain(|c| names.iter().any(|n| c.places_of(n).next().is_some()));
    Ok(all)
}

fn users_of_networks(
    to: &ConnectionContext,
    networks: &[Network],
) -> Result<Vec<Container>, ContractError> {
    let filters: Vec<String> = networks
        .iter()
        .map(|n| format!("network={}", n.id))
        .collect();
    let mut all = users(to, &filters)?;
    all.retain(|c| networks.iter().any(|n| c.joined(&n.name).is_some()));
    Ok(all)
}

fn names(all: &[Container]) -> String {
    let mut names: Vec<&str> = all.iter().map(Container::name).collect();
    names.sort_unstable();
    names.join(", ")
}

/// Which Compose project it was made for: it may be started again.
fn of_project(labels: &BTreeMap<String, String>) -> String {
    let project = labels.get(tree::PROJECT_LABEL);
    project.map_or_else(String::new, |p| format!(" of the project {p}"))
}

impl Volume {
    /// A folder or a share that Docker only leads to.
    fn elsewhere(&self) -> Option<&str> {
        self.options.get("device").map(String::as_str)
    }

    fn is_anonymous(&self) -> bool {
        self.labels.contains_key("com.docker.volume.anonymous")
    }

    fn is_local(&self) -> bool {
        matches!(&*self.driver, "" | "local")
    }

    /// What removing it does.
    fn lost(&self) -> String {
        let name = format!("{}{}", self.name, of_project(&self.labels));
        if !self.is_local() {
            format!(
                "Volume {name}: the driver {} deletes it. Sorite cannot tell what else that does",
                self.driver
            )
        } else if self.elsewhere().is_some() {
            format!("Volume {name}: removed. What it leads to is not Docker's and stays")
        } else {
            format!("Volume {name}: deleted with everything in it")
        }
    }

    fn key(&self) -> impl Iterator<Item = &str> {
        let options = self.options.iter().flat_map(|(k, v)| [&**k, &**v]);
        [&*self.name, &self.driver, &self.created_at]
            .into_iter()
            .chain(options)
    }
}

fn field(key: &str, value: impl Into<String>) -> DetailField {
    DetailField {
        key: key.into(),
        value: value.into(),
        sensitive: false,
    }
}

fn fields(title: &str, rows: Vec<DetailField>) -> Option<DetailSection> {
    let rows: Vec<_> = rows.into_iter().filter(|r| !r.value.is_empty()).collect();
    (!rows.is_empty()).then(|| DetailSection::Fields {
        title: title.into(),
        rows,
    })
}

/// Options may hold how a share is signed in to.
fn pairs(title: &str, all: &BTreeMap<String, String>, hidden: bool) -> Option<DetailSection> {
    let rows = all.iter().map(|(k, v)| DetailField {
        key: k.clone(),
        value: v.clone(),
        sensitive: hidden || inspect::may_be_secret(k) || inspect::may_be_secret(v),
    });
    fields(title, rows.collect())
}

fn table(title: &str, columns: &[&str], rows: Vec<Vec<String>>) -> DetailSection {
    if rows.is_empty() {
        return DetailSection::Text {
            title: title.into(),
            text: "No container.".into(),
        };
    }
    DetailSection::Table {
        title: title.into(),
        columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        rows: rows
            .into_iter()
            .map(|r| r.into_iter().map(Cell::Text).collect())
            .collect(),
    }
}

/// More about a volume or a network than the list says. `None`: neither.
pub fn detail(
    to: &ConnectionContext,
    target: Target<'_>,
) -> Result<Option<Vec<DetailSection>>, ContractError> {
    Ok(Some(match target {
        Target::Volume(name) => {
            let v = volume(to, name)?.ok_or_else(crate::gone)?;
            let mut rows = Vec::new();
            for c in users_of_volumes(to, &[name.to_owned()])? {
                for (place, changes) in c.places_of(name) {
                    let how = if changes { "Read and change" } else { "Read" };
                    rows.push(vec![
                        c.name().into(),
                        c.state.status.clone(),
                        place,
                        how.into(),
                    ]);
                }
            }
            rows.truncate(MAX_USERS);
            let what = fields(
                "Volume",
                vec![
                    field("Driver", &v.driver),
                    field("Scope", &v.scope),
                    field("Created", inspect::time(&v.created_at)),
                    field("On the engine's computer", &v.mountpoint),
                    field(
                        "Made by",
                        if v.is_anonymous() {
                            "Docker, without a name"
                        } else {
                            ""
                        },
                    ),
                ],
            );
            let columns = ["Container", "State", "Folder", "May"];
            what.into_iter()
                .chain([table("Used by", &columns, rows)])
                .chain(pairs("Options", &v.options, true))
                .chain(pairs("Labels", &v.labels, false))
                .collect()
        }
        Target::Network(id) => {
            let n = network(to, id)?.ok_or_else(crate::gone)?;
            let rows = users_of_networks(to, std::slice::from_ref(&n))?
                .iter()
                .take(MAX_USERS)
                .map(|c| {
                    let (address, names) = c.joined(&n.name).unwrap_or_default();
                    vec![c.name().into(), c.state.status.clone(), address, names]
                })
                .collect();
            let yes = |b: bool| if b { "Yes" } else { "No" };
            let ranges = |of: fn(&Range) -> &str| {
                let all = n.addresses.config.iter().map(of);
                all.filter(|t| !t.is_empty()).collect::<Vec<_>>().join(", ")
            };
            let what = fields(
                "Network",
                vec![
                    field("Driver", &n.driver),
                    field("Scope", &n.scope),
                    field("Addresses", ranges(|r| &r.subnet)),
                    field("Gateway", ranges(|r| &r.gateway)),
                    field("IPv6", yes(n.has_v6)),
                    field("Leads out", yes(!n.internal && n.name != "none")),
                    field("Created", inspect::time(&n.created)),
                    field("Id", &n.id),
                ],
            );
            let columns = ["Container", "State", "Address", "Other names"];
            what.into_iter()
                .chain([table("Used by", &columns, rows)])
                .chain(pairs("Options", &n.options, true))
                .chain(pairs("Labels", &n.labels, false))
                .collect()
        }
        _ => return Ok(None),
    }))
}

/// What a person wants with volumes and networks.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Wish {
    MakeVolume {
        name: String,
        driver: String,
        labels: Vec<String>,
    },
    MakeNetwork {
        name: String,
        subnet: Option<String>,
        internal: bool,
        labels: Vec<String>,
    },
    /// By name, and how many more there are that stay.
    RemoveVolumes(Vec<String>, usize),
    /// By id.
    RemoveNetworks(Vec<String>, usize),
    Join {
        network: String,
        container: String,
        alias: Option<String>,
    },
    Leave {
        network: String,
        container: String,
    },
}

fn unavailable(reason: impl Into<String>) -> ContractError {
    ContractError::Unavailable {
        reason: reason.into(),
    }
}

/// A name as Docker allows it, so that it is never taken for an option.
fn name(to: &ConnectionContext, field: &str) -> Result<String, ContractError> {
    let text = to.input.get(field).map_or("", |v| v.trim());
    let sound = text.len() <= 255
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if sound {
        Ok(text.to_owned())
    } else {
        Err(unavailable(format!(
            "`{text}` is not a name Docker takes: letters, digits and . _ -"
        )))
    }
}

fn labels(to: &ConnectionContext) -> Result<Vec<String>, ContractError> {
    let text = to.input.get("labels").map_or("", String::as_str);
    let all: Vec<String> = text
        .lines()
        .map(|l| l.trim().to_owned())
        .filter(|l| !l.is_empty())
        .collect();
    if all.len() > MAX_ASKED {
        return Err(ContractError::limit("labels"));
    }
    if let Some(wrong) = all.iter().find(|l| l.starts_with('=')) {
        return Err(unavailable(format!(
            "`{wrong}` is no label, which is key=value"
        )));
    }
    Ok(all)
}

impl Wish {
    fn of(
        to: &ConnectionContext,
        action: &str,
        nodes: &[NodeId],
    ) -> Result<Option<Self>, ContractError> {
        let given = |field: &str| {
            let text = to.input.get(field).map_or("", |v| v.trim());
            (!text.is_empty()).then(|| text.to_owned())
        };
        let ids = |volumes: bool| {
            nodes
                .iter()
                .map(|n| match Target::of(n) {
                    Some(Target::Volume(name)) if volumes => Ok(name.to_owned()),
                    Some(Target::Network(id)) if !volumes => Ok(id.to_owned()),
                    _ => Err(ContractError::Unsupported),
                })
                .collect::<Result<Vec<_>, _>>()
        };
        let one = |all: Vec<String>| match <[String; 1]>::try_from(all) {
            Ok([one]) => Ok(one),
            Err(_) => Err(ContractError::Unsupported),
        };
        Ok(Some(match action {
            "volume-create" => Self::MakeVolume {
                name: name(to, "name")?,
                driver: match given("driver") {
                    Some(_) => driver(to)?,
                    None => "local".into(),
                },
                labels: labels(to)?,
            },
            "network-create" => Self::MakeNetwork {
                name: name(to, "name")?,
                subnet: match given("subnet") {
                    Some(s)
                        if s.chars()
                            .all(|c| c.is_ascii_hexdigit() || ".:/".contains(c)) =>
                    {
                        Some(s)
                    }
                    Some(s) => {
                        return Err(unavailable(format!(
                            "`{s}` is no range of addresses, such as 10.5.0.0/16"
                        )));
                    }
                    None => None,
                },
                internal: given("internal").as_deref() == Some("true"),
                labels: labels(to)?,
            },
            "volume-remove" => Self::RemoveVolumes(ids(true)?, 0),
            "network-remove" => Self::RemoveNetworks(ids(false)?, 0),
            "volumes-unused" => {
                let named = given("named").as_deref() == Some("true");
                let (all, more) = some_of(unused_volumes(to, named)?)?;
                Self::RemoveVolumes(all, more)
            }
            "networks-unused" => {
                let (all, more) = some_of(unused_networks(to)?)?;
                Self::RemoveNetworks(all, more)
            }
            "network-connect" => Self::Join {
                network: one(ids(false)?)?,
                container: name(to, "container")?,
                alias: match given("alias") {
                    Some(_) => Some(name(to, "alias")?),
                    None => None,
                },
            },
            "network-disconnect" => Self::Leave {
                network: one(ids(false)?)?,
                container: name(to, "container")?,
            },
            _ => return Ok(None),
        }))
    }
}

/// A plugin is named like an image.
fn driver(to: &ConnectionContext) -> Result<String, ContractError> {
    let text = to.input.get("driver").map_or("", |v| v.trim());
    crate::registry::image_name(text)
        .map(str::to_owned)
        .map_err(|_| unavailable(format!("`{text}` is no name of a driver")))
}

/// The volumes no container has, by name.
fn unused_volumes(to: &ConnectionContext, named: bool) -> Result<Vec<String>, ContractError> {
    let all = tree::volumes_nobody_has(to)?;
    let mut all: Vec<Volume> = describe(to, "volume", &all)?;
    all.retain(|v| named || v.is_anonymous());
    let mut names: Vec<String> = all.into_iter().map(|v| v.name).collect();
    names.sort_unstable();
    Ok(names)
}

/// By id. Docker's own list leaves out who does not run at the moment.
fn unused_networks(to: &ConnectionContext) -> Result<Vec<String>, ContractError> {
    let mut all: Vec<Network> = describe(to, "network", &tree::networks_nobody_has(to)?)?;
    let users = users_of_networks(to, &all)?;
    all.retain(|n| {
        !BUILT_IN.contains(&&*n.name) && !users.iter().any(|c| c.joined(&n.name).is_some())
    });
    Ok(all.into_iter().map(|n| n.id).collect())
}

/// As many as one question names, and how many are left.
pub fn some_of<T>(mut all: Vec<T>) -> Result<(Vec<T>, usize), ContractError> {
    if all.is_empty() {
        return Err(unavailable("there is none that nothing uses"));
    }
    let more = all.len().saturating_sub(MAX_AT_ONCE);
    all.truncate(MAX_AT_ONCE);
    Ok((all, more))
}

/// What the person reads of those.
pub fn left(more: usize) -> Option<String> {
    (more > 0).then(|| format!("{more} more that nothing uses stay for now"))
}

/// What it would do. `call` does it.
struct Plan {
    lines: Vec<String>,
    elevated: Option<String>,
    hash: Hash,
    call: ProgramCall,
    /// Each thing that goes, as the person knows it.
    goes: Vec<String>,
}

fn plan(to: &ConnectionContext, wish: &Wish) -> Result<Plan, ContractError> {
    let mut lines = Vec::new();
    let mut hash = Hash::default();
    let mut elevated = None;
    let mut goes = Vec::new();
    let with = |labels: &[String]| -> Vec<String> {
        labels.iter().map(|l| format!("--label={l}")).collect()
    };
    let call = match wish {
        Wish::MakeVolume {
            name,
            driver,
            labels,
        } => {
            // Docker would say that all is well and give the old one.
            if volume(to, name)?.is_some() {
                return Err(unavailable(format!("there is a volume {name} already")));
            }
            lines.push(format!("Volume {name}: created, empty"));
            if driver != "local" {
                elevated = Some(format!(
                    "The driver {driver} is a program of the engine. Sorite cannot tell what it \
                     does or where it keeps the data."
                ));
            }
            let mut args = vec![format!("--driver={driver}")];
            args.extend(with(labels));
            args.extend(["--".into(), name.clone()]);
            ProgramCall::new("volume-create", args)
        }
        Wish::MakeNetwork {
            name,
            subnet,
            internal,
            labels,
        } => {
            let there: Vec<Network> = describe(to, "network", std::slice::from_ref(name))?;
            if there.iter().any(|n| n.name == *name) {
                return Err(unavailable(format!("there is a network {name} already")));
            }
            lines.push(format!("Network {name}: created"));
            lines.push(if *internal {
                "Containers in it reach only each other".into()
            } else {
                "Containers in it reach each other, and other computers through this one".into()
            });
            let mut args = vec!["--driver=bridge".to_owned()];
            args.extend(subnet.iter().map(|s| format!("--subnet={s}")));
            if *internal {
                args.push("--internal".into());
            }
            args.extend(with(labels));
            args.extend(["--".into(), name.clone()]);
            ProgramCall::new("network-create", args)
        }
        Wish::RemoveVolumes(names_, more) => {
            let all: Vec<Volume> = describe(to, "volume", names_)?;
            let users = users_of_volumes(to, names_)?;
            for name in names_ {
                let v = all
                    .iter()
                    .find(|v| v.name == *name)
                    .ok_or_else(crate::gone)?;
                let by = users.iter().filter(|c| c.places_of(name).next().is_some());
                let by: Vec<_> = by.cloned().collect();
                if !by.is_empty() {
                    return Err(unavailable(format!(
                        "the volume {name} belongs to {}. Remove that first",
                        names(&by)
                    )));
                }
                lines.push(v.lost());
                goes.push(name.clone());
                for part in v.key() {
                    hash.add(part.as_bytes());
                }
            }
            lines.extend(left(*more));
            let args = std::iter::once("--".to_owned()).chain(names_.iter().cloned());
            ProgramCall::new("volume-rm", args)
        }
        Wish::RemoveNetworks(ids, more) => {
            let all: Vec<Network> = describe(to, "network", ids)?;
            let users = users_of_networks(to, &all)?;
            for id in ids {
                let n = all.iter().find(|n| n.id == *id).ok_or_else(crate::gone)?;
                if BUILT_IN.contains(&&*n.name) {
                    return Err(unavailable(format!("Docker itself needs {}", n.name)));
                }
                // One that does not run would not start again without it.
                let by = users.iter().filter(|c| c.joined(&n.name).is_some());
                let by: Vec<_> = by.cloned().collect();
                if !by.is_empty() {
                    return Err(unavailable(format!(
                        "{} is in the network {}. Disconnect or remove that first",
                        names(&by),
                        n.name
                    )));
                }
                lines.push(format!(
                    "Network {}{}: deleted",
                    n.name,
                    of_project(&n.labels)
                ));
                goes.push(n.name.clone());
            }
            lines.extend(left(*more));
            let args = std::iter::once("--".to_owned()).chain(ids.iter().cloned());
            ProgramCall::new("network-rm", args)
        }
        Wish::Join {
            network: id,
            container,
            alias,
        } => {
            let n = network(to, id)?.ok_or_else(crate::gone)?;
            let c = one_container(to, container)?;
            if c.joined(&n.name).is_some() {
                return Err(unavailable(format!(
                    "{} is in the network {} already",
                    c.name(),
                    n.name
                )));
            }
            let there = users_of_networks(to, std::slice::from_ref(&n))?;
            lines.push(if there.is_empty() {
                format!("{} joins {}. No other container is in it", c.name(), n.name)
            } else {
                format!(
                    "{} joins {}. It and these reach each other then: {}",
                    c.name(),
                    n.name,
                    names(&there)
                )
            });
            if n.driver != "bridge" {
                lines.push(format!(
                    "The network is of the kind {}: other computers may be in it",
                    n.driver
                ));
            } else if !n.internal {
                lines.push(format!("{} can reach other computers through it", c.name()));
            }
            hash.add(c.id.as_bytes());
            let mut args: Vec<String> = alias.iter().map(|a| format!("--alias={a}")).collect();
            args.extend(["--".into(), n.id.clone(), c.id.clone()]);
            ProgramCall::new("network-connect", args)
        }
        Wish::Leave {
            network: id,
            container,
        } => {
            let n = network(to, id)?.ok_or_else(crate::gone)?;
            let c = one_container(to, container)?;
            if c.joined(&n.name).is_none() {
                return Err(unavailable(format!(
                    "{} is not in the network {}",
                    c.name(),
                    n.name
                )));
            }
            let mut others = users_of_networks(to, std::slice::from_ref(&n))?;
            others.retain(|o| o.id != c.id);
            lines.push(if others.is_empty() {
                format!("{} leaves {}", c.name(), n.name)
            } else {
                format!(
                    "{} leaves {}. It and these do not reach each other there any more: {}",
                    c.name(),
                    n.name,
                    names(&others)
                )
            });
            hash.add(c.id.as_bytes());
            ProgramCall::new("network-disconnect", ["--".into(), n.id, c.id.clone()])
        }
    };
    for part in std::iter::once(&call.command)
        .chain(&call.args)
        .chain(&lines)
        .chain(&elevated)
    {
        hash.add(part.as_bytes());
    }
    Ok(Plan {
        lines,
        elevated,
        hash,
        call,
        goes,
    })
}

fn one_container(to: &ConnectionContext, name: &str) -> Result<Container, ContractError> {
    let mut all: Vec<Container> = describe(to, "inspect", &[name.to_owned()])?;
    all.pop()
        .ok_or_else(|| unavailable(format!("there is no container {name}")))
}

/// `None`: not an action on volumes or networks.
pub fn needs(
    to: &ConnectionContext,
    action: &str,
    nodes: &[NodeId],
) -> Result<Option<ActionNeeds>, ContractError> {
    let Some(wish) = Wish::of(to, action, nodes)? else {
        return Ok(None);
    };
    let plan = plan(to, &wish)?;
    Ok(Some(ActionNeeds {
        classes: plan
            .elevated
            .is_some()
            .then_some(ide_contracts::ServiceClass::Execute)
            .into_iter()
            .collect(),
        elevated: plan.elevated,
        changes: plan.lines,
        plan: Some(hex(&plan.hash.end())),
    }))
}

/// `None`: not an action on volumes or networks.
pub fn invoke(
    cx: &CallContext,
    to: &ConnectionContext,
    action: &str,
    nodes: &[NodeId],
    progress: &OperationSink,
) -> Result<Option<OperationEnd>, ContractError> {
    let Some(wish) = Wish::of(to, action, nodes)? else {
        return Ok(None);
    };
    let Plan {
        hash, call, goes, ..
    } = plan(to, &wish)?;
    if to.agreed.as_deref() != Some(&*hex(&hash.end())) {
        return Err(ContractError::Stale);
    }
    if cx.cancel().is_cancelled() {
        return Ok(Some(OperationEnd::CancelledLocally));
    }
    let wrong = match work::run(to, call, progress, "the engine had been asked already")? {
        Ran::Well(_) => None,
        Ran::Badly(wrong) => Some(wrong),
        Ran::Unknown(end) => return Ok(Some(end)),
    };
    // Each removal stands for itself: some can be done when one is not.
    let left = match &wish {
        Wish::RemoveVolumes(names, _) => Some(describe::<Volume>(to, "volume", names)?.len()),
        Wish::RemoveNetworks(ids, _) => Some(describe::<Network>(to, "network", ids)?.len()),
        _ => None,
    };
    if let Some(left) = left {
        let gone = goes.len().saturating_sub(left);
        return match (gone, left, wrong) {
            (1, 0, _) => Ok(Some(completed(format!("{} is gone", goes[0])))),
            (n, 0, _) => Ok(Some(completed(format!("{n} are gone")))),
            (0, _, Some(wrong)) => Err(work::failed(&wrong)),
            (n, left, wrong) => Err(work::in_part(n, left, &wrong.unwrap_or_default())),
        };
    }
    if let Some(wrong) = wrong {
        return Err(work::failed(&wrong));
    }
    let done = match &wish {
        Wish::MakeVolume { name, .. } => volume(to, name)?.is_some(),
        Wish::MakeNetwork { name, .. } => {
            let all: Vec<Network> = describe(to, "network", std::slice::from_ref(name))?;
            all.iter().any(|n| n.name == *name)
        }
        Wish::Join {
            network: id,
            container,
            ..
        }
        | Wish::Leave {
            network: id,
            container,
        } => {
            let n = network(to, id)?.ok_or_else(crate::gone)?;
            let is_in = one_container(to, container)?.joined(&n.name).is_some();
            is_in == matches!(wish, Wish::Join { .. })
        }
        Wish::RemoveVolumes(..) | Wish::RemoveNetworks(..) => true,
    };
    if !done {
        return Ok(Some(uncertain("the engine does not show it")));
    }
    Ok(Some(completed(match &wish {
        Wish::MakeVolume { name, .. } | Wish::MakeNetwork { name, .. } => {
            format!("{name} is there")
        }
        Wish::Join { container, .. } => format!("{container} is connected"),
        _ => "Disconnected".into(),
    })))
}
