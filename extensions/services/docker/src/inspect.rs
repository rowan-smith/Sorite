//! What `docker container inspect` says about one container: its details,
//! and what it can do outside itself.

use std::collections::{BTreeMap, BTreeSet};

use ide_contracts::services::{ConnectionContext, ExecRequest};
use ide_contracts::{Cell, ContractError, DetailField, DetailSection, ProgramCall};
use serde::{Deserialize, Deserializer};

use crate::tree::Now;

/// Only what is shown is kept; the rest of a long answer is passed over.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Container {
    pub id: String,
    name: String,
    created: String,
    #[serde(deserialize_with = "nothing")]
    path: String,
    #[serde(deserialize_with = "nothing")]
    args: Vec<String>,
    pub state: State,
    restart_count: u64,
    pub platform: String,
    #[serde(deserialize_with = "nothing")]
    pub host_config: HostConfig,
    #[serde(deserialize_with = "nothing")]
    pub mounts: Vec<Mount>,
    #[serde(deserialize_with = "nothing")]
    config: Config,
    #[serde(deserialize_with = "nothing")]
    network_settings: NetworkSettings,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct State {
    pub status: String,
    pub exit_code: i64,
    pub error: String,
    #[serde(rename = "OOMKilled")]
    pub oom_killed: bool,
    started_at: String,
    finished_at: String,
    #[serde(deserialize_with = "nothing")]
    health: Health,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Health {
    status: String,
    failing_streak: u64,
    #[serde(deserialize_with = "nothing")]
    log: Vec<Check>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Check {
    exit_code: i64,
    output: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct HostConfig {
    #[serde(deserialize_with = "nothing")]
    restart_policy: RestartPolicy,
    pub network_mode: String,
    pub pid_mode: String,
    pub ipc_mode: String,
    #[serde(rename = "UTSMode")]
    pub uts_mode: String,
    pub userns_mode: String,
    pub privileged: bool,
    #[serde(deserialize_with = "nothing")]
    pub cap_add: Vec<String>,
    #[serde(deserialize_with = "nothing")]
    pub security_opt: Vec<String>,
    /// `None` is the usual list, or none because it is privileged.
    masked_paths: Option<Vec<String>>,
    readonly_paths: Option<Vec<String>>,
    #[serde(deserialize_with = "nothing")]
    pub devices: Vec<Device>,
    #[serde(deserialize_with = "nothing")]
    device_requests: Vec<serde::de::IgnoredAny>,
    #[serde(deserialize_with = "nothing")]
    pub device_cgroup_rules: Vec<String>,
    memory: i64,
    nano_cpus: i64,
    /// What starts the container. Another one than usual decides what it
    /// is kept from.
    pub runtime: String,
    /// The same as `device_requests`, for one that is only planned.
    #[serde(skip)]
    pub wants_devices: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct RestartPolicy {
    name: String,
    maximum_retry_count: u64,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Device {
    pub path_on_host: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct Mount {
    pub r#type: String,
    pub name: String,
    pub source: String,
    pub destination: String,
    /// What keeps a volume.
    pub driver: String,
    #[serde(rename = "RW")]
    pub rw: bool,
    /// The place a volume really is, when it was made to be another one.
    #[serde(skip)]
    pub device: String,
}

/// How a volume was made.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct Volume {
    pub name: String,
    pub driver: String,
    /// They can hold a password, for a volume on another computer.
    #[serde(deserialize_with = "nothing")]
    pub options: BTreeMap<String, String>,
}

impl HostConfig {
    /// What can be shared with the computer or with another container.
    fn shares(&mut self) -> [&mut String; 3] {
        [
            &mut self.network_mode,
            &mut self.pid_mode,
            &mut self.ipc_mode,
        ]
    }
}

/// The container whose share this one uses.
fn other(mode: &str) -> Option<&str> {
    mode.strip_prefix("container:")
}

impl Volume {
    /// A volume can be a folder or a device of the computer under another
    /// name. One in memory is not.
    pub fn device(self) -> Option<(String, String)> {
        let kind = self.options.get("type").map_or("", String::as_str);
        let device = self.options.get("device").filter(|d| !d.is_empty())?;
        (kind != "tmpfs").then(|| (self.name, device.clone()))
    }
}

#[derive(Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Config {
    image: String,
    user: String,
    tty: bool,
    working_dir: String,
    #[serde(deserialize_with = "nothing")]
    env: Vec<String>,
    #[serde(deserialize_with = "nothing")]
    labels: BTreeMap<String, String>,
}

/// Its variables and labels can be secrets, so they are never printed.
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config").finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct NetworkSettings {
    #[serde(deserialize_with = "nothing")]
    ports: BTreeMap<String, Option<Vec<Published>>>,
    #[serde(deserialize_with = "nothing")]
    networks: BTreeMap<String, Option<Joined>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Published {
    host_ip: String,
    host_port: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Joined {
    #[serde(rename = "IPAddress")]
    address: String,
    #[serde(rename = "GlobalIPv6Address")]
    address_v6: String,
    #[serde(rename = "Aliases", deserialize_with = "nothing")]
    aliases: Vec<String>,
}

/// Docker writes `null` for an empty list.
pub fn nothing<'de, D, T>(from: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(from)?.unwrap_or_default())
}

/// These containers, without those that are gone, and where their volumes
/// really are.
pub fn read(to: &ConnectionContext, ids: &[&str]) -> Result<Vec<Container>, ContractError> {
    let mut found = containers(to, ids)?;
    let names: BTreeSet<String> = found
        .iter()
        .flat_map(|c| &c.mounts)
        .filter(|m| m.r#type == "volume" && !m.name.is_empty())
        .map(|m| m.name.clone())
        .collect();
    let names: Vec<String> = names.into_iter().collect();
    let mut devices = BTreeMap::new();
    for some in names.chunks(MAX_VOLUMES) {
        devices.extend(volumes(to, some)?.into_iter().filter_map(Volume::device));
    }
    for mount in found.iter_mut().flat_map(|c| &mut c.mounts) {
        if mount.r#type == "volume" {
            mount.device = devices.get(&mount.name).cloned().unwrap_or_default();
        }
    }
    follow_shares(&mut found, |ids| containers(to, ids))?;
    Ok(found)
}

/// Containers that use the share of one that uses the share of another.
const MAX_SHARES: usize = 4;

/// A container that uses another one's network has what that one has, which
/// may be the network of the computer.
fn follow_shares(
    found: &mut [Container],
    read: impl Fn(&[&str]) -> Result<Vec<Container>, ContractError>,
) -> Result<(), ContractError> {
    for _ in 0..MAX_SHARES {
        let ids: BTreeSet<String> = found
            .iter_mut()
            .flat_map(|c| c.host_config.shares())
            .filter_map(|mode| other(mode))
            .filter(|id| crate::tree::is_id(id))
            .map(str::to_owned)
            .collect();
        if ids.is_empty() {
            break;
        }
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut others: BTreeMap<String, HostConfig> = read(&ids)?
            .into_iter()
            .map(|c| (c.id, c.host_config))
            .collect();
        for c in found.iter_mut() {
            for (at, mode) in c.host_config.shares().into_iter().enumerate() {
                let Some(id) = other(mode).filter(|id| crate::tree::is_id(id)) else {
                    continue;
                };
                // Without the other one, this one cannot start.
                *mode = others
                    .get_mut(id)
                    .map(|o| o.shares()[at].clone())
                    .unwrap_or_default();
            }
        }
    }
    // Nobody could follow it to its end.
    for mode in found.iter_mut().flat_map(|c| c.host_config.shares()) {
        if other(mode).is_some() {
            "host".clone_into(mode);
        }
    }
    Ok(())
}

/// Volumes asked about with one command.
const MAX_VOLUMES: usize = 64;
const VOLUME_FORMAT: &str =
    r#"{"name":{{json .Name}},"driver":{{json .Driver}},"options":{{json .Options}}}"#;

fn volumes(to: &ConnectionContext, names: &[String]) -> Result<Vec<Volume>, ContractError> {
    described(to, names, false)
}

/// Those of these volumes that are there.
pub fn volumes_there(
    to: &ConnectionContext,
    names: &[String],
) -> Result<Vec<Volume>, ContractError> {
    let mut out = Vec::new();
    for some in names.chunks(MAX_VOLUMES) {
        out.extend(described(to, some, true)?);
    }
    Ok(out)
}

fn described(
    to: &ConnectionContext,
    names: &[String],
    some_missing: bool,
) -> Result<Vec<Volume>, ContractError> {
    let args = ["--format", VOLUME_FORMAT, "--"]
        .into_iter()
        .chain(names.iter().map(String::as_str));
    let end = to
        .program
        .run(ExecRequest::new(ProgramCall::new("volume", args)))?;
    let only_missing = || {
        end.errors
            .iter()
            .all(|e| e.trim().is_empty() || e.to_lowercase().contains("no such volume"))
    };
    if end.code != Some(0) && !(some_missing && only_missing()) {
        return Err(said("Docker could not describe its volumes", &end.errors));
    }
    end.output
        .split(|b| *b == b'\n')
        .filter(|line| !line.trim_ascii().is_empty())
        .map(|line| serde_json::from_slice(line).map_err(|_| unreadable()))
        .collect()
}

pub fn unreadable() -> ContractError {
    ContractError::Unavailable {
        reason: "the installed Docker program described it in a way Sorite cannot read".into(),
    }
}

fn containers(to: &ConnectionContext, ids: &[&str]) -> Result<Vec<Container>, ContractError> {
    let end = to.program.run(ExecRequest::new(ProgramCall::new(
        "inspect",
        ids.iter().copied(),
    )))?;
    // What is there is told also when something else is missing.
    let found: Option<Vec<Container>> = serde_json::from_slice(&end.output).ok();
    let missing = end
        .errors
        .iter()
        .all(|e| e.trim().is_empty() || e.to_lowercase().contains("no such container"));
    if end.code != Some(0) && !missing {
        return Err(said("Docker could not describe it", &end.errors));
    }
    found.ok_or_else(unreadable)
}

/// How these containers are, from each one's own state and not from the
/// engine's list. Without those that are gone.
pub fn now(to: &ConnectionContext, ids: &[&str]) -> Result<Vec<Now>, ContractError> {
    let found = containers(to, ids)?;
    if found.iter().any(|c| c.state.status.is_empty()) {
        return Err(unreadable());
    }
    let ended = |s: &State| matches!(s.status.as_str(), "exited" | "dead");
    Ok(found
        .into_iter()
        .map(|c| Now {
            code: if ended(&c.state) {
                c.state.exit_code.to_string()
            } else {
                String::new()
            },
            id: c.id,
            state: c.state.status,
        })
        .collect())
}

/// An error with Docker's own words.
pub fn said(what: &str, errors: &[String]) -> ContractError {
    ContractError::Unavailable {
        reason: format!("{what}. It said: {}", errors.join(" ")),
    }
}

fn field(key: &str, value: impl Into<String>) -> DetailField {
    DetailField {
        key: key.into(),
        value: value.into(),
        sensitive: false,
    }
}

fn fields(title: &str, rows: impl IntoIterator<Item = DetailField>) -> Option<DetailSection> {
    let rows: Vec<_> = rows.into_iter().filter(|r| !r.value.is_empty()).collect();
    (!rows.is_empty()).then(|| DetailSection::Fields {
        title: title.into(),
        rows,
    })
}

fn table(title: &str, columns: &[&str], rows: Vec<Vec<Cell>>) -> Option<DetailSection> {
    (!rows.is_empty()).then(|| DetailSection::Table {
        title: title.into(),
        columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        rows,
    })
}

fn text(value: impl Into<String>) -> Cell {
    Cell::Text(value.into())
}

/// Whether text may hold a secret. Rather too often than not: the person
/// can still look.
pub fn may_be_secret(text: &str) -> bool {
    const NAMES: [&str; 11] = [
        "passw",
        "passphrase",
        "pwd",
        "secret",
        "token",
        "credential",
        "apikey",
        "api_key",
        "api-key",
        "private",
        "auth",
    ];
    let small = text.to_lowercase();
    // `scheme://user:password@host`
    let address = small.split("://").skip(1).any(|rest| {
        let host = rest.split(['/', ' ', '?']).next().unwrap_or_default();
        host.contains('@')
    });
    address || small.contains("bearer ") || NAMES.iter().any(|n| small.contains(n))
}

/// A time as Docker writes it, without the part of a second. The year 1
/// stands for never.
pub fn time(text: &str) -> String {
    if text.starts_with("0001-") {
        return String::new();
    }
    match (text.get(..10), text.get(11..19)) {
        (Some(day), Some(time)) if text.ends_with('Z') => format!("{day} {time} UTC"),
        _ => text.to_owned(),
    }
}

/// One argument as a person would write it.
fn quoted(argument: &str) -> String {
    let plain = |c: char| c.is_alphanumeric() || "-_=./:,@%+".contains(c);
    if !argument.is_empty() && argument.chars().all(plain) {
        argument.to_owned()
    } else {
        format!("{argument:?}")
    }
}

fn size(bytes: i64) -> String {
    #[allow(clippy::cast_precision_loss, reason = "shown with one decimal")]
    let mib = bytes as f64 / (1024.0 * 1024.0);
    if mib >= 1024.0 {
        format!("{:.1} GiB", mib / 1024.0)
    } else {
        format!("{mib:.0} MiB")
    }
}

impl Mount {
    /// Where it is on the computer of the engine.
    fn place(&self) -> &str {
        if self.device.is_empty() {
            &self.source
        } else {
            &self.device
        }
    }
}

impl Container {
    pub fn name(&self) -> &str {
        self.name.trim_start_matches('/')
    }

    /// Where a volume is inside it, and whether it may change it.
    pub fn places_of(&self, volume: &str) -> impl Iterator<Item = (String, bool)> {
        let is_it = move |m: &&Mount| m.r#type == "volume" && m.name == volume;
        self.mounts
            .iter()
            .filter(is_it)
            .map(|m| (m.destination.clone(), m.rw))
    }

    /// Its addresses in a network and what it is called there, if it is in
    /// it. One that does not run has no address.
    pub fn joined(&self, network: &str) -> Option<(String, String)> {
        let joined = self.network_settings.networks.get(network)?;
        let j = joined.clone().unwrap_or_default();
        let addresses = [j.address, j.address_v6];
        let addresses = addresses.iter().filter(|a| !a.is_empty());
        let addresses: Vec<&str> = addresses.map(String::as_str).collect();
        Some((addresses.join(", "), j.aliases.join(", ")))
    }

    /// What it can do on the computer the engine runs on, in words. Empty
    /// for a container that has only what every container has.
    pub fn reach(&self) -> Vec<String> {
        let c = &self.host_config;
        let mut out = Vec::new();
        if c.privileged {
            out.push("is privileged, so it can do what an administrator can".to_owned());
        }
        let is_socket = |m: &Mount| {
            [&m.source, &m.destination, &m.device]
                .iter()
                .any(|p| p.ends_with("docker.sock") || p.ends_with("docker_engine"))
        };
        if self.mounts.iter().any(is_socket) {
            out.push("can control Docker itself".into());
        }
        let folders = |changes: bool| {
            self.mounts
                .iter()
                .filter(|m| matches!(m.r#type.as_str(), "bind" | "npipe") || !m.device.is_empty())
                .filter(|m| m.rw == changes && !is_socket(m))
                .map(Mount::place)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let (changed, read) = (folders(true), folders(false));
        for (verb, places) in [("change", changed), ("read", read)] {
            if !places.is_empty() {
                out.push(format!("can {verb} {places}"));
            }
        }
        let kept = self.mounts.iter().filter(|m| m.device.is_empty());
        for m in kept {
            match m.r#type.as_str() {
                "volume" if !matches!(m.driver.as_str(), "" | "local") => {
                    out.push(format!(
                        "uses the volume {} of the driver {}",
                        m.name, m.driver
                    ));
                }
                "bind" | "npipe" | "volume" | "tmpfs" | "image" => {}
                other => out.push(format!("uses storage of the kind `{other}`")),
            }
        }
        // Both start a container the usual way.
        if !matches!(
            c.runtime.as_str(),
            "" | "runc" | "crun" | "io.containerd.runc.v2"
        ) {
            out.push(format!("is started by the runtime {}", c.runtime));
        }
        let mut devices: Vec<&str> = c.devices.iter().map(|d| d.path_on_host.as_str()).collect();
        if c.wants_devices || !c.device_requests.is_empty() {
            devices.push("a graphics card or another device");
        }
        devices.extend(c.device_cgroup_rules.iter().map(String::as_str));
        if !devices.is_empty() {
            out.push(format!("uses {}", devices.join(", ")));
        }
        if !c.cap_add.is_empty() {
            out.push(format!("has the extra rights {}", c.cap_add.join(", ")));
        }
        let shared: Vec<&str> = [
            (&c.network_mode, "network"),
            (&c.pid_mode, "processes"),
            (&c.ipc_mode, "shared memory"),
            (&c.uts_mode, "name"),
            (&c.userns_mode, "users"),
        ]
        .iter()
        .filter(|(mode, _)| *mode == "host")
        .map(|(_, what)| *what)
        .collect();
        if !shared.is_empty() {
            out.push(format!("shares this computer's {}", shared.join(", ")));
        }
        // Every choice about protection counts but those known to add some:
        // a new one should ask, not pass.
        let (mut off, mut own) = (Vec::new(), Vec::new());
        for option in &c.security_opt {
            let (name, value) = option.split_once(['=', ':']).unwrap_or((option, ""));
            if name == "no-new-privileges" || matches!(value, "builtin" | "docker-default") {
            } else if value.contains("unconfined") || value.contains("disable") {
                off.push(option.as_str());
            } else if value.starts_with('{') {
                // A whole list of rules.
                own.push(name);
            } else {
                own.push(option);
            }
        }
        // Docker keeps this choice only as lists that are empty.
        let bare = |paths: &Option<Vec<String>>| paths.as_ref().is_some_and(Vec::is_empty);
        if bare(&c.masked_paths) || bare(&c.readonly_paths) {
            off.push("systempaths=unconfined");
        }
        if !off.is_empty() {
            out.push(format!("runs without a protection ({})", off.join(", ")));
        }
        if !own.is_empty() {
            out.push(format!(
                "has its own rules for protection ({})",
                own.join(", ")
            ));
        }
        out
    }

    pub fn detail(&self) -> Vec<DetailSection> {
        let (s, c, h) = (&self.state, &self.config, &self.host_config);
        let ended = s.status == "exited" || s.status == "dead";
        let command = std::iter::once(&self.path)
            .chain(&self.args)
            .filter(|a| !a.is_empty())
            .map(|a| quoted(a))
            .collect::<Vec<_>>()
            .join(" ");
        let restart = match h.restart_policy.name.as_str() {
            "" | "no" => String::new(),
            "on-failure" if h.restart_policy.maximum_retry_count > 0 => format!(
                "after a failure, {} times",
                h.restart_policy.maximum_retry_count
            ),
            "on-failure" => "after a failure".into(),
            "always" => "always".into(),
            "unless-stopped" => "unless it was stopped".into(),
            other => other.into(),
        };
        let limit = |set: bool, words: String| if set { words } else { String::new() };
        #[allow(clippy::cast_precision_loss, reason = "shown with two decimals")]
        let cpus = h.nano_cpus as f64 / 1e9;
        let last = s.health.log.last();
        let checked = last.map_or_else(String::new, |l| l.output.trim().to_owned());
        let hidden = |mut field: DetailField| {
            field.sensitive = may_be_secret(&field.key) || may_be_secret(&field.value);
            field
        };
        let state = [
            field("Status", s.status.clone()),
            field("Image", c.image.clone()),
            field("Exit code", limit(ended, s.exit_code.to_string())),
            field(
                "Memory",
                limit(s.oom_killed, "It was ended because memory ran out".into()),
            ),
            hidden(field("Error", s.error.clone())),
            field("Started", time(&s.started_at)),
            field("Ended", limit(ended, time(&s.finished_at))),
            field(
                "Restarts",
                limit(self.restart_count > 0, self.restart_count.to_string()),
            ),
            field("Created", time(&self.created)),
            field("Id", self.id.clone()),
        ];
        let runs = [
            hidden(field("Command", command)),
            field("Folder", c.working_dir.clone()),
            field("User", c.user.clone()),
            field("Terminal", if c.tty { "Yes" } else { "" }),
            field("Starts again", restart),
            field("Memory limit", limit(h.memory > 0, size(h.memory))),
            field(
                "Processor limit",
                limit(h.nano_cpus > 0, format!("{cpus:.2} cores")),
            ),
        ];
        let health = [
            field("Health", s.health.status.clone()),
            field(
                "Failed in a row",
                limit(
                    s.health.failing_streak > 0,
                    s.health.failing_streak.to_string(),
                ),
            ),
            field(
                "Last exit code",
                last.map_or_else(String::new, |l| l.exit_code.to_string()),
            ),
            hidden(field("Last output", checked)),
        ];
        let ports = self
            .network_settings
            .ports
            .iter()
            .flat_map(|(inside, outside)| {
                let outside = outside.as_deref().unwrap_or_default();
                let one = |place: String| vec![text(inside.clone()), text(place)];
                if outside.is_empty() {
                    vec![one("not published".into())]
                } else {
                    outside
                        .iter()
                        .map(|p| one(address(&p.host_ip, &p.host_port)))
                        .collect()
                }
            })
            .collect();
        let mounts = self
            .mounts
            .iter()
            .map(|m| {
                // The folder of a volume is the engine's own business,
                // unless it is another one.
                let from = match (m.name.as_str(), m.device.as_str()) {
                    ("", _) => m.source.clone(),
                    (name, "") => name.to_owned(),
                    (name, device) => format!("{name} ({device})"),
                };
                vec![
                    text(m.destination.clone()),
                    text(from),
                    text(m.r#type.clone()),
                    text(if m.rw { "read and write" } else { "read only" }),
                ]
            })
            .collect();
        let networks = self
            .network_settings
            .networks
            .iter()
            .map(|(name, joined)| {
                let joined = joined.clone().unwrap_or_default();
                let addresses = [joined.address, joined.address_v6];
                let addresses: Vec<_> = addresses.into_iter().filter(|a| !a.is_empty()).collect();
                vec![
                    text(name.clone()),
                    text(addresses.join(", ")),
                    text(joined.aliases.join(", ")),
                ]
            })
            .collect();
        // Whatever it is called: a variable is where secrets are given.
        let environment = c.env.iter().map(|line| {
            let (name, value) = line.split_once('=').unwrap_or((line, ""));
            DetailField {
                sensitive: true,
                ..field(name, value)
            }
        });
        let labels = c.labels.iter().map(|(k, v)| hidden(field(k, v.clone())));
        let reach = self.reach().join("\n");
        [
            fields("Container", state),
            fields("Rights on this computer", [field("This container", reach)]),
            fields("Health check", health),
            fields("How it runs", runs),
            fields("Environment", environment),
            table("Ports", &["In the container", "On this computer"], ports),
            table(
                "Mounts",
                &["In the container", "From", "Kind", "Access"],
                mounts,
            ),
            table("Networks", &["Name", "Address", "Also called"], networks),
            fields("Labels", labels),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// `0.0.0.0:8080`, `[::]:8080`.
fn address(ip: &str, port: &str) -> String {
    match ip {
        "" => port.to_owned(),
        ip if ip.contains(':') => format!("[{ip}]:{port}"),
        ip => format!("{ip}:{port}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn container(json: &str) -> Container {
        serde_json::from_str(json).unwrap()
    }

    fn words(c: &Container) -> String {
        format!("{:?}", c.detail())
    }

    #[test]
    fn values_that_can_be_secrets_are_hidden_and_never_printed() {
        let c = container(
            r#"{"Id":"ab12","Name":"/web","Path":"serve","Args":["--password","hunter2"],
                "Config":{"Env":["PLAIN=one-value","DB_PASSWORD=hunter2"],
                  "Labels":{"team":"shop","deploy.token":"hunter2","url":"https://a:hunter2@x"}},
                "State":{"Status":"running","Health":{"Status":"unhealthy","FailingStreak":2,
                  "Log":[{"ExitCode":1,"Output":"token hunter2 refused\n"}]}}}"#,
        );
        for text in [words(&c), format!("{c:?}")] {
            assert!(!text.contains("one-value"), "{text}");
        }
        let said = words(&c);
        assert!(!said.contains("hunter2"), "{said}");
        // Hidden, not left out.
        assert!(said.contains("DB_PASSWORD") && said.contains("deploy.token"));
        assert!(said.contains(r#"key: "team", value: "shop""#), "{said}");
        let shown = c.detail().into_iter().any(|s| match s {
            DetailSection::Fields { rows, .. } => rows
                .iter()
                .any(|r| r.key == "Command" && r.sensitive && r.value.contains("hunter2")),
            _ => false,
        });
        assert!(shown, "the person can ask for it");
    }

    #[test]
    fn what_a_container_reaches_outside_itself_is_said() {
        let plain = container(
            r#"{"HostConfig":{"NetworkMode":"bridge","CgroupnsMode":"host","CapAdd":null,"Runtime":"runc"},
                "Mounts":[{"Type":"volume","Name":"data","Driver":"local","Source":"/var/x","RW":true}]}"#,
        );
        assert_eq!(plain.reach(), Vec::<String>::new());
        for (config, mounts, part) in [
            (r#"{"Privileged":true}"#, "[]", "privileged"),
            (r#"{"CapAdd":["CAP_SYS_ADMIN"]}"#, "[]", "CAP_SYS_ADMIN"),
            (r#"{"PidMode":"host"}"#, "[]", "processes"),
            (r#"{"NetworkMode":"host"}"#, "[]", "network"),
            (r#"{"IpcMode":"host"}"#, "[]", "shared memory"),
            (r#"{"UsernsMode":"host"}"#, "[]", "users"),
            (r#"{"SecurityOpt":["seccomp=unconfined"]}"#, "[]", "seccomp"),
            (r#"{"SecurityOpt":["label=disable"]}"#, "[]", "label"),
            (
                r#"{"Devices":[{"PathOnHost":"/dev/sda"}]}"#,
                "[]",
                "/dev/sda",
            ),
            (r#"{"DeviceRequests":[{"Driver":"x"}]}"#, "[]", "graphics"),
            (r#"{"DeviceCgroupRules":["c 1:3 mr"]}"#, "[]", "c 1:3 mr"),
            (r#"{"Runtime":"nvidia"}"#, "[]", "runtime nvidia"),
            (
                "{}",
                r#"[{"Type":"volume","Name":"far","Driver":"sshfs"}]"#,
                "volume far of the driver sshfs",
            ),
            ("{}", r#"[{"Type":"cluster"}]"#, "`cluster`"),
            (
                "{}",
                r#"[{"Type":"bind","Source":"/home/me","RW":true}]"#,
                "can change /home/me",
            ),
            (
                "{}",
                r#"[{"Type":"bind","Source":"/etc","RW":false}]"#,
                "can read /etc",
            ),
            (
                "{}",
                r#"[{"Type":"bind","Source":"/run/docker.sock","RW":false}]"#,
                "control Docker",
            ),
        ] {
            let c = container(&format!(r#"{{"HostConfig":{config},"Mounts":{mounts}}}"#));
            let reach = c.reach().join("; ");
            assert!(reach.contains(part), "{config} {mounts}: {reach}");
        }
    }

    #[test]
    fn every_choice_about_protection_counts_unless_it_adds_some() {
        let reach = |host: &str| container(&format!(r#"{{"HostConfig":{host}}}"#)).reach();
        for same in [
            r#"{"SecurityOpt":null,"MaskedPaths":["/proc/kcore"],"ReadonlyPaths":["/proc/sys"]}"#,
            r#"{"SecurityOpt":["no-new-privileges"],"MaskedPaths":null}"#,
            r#"{"SecurityOpt":["no-new-privileges:true","seccomp=builtin","apparmor=docker-default"]}"#,
        ] {
            assert!(reach(same).is_empty(), "{same}");
        }
        for (host, told) in [
            (
                r#"{"SecurityOpt":[],"MaskedPaths":[],"ReadonlyPaths":[]}"#,
                "runs without a protection (systempaths=unconfined)",
            ),
            (
                r#"{"SecurityOpt":["label=disable"]}"#,
                "runs without a protection (label=disable)",
            ),
            (
                r#"{"SecurityOpt":["seccomp={\"defaultAction\":\"SCMP_ACT_ALLOW\"}"]}"#,
                "has its own rules for protection (seccomp)",
            ),
            (
                r#"{"SecurityOpt":["label=type:spc_t","writable-cgroups=true","apparmor=mine"]}"#,
                "has its own rules for protection (label=type:spc_t, writable-cgroups=true, apparmor=mine)",
            ),
        ] {
            assert_eq!(reach(host), [told], "{host}");
        }
    }

    #[test]
    fn the_share_of_another_container_counts_as_its_own() {
        let with = |id: &str, mode: &str| {
            container(&format!(
                r#"{{"Id":"{id}","HostConfig":{{"NetworkMode":"{mode}"}}}}"#
            ))
        };
        let there = [
            with("a1", "host"),
            with("b2", "container:a1"),
            with("c3", "bridge"),
            with("d4", "container:d4"),
        ];
        let read = |ids: &[&str]| {
            Ok(there
                .iter()
                .filter(|c| ids.contains(&c.id.as_str()))
                .cloned()
                .collect())
        };
        for (mode, shares) in [
            ("container:a1", true),
            ("container:b2", true),
            ("container:c3", false),
            ("container:ff", false),
            // Not followed to an end, or not understood.
            ("container:d4", true),
            ("container:--x", true),
        ] {
            let mut found = [with("e5", mode)];
            follow_shares(&mut found, read).unwrap();
            assert_eq!(!found[0].reach().is_empty(), shares, "{mode}");
        }
        let fails = |_: &[&str]| Err(ContractError::Cancelled);
        assert!(follow_shares(&mut [with("e5", "container:a1")], fails).is_err());
    }

    #[test]
    fn a_volume_that_is_another_place_counts_as_that_place() {
        let device = |options: &str| {
            let volume = format!(r#"{{"name":"data","options":{options}}}"#);
            let volume: Volume = serde_json::from_str(&volume).unwrap();
            volume.device().map(|(_, device)| device)
        };
        assert_eq!(device("null"), None);
        assert_eq!(device(r#"{"type":"tmpfs","device":"tmpfs"}"#), None);
        assert_eq!(
            device(r#"{"type":"none","o":"bind","device":"/etc"}"#).as_deref(),
            Some("/etc")
        );
        assert_eq!(
            device(r#"{"type":"ext4","device":"/dev/sda1"}"#).as_deref(),
            Some("/dev/sda1")
        );
        let mut c = container(
            r#"{"Mounts":[{"Type":"volume","Name":"data","Source":"/var/lib/docker/x","RW":true}]}"#,
        );
        c.mounts[0].device = "/etc".into();
        assert_eq!(c.reach(), ["can change /etc"]);
        assert!(words(&c).contains("data (/etc)"));
        c.mounts[0].device = "/run/docker.sock".into();
        assert_eq!(c.reach(), ["can control Docker itself"]);
    }

    #[test]
    fn times_ports_and_arguments_read_well() {
        assert_eq!(
            time("2026-12-26T15:24:41.5118932Z"),
            "2026-12-26 15:24:41 UTC"
        );
        assert_eq!(time("0001-01-01T00:00:00Z"), "");
        assert_eq!(time("later"), "later");
        assert_eq!(address("::", "80"), "[::]:80");
        assert_eq!(address("127.0.0.1", "80"), "127.0.0.1:80");
        assert_eq!(quoted("a b"), "\"a b\"");
        assert_eq!(quoted("--port=80"), "--port=80");
        assert_eq!(size(512 * 1024 * 1024), "512 MiB");
        assert_eq!(size(3 * 1024 * 1024 * 1024), "3.0 GiB");
    }
}
