//! What an engine has, as rows: containers, images, volumes, networks and
//! Compose projects. Each question starts one program. Only a list
//! that has another page is kept, until that is read ([`Reading`]).
//!
//! Compose projects are read from the labels Compose puts on its
//! containers, as `docker compose ls` does, so its plugin is not needed.

use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use ide_contracts::services::{ConnectionContext, ExecRequest, ServiceFile};
use ide_contracts::{
    Cell, ChildrenPage, ChildrenRequest, ContractError, DetailField, DetailSection,
    MAX_SERVICE_PAGE, NodeId, ProgramCall, ResourceNode, ServiceConnectionId, ServiceFilter,
    Status, Tone,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::build;
use crate::compose::{Described, Known, Summary};
use crate::stores;

/// The groups below a connection, in the order they are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Projects,
    Builds,
    Containers,
    Images,
    Volumes,
    Networks,
}

impl Group {
    pub const ALL: [Self; 6] = [
        Self::Projects,
        Self::Builds,
        Self::Containers,
        Self::Images,
        Self::Volumes,
        Self::Networks,
    ];

    /// Its node id, its resource kind and the command that lists it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Projects => "projects",
            Self::Builds => "builds",
            Self::Containers => "containers",
            Self::Images => "images",
            Self::Volumes => "volumes",
            Self::Networks => "networks",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Projects => "Compose projects",
            Self::Builds => "Dockerfiles",
            Self::Containers => "Containers",
            Self::Images => "Images",
            Self::Volumes => "Volumes",
            Self::Networks => "Networks",
        }
    }

    pub fn node_id(self) -> NodeId {
        NodeId::parse(self.id()).expect("a fixed id")
    }

    pub fn node(self) -> ResourceNode {
        ResourceNode {
            has_children: true,
            ..row(self.node_id(), self.id(), self.title().to_owned())
        }
    }
}

/// What a node id of this provider names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target<'a> {
    Engine,
    Group(Group),
    /// A container, in its group or below its project.
    Container(&'a str),
    /// The image's id and the name it is listed under, empty without one.
    Image(&'a str, &'a str),
    Volume(&'a str),
    Network(&'a str),
    Project(&'a str),
    /// A project and one of its services.
    Service(&'a str, &'a str),
    /// A Compose file nobody can read, by its id.
    Unread(&'a str),
    /// A Dockerfile, by its id.
    Dockerfile(&'a str),
}

pub const ENGINE: &str = "engine";
/// A container below its project is a second row, so it has a second id.
const CONTAINER: &str = "c:";
const MEMBER: &str = "m:";
const IMAGE: &str = "i:";
const VOLUME: &str = "v:";
const NETWORK: &str = "n:";
const PROJECT: &str = "p:";
const SERVICE: &str = "s:";
const UNREAD: &str = "f:";
const DOCKERFILE: &str = "b:";

impl<'a> Target<'a> {
    pub fn of(id: &'a NodeId) -> Option<Self> {
        let id = id.as_str();
        if id == ENGINE {
            return Some(Self::Engine);
        }
        if let Some(group) = Group::ALL.into_iter().find(|g| g.id() == id) {
            return Some(Self::Group(group));
        }
        let (prefix, rest) = id.split_at_checked(2)?;
        match prefix {
            CONTAINER | MEMBER => is_id(rest).then_some(Self::Container(rest)),
            IMAGE => unpack(rest).map(|(id, name)| Self::Image(id, name)),
            VOLUME => Some(Self::Volume(rest)),
            NETWORK => is_id(rest).then_some(Self::Network(rest)),
            PROJECT => Some(Self::Project(rest)),
            UNREAD => Some(Self::Unread(rest)),
            DOCKERFILE => Some(Self::Dockerfile(rest)),
            SERVICE => unpack(rest).map(|(project, service)| Self::Service(project, service)),
            _ => None,
        }
    }
}

/// An id an engine gives: it becomes part of an argument.
pub fn is_id(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Two texts as one that can be taken apart again, whatever is in them.
fn pack(first: &str, second: &str) -> String {
    format!("{}:{first}{second}", first.len())
}

fn unpack(text: &str) -> Option<(&str, &str)> {
    let (length, rest) = text.split_once(':')?;
    rest.split_at_checked(length.parse().ok()?)
}

/// The rows that show a container: its own, and the one below its project
/// with the rows above that count it.
pub fn rows_of_container(id: &str, project: &str, service: &str) -> Vec<NodeId> {
    let mut out = vec![format!("{CONTAINER}{id}")];
    if !project.is_empty() {
        out.extend([
            format!("{MEMBER}{id}"),
            format!("{PROJECT}{project}"),
            format!("{SERVICE}{}", pack(project, service)),
        ]);
    }
    out.iter().filter_map(|id| NodeId::parse(id).ok()).collect()
}

fn row(id: NodeId, kind: &str, label: String) -> ResourceNode {
    ResourceNode {
        id,
        kind: kind.into(),
        label,
        description: None,
        status: None,
        cells: Vec::new(),
        has_children: false,
        file: None,
    }
}

/// The row of a Dockerfile.
pub fn of_file(file: &ServiceFile, kind: &str, about: String) -> Option<ResourceNode> {
    Some(ResourceNode {
        description: Some(about),
        file: Some(file.id.clone()),
        ..row(
            NodeId::parse(&format!("{DOCKERFILE}{}", file.id)).ok()?,
            kind,
            file.label.clone(),
        )
    })
}

pub const PROJECT_LABEL: &str = "com.docker.compose.project";

/// Only what is shown is asked for: labels and commands of a container can
/// be long, and hold secrets.
const CONTAINER_FORMAT: &str = concat!(
    r#"{"id":{{json .ID}},"names":{{json .Names}},"image":{{json .Image}},"#,
    r#""state":{{json .State}},"status":{{json .Status}},"ports":{{json .Ports}},"#,
    r#""created":{{json .CreatedAt}},"networks":{{json .Networks}},"mounts":{{json .Mounts}},"#,
    r#""project":{{json (.Label "com.docker.compose.project")}},"#,
    r#""service":{{json (.Label "com.docker.compose.service")}},"#,
    r#""files":{{json (.Label "com.docker.compose.project.config_files")}},"#,
    r#""folder":{{json (.Label "com.docker.compose.project.working_dir")}},"#,
    r#""needs":{{json (.Label "com.docker.compose.depends_on")}}}"#,
);
const IMAGE_FORMAT: &str = concat!(
    r#"{"id":{{json .ID}},"repository":{{json .Repository}},"tag":{{json .Tag}},"#,
    r#""size":{{json .Size}},"created":{{json .CreatedAt}},"containers":{{json .Containers}}}"#,
);
const VOLUME_FORMAT: &str =
    r#"{"name":{{json .Name}},"driver":{{json .Driver}},"scope":{{json .Scope}}}"#;
const NETWORK_FORMAT: &str = concat!(
    r#"{"id":{{json .ID}},"name":{{json .Name}},"driver":{{json .Driver}},"#,
    r#""scope":{{json .Scope}},"internal":{{json .Internal}},"created":{{json .CreatedAt}}}"#,
);

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Container {
    pub id: String,
    names: String,
    image: String,
    pub state: String,
    status: String,
    ports: String,
    created: String,
    networks: String,
    mounts: String,
    project: String,
    pub service: String,
    files: String,
    /// The folder of the project it was started from.
    pub folder: String,
    /// The services its own one needs, as Compose writes them.
    pub needs: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Image {
    id: String,
    repository: String,
    tag: String,
    size: String,
    created: String,
    /// How many containers use it, or `N/A`.
    containers: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Volume {
    name: String,
    driver: String,
    scope: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
struct Network {
    id: String,
    name: String,
    driver: String,
    scope: String,
    internal: String,
    created: String,
}

/// Run a command that writes one record on each line. Half an answer is
/// not an answer.
fn list<T: DeserializeOwned>(
    to: &ConnectionContext,
    command: &str,
    format: &str,
    filters: &[String],
) -> Result<Vec<T>, ContractError> {
    let args = ["--format".to_owned(), format.to_owned()]
        .into_iter()
        .chain(filters.iter().map(|f| format!("--filter={f}")));
    let end = to
        .program
        .run(ExecRequest::new(ProgramCall::new(command, args)))?;
    let unavailable = |reason: String| ContractError::Unavailable { reason };
    if end.code != Some(0) {
        return Err(unavailable(format!(
            "Docker could not list the {command}. It said: {}",
            end.errors.join(" ")
        )));
    }
    end.output
        .split(|b| *b == b'\n')
        .filter(|line| !line.trim_ascii().is_empty())
        .map(|line| {
            serde_json::from_slice(line).map_err(|_| {
                unavailable(format!(
                    "the installed Docker program listed the {command} in a way Sorite cannot read"
                ))
            })
        })
        .collect()
}

/// What a person narrowed the tree to.
#[derive(Debug, Default)]
struct Wanted {
    /// Words the engine looks for: `label:key` and `label:key=value`.
    labels: Vec<String>,
    /// The rest, in small letters.
    text: String,
    state: Option<String>,
    unused: bool,
}

impl Wanted {
    fn new(filter: &ServiceFilter) -> Self {
        let mut wanted = Self {
            state: filter.facets.get("state").cloned(),
            unused: filter.facets.contains_key("use"),
            ..Self::default()
        };
        let mut words = Vec::new();
        for word in filter.text.split_whitespace() {
            match word.strip_prefix("label:") {
                Some("") => {}
                Some(label) => wanted.labels.push(format!("label={label}")),
                None => words.push(word),
            }
        }
        wanted.text = words.join(" ").to_lowercase();
        wanted
    }

    fn takes(&self, texts: &[&str]) -> bool {
        self.text.is_empty()
            || texts
                .iter()
                .any(|t| t.to_lowercase().contains(self.text.as_str()))
    }

    fn container(&self, c: &Container) -> bool {
        let state = self.state.as_deref().is_none_or(|wanted| {
            if wanted == "unhealthy" {
                c.is_unhealthy()
            } else {
                c.state == wanted
            }
        });
        state && self.takes(&[&c.names, &c.image, &c.id, &c.project, &c.service])
    }
}

/// `sha256:` and the rest of a long id, as people write it.
pub fn short(id: &str) -> &str {
    let id = id.strip_prefix("sha256:").unwrap_or(id);
    id.get(..12).unwrap_or(id)
}

fn some(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

fn field(key: &str, value: &str) -> DetailField {
    DetailField {
        key: key.into(),
        value: value.into(),
        sensitive: false,
    }
}

fn fields(title: &str, rows: impl IntoIterator<Item = DetailField>) -> DetailSection {
    DetailSection::Fields {
        title: title.into(),
        rows: rows.into_iter().filter(|r| !r.value.is_empty()).collect(),
    }
}

impl Container {
    fn list(to: &ConnectionContext, filters: &[String]) -> Result<Vec<Self>, ContractError> {
        list(to, "containers", CONTAINER_FORMAT, filters)
    }

    /// Its own name. A container that others link to has more, each with
    /// the other's name before it.
    pub fn name(&self) -> &str {
        self.names
            .split(',')
            .find(|n| !n.contains('/'))
            .unwrap_or(&self.names)
    }

    fn is_unhealthy(&self) -> bool {
        self.state == "running" && self.status.contains("(unhealthy)")
    }

    /// A kind for each thing that can be done with it now, so that only
    /// what fits is offered.
    fn kind(&self) -> &'static str {
        match self.state.as_str() {
            "running" | "restarting" => "container",
            "paused" => "container-paused",
            _ => "container-stopped",
        }
    }

    pub fn exit_code(&self) -> &str {
        self.status
            .strip_prefix("Exited (")
            .and_then(|s| s.split_once(')'))
            .map_or("", |(code, _)| code)
    }

    /// Its row among the containers.
    pub fn id_of_row(&self) -> Option<NodeId> {
        NodeId::parse(&format!("{CONTAINER}{}", self.id)).ok()
    }

    /// Without how long ago: that would be wrong a minute later.
    fn status(&self) -> Status {
        let (label, tone) = match self.state.as_str() {
            "running" if self.is_unhealthy() => ("Unhealthy", Tone::Error),
            "running" if self.status.contains("(health: starting)") => ("Starting", Tone::Busy),
            "running" if self.status.contains("(healthy)") => ("Healthy", Tone::Success),
            "running" => ("Running", Tone::Success),
            "paused" => ("Paused", Tone::Warning),
            "restarting" => ("Restarting", Tone::Busy),
            "removing" => ("Being removed", Tone::Busy),
            "created" => ("Created", Tone::Neutral),
            "dead" => ("Dead", Tone::Error),
            "exited" => {
                let code = self.exit_code();
                return Status {
                    label: if code.is_empty() {
                        "Exited".into()
                    } else {
                        format!("Exited ({code})")
                    },
                    tone: if matches!(code, "0" | "") {
                        Tone::Neutral
                    } else {
                        Tone::Error
                    },
                };
            }
            other => (other, Tone::Neutral),
        };
        Status {
            label: label.into(),
            tone,
        }
    }

    fn node(&self, prefix: &str) -> Option<ResourceNode> {
        if !is_id(&self.id) {
            return None;
        }
        Some(ResourceNode {
            description: some(&self.image),
            status: Some(self.status()),
            cells: some(&self.ports).map(Cell::Text).into_iter().collect(),
            ..row(
                NodeId::parse(&format!("{prefix}{}", self.id)).ok()?,
                self.kind(),
                self.name().to_owned(),
            )
        })
    }
}

impl Image {
    fn list(to: &ConnectionContext, filters: &[String]) -> Result<Vec<Self>, ContractError> {
        let mut all: Vec<Self> = list(to, "images", IMAGE_FORMAT, filters)?;
        // Docker 29 leaves out those without a name; `--all` would show the
        // steps of old builds too.
        let nameless = [filters, &[UNUSED.to_owned()]].concat();
        let known: HashSet<(String, String)> =
            all.iter().map(|i| (i.id.clone(), i.name())).collect();
        let more = list::<Self>(to, "images", IMAGE_FORMAT, &nameless)?;
        all.extend(
            more.into_iter()
                .filter(|i| !known.contains(&(i.id.clone(), i.name()))),
        );
        Ok(all)
    }

    fn name(&self) -> String {
        let has = |t: &str| !t.is_empty() && t != "<none>";
        match (has(&self.repository), has(&self.tag)) {
            (true, true) => format!("{}:{}", self.repository, self.tag),
            (true, false) => self.repository.clone(),
            _ => String::new(),
        }
    }

    /// An engine that does not count says so; then only an image without a
    /// name is known to be left over.
    fn is_unused(&self) -> bool {
        self.containers == "0" || (self.containers == "N/A" && self.name().is_empty())
    }

    fn node(&self) -> Option<ResourceNode> {
        let name = self.name();
        // The id too: a name can move to another image, and what a person
        // is asked about must be the one they saw.
        let id = NodeId::parse(&format!("{IMAGE}{}", pack(&self.id, &name))).ok()?;
        let mut cells: Vec<Cell> = some(&self.size).map(Cell::Text).into_iter().collect();
        if self.is_unused() {
            cells.push(Cell::Badge("not used".into()));
        }
        Some(ResourceNode {
            description: some(short(&self.id)),
            cells,
            ..row(
                id,
                // Without a name it cannot be sent anywhere.
                if name.is_empty() {
                    "image-unnamed"
                } else {
                    "image"
                },
                if name.is_empty() {
                    "Without a name".into()
                } else {
                    name
                },
            )
        })
    }
}

impl Volume {
    fn list(to: &ConnectionContext, filters: &[String]) -> Result<Vec<Self>, ContractError> {
        list(to, "volumes", VOLUME_FORMAT, filters)
    }

    fn node(&self) -> Option<ResourceNode> {
        Some(ResourceNode {
            description: some(&self.driver),
            ..row(
                NodeId::parse(&format!("{VOLUME}{}", self.name)).ok()?,
                "volume",
                self.name.clone(),
            )
        })
    }
}

impl Network {
    fn list(to: &ConnectionContext, filters: &[String]) -> Result<Vec<Self>, ContractError> {
        list(to, "networks", NETWORK_FORMAT, filters)
    }

    fn node(&self) -> Option<ResourceNode> {
        if !is_id(&self.id) {
            return None;
        }
        Some(ResourceNode {
            description: some(&self.driver),
            cells: (self.internal == "true")
                .then(|| Cell::Badge("internal".into()))
                .into_iter()
                .collect(),
            ..row(
                NodeId::parse(&format!("{NETWORK}{}", self.id)).ok()?,
                // Nothing can be done with one that every engine has.
                if stores::BUILT_IN.contains(&&*self.name) {
                    "network-built-in"
                } else {
                    "network"
                },
                self.name.clone(),
            )
        })
    }
}

/// A Compose project, or a service of one, from its containers.
fn counted<'a>(
    id: &str,
    kind: &str,
    label: &str,
    all: impl IntoIterator<Item = &'a Container>,
) -> Option<ResourceNode> {
    let (mut count, mut running, mut unhealthy) = (0_usize, 0_usize, 0_usize);
    for c in all {
        count += 1;
        running += usize::from(c.state == "running");
        unhealthy += usize::from(c.is_unhealthy());
    }
    if count == 0 {
        return None;
    }
    let (mut words, mut tone) = match running {
        0 => ("Stopped".to_owned(), Tone::Neutral),
        n if n == count => ("Running".to_owned(), Tone::Success),
        n => (format!("{n} of {count} running"), Tone::Warning),
    };
    if unhealthy > 0 {
        tone = Tone::Error;
        words = if count == 1 {
            "Unhealthy".into()
        } else {
            format!("{words}, {unhealthy} unhealthy")
        };
    }
    Some(ResourceNode {
        status: Some(Status { label: words, tone }),
        has_children: true,
        ..row(NodeId::parse(id).ok()?, kind, label.to_owned())
    })
}

/// The containers of one project.
pub fn members(to: &ConnectionContext, project: &str) -> Result<Vec<Container>, ContractError> {
    let mut all = Container::list(to, &[format!("label={PROJECT_LABEL}={project}")])?;
    all.retain(|c| c.project == project);
    Ok(all)
}

/// The mark of a run on something it created.
const MARK_FIELD: &str = r#"{{json (.Label "dev.sorite.run")}}"#;

/// Every network by its name, with the mark of the run that made it, empty
/// when none did.
pub fn networks_by_name(to: &ConnectionContext) -> Result<BTreeMap<String, String>, ContractError> {
    #[derive(Deserialize)]
    struct Marked {
        name: String,
        mark: String,
    }
    let format = format!(r#"{{"name":{{{{json .Name}}}},"mark":{MARK_FIELD}}}"#);
    let all: Vec<Marked> = list(to, "networks", &format, &[])?;
    Ok(all.into_iter().map(|n| (n.name, n.mark)).collect())
}

/// What carries the mark of a run: its containers and networks, and the
/// image that was built for it.
pub fn marked(to: &ConnectionContext, mark: &str) -> Result<Vec<ResourceNode>, ContractError> {
    let label = [format!("label={}={mark}", crate::runs::MARK_LABEL)];
    let mut out: Vec<ResourceNode> = Container::list(to, &label)?
        .iter()
        .filter_map(|c| c.node(CONTAINER))
        .collect();
    out.extend(Network::list(to, &label)?.iter().filter_map(Network::node));
    let name = crate::runs::image_of(mark);
    out.extend(
        list::<Image>(to, "images", IMAGE_FORMAT, &[format!("reference={name}")])?
            .iter()
            .filter(|i| i.name() == name)
            .filter_map(Image::node),
    );
    Ok(out)
}

/// The networks Compose made for a project: what its files call each, and
/// its name.
pub fn networks_of(
    to: &ConnectionContext,
    project: &str,
) -> Result<Vec<(String, String)>, ContractError> {
    #[derive(Deserialize)]
    struct Made {
        name: String,
        key: String,
    }
    const FORMAT: &str =
        r#"{"name":{{json .Name}},"key":{{json (.Label "com.docker.compose.network")}}}"#;
    let filter = format!("label={PROJECT_LABEL}={project}");
    let all: Vec<Made> = list(to, "networks", FORMAT, &[filter])?;
    let mut all: Vec<_> = all
        .into_iter()
        .filter(|n| !n.key.is_empty())
        .map(|n| (n.key, n.name))
        .collect();
    all.sort_unstable();
    Ok(all)
}

/// Compose projects and services, from their containers and from the files
/// of the workspace that describe them.
struct Compose<'a> {
    all: &'a [Container],
    files: &'a [Described],
}

impl Compose<'_> {
    fn file(&self, project: &str) -> Option<(&Described, &Summary)> {
        self.files.iter().find_map(|d| {
            let summary = d.project.as_ref().ok()?;
            (summary.name == project).then_some((d, &**summary))
        })
    }

    /// Its kind says what can be done with it: what is described by a file
    /// can be started anew, what has containers can be stopped.
    fn project(&self, name: &str) -> Option<ResourceNode> {
        let id = format!("{PROJECT}{name}");
        let of = self.all.iter().filter(|c| c.project == name);
        let there = counted(&id, "project", name, of);
        let Some((described, _)) = self.file(name) else {
            return there;
        };
        let kind = if there.is_some() {
            "project-file"
        } else {
            "project-new"
        };
        Some(ResourceNode {
            kind: kind.into(),
            description: Some(described.file.label.clone()),
            file: Some(described.file.id.clone()),
            has_children: true,
            ..match there {
                Some(node) => node,
                None => not_started(&id, name)?,
            }
        })
    }

    fn service(&self, project: &str, name: &str) -> Option<ResourceNode> {
        let id = format!("{SERVICE}{}", pack(project, name));
        let of = |c: &&Container| c.project == project && c.service == name;
        let there = counted(&id, "compose-service", name, self.all.iter().filter(of));
        let Some(image) = self
            .file(project)
            .and_then(|(_, summary)| summary.services.get(name))
        else {
            return there;
        };
        let kind = if there.is_some() {
            "service-file"
        } else {
            "service-new"
        };
        Some(ResourceNode {
            kind: kind.into(),
            description: some(image),
            ..match there {
                Some(node) => node,
                None => not_started(&id, name)?,
            }
        })
    }
}

/// Described by a file, and nothing of it is there.
fn not_started(id: &str, label: &str) -> Option<ResourceNode> {
    Some(ResourceNode {
        status: Some(Status {
            label: "Not started".into(),
            tone: Tone::Neutral,
        }),
        ..row(NodeId::parse(id).ok()?, "project-new", label.to_owned())
    })
}

/// A file that is no project, and why.
fn unread(described: &Described) -> Option<ResourceNode> {
    let why = described.project.as_ref().err()?;
    Some(ResourceNode {
        description: Some(why.clone()),
        status: Some(Status {
            label: "Cannot be used".into(),
            tone: Tone::Error,
        }),
        file: Some(described.file.id.clone()),
        ..row(
            NodeId::parse(&format!("{UNREAD}{}", described.file.id)).ok()?,
            "project-unread",
            described.file.label.clone(),
        )
    })
}

/// The list whose pages are being read, so that each page does not list
/// everything again: with 5,000 containers one list takes the engine
/// seconds. Dropped when anything changes, when its last page was read, and
/// when nobody asks for more. A page that is not in it is read anew.
#[derive(Debug, Default)]
pub struct Reading(Mutex<Lists>);

#[derive(Debug, Default)]
struct Lists {
    kept: Option<Kept>,
    /// Grows with every change: a list that was being read when one came
    /// is not kept.
    changes: u64,
}

#[derive(Debug)]
struct Kept {
    connection: ServiceConnectionId,
    endpoint: Arc<str>,
    parent: Option<NodeId>,
    filter: ServiceFilter,
    since: Instant,
    nodes: Arc<Vec<ResourceNode>>,
}

/// How long a list waits for the next page.
const KEPT: Duration = Duration::from_secs(30);

impl Reading {
    /// Something of this connection changed.
    pub fn changed(&self, connection: ServiceConnectionId) {
        let mut lists = self.lists();
        lists.changes += 1;
        lists.kept.take_if(|k| k.connection == connection);
    }

    /// Grows with every change.
    pub fn changes(&self) -> u64 {
        self.lists().changes
    }

    fn lists(&self) -> MutexGuard<'_, Lists> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// The list this page is of, if it is kept.
    fn list(
        &self,
        to: &ConnectionContext,
        request: &ChildrenRequest,
    ) -> Option<Arc<Vec<ResourceNode>>> {
        let mut lists = self.lists();
        lists.kept.take_if(|k| k.since.elapsed() > KEPT);
        let kept = lists.kept.as_ref()?;
        (request.page.is_some()
            && kept.connection == to.connection
            && kept.endpoint == to.endpoint
            && kept.parent == request.parent
            && kept.filter == request.filter)
            .then(|| Arc::clone(&kept.nodes))
    }

    fn keep(
        &self,
        to: &ConnectionContext,
        request: &ChildrenRequest,
        nodes: Arc<Vec<ResourceNode>>,
        changes: u64,
    ) {
        let mut lists = self.lists();
        if lists.changes != changes {
            return;
        }
        lists.kept = Some(Kept {
            connection: to.connection,
            endpoint: Arc::clone(&to.endpoint),
            parent: request.parent.clone(),
            filter: request.filter.clone(),
            since: Instant::now(),
            nodes,
        });
    }
}

fn key(n: &ResourceNode) -> (String, String) {
    (n.label.to_lowercase(), n.id.as_str().to_owned())
}

fn sorted(mut nodes: Vec<ResourceNode>) -> Vec<ResourceNode> {
    nodes.sort_by_cached_key(key);
    nodes.dedup_by(|a, b| a.id == b.id);
    nodes
}

/// One page of a sorted list. It starts after the last name shown, so a
/// resource that comes or goes meanwhile moves nothing.
fn page(nodes: &[ResourceNode], from: Option<&str>) -> Result<ChildrenPage, ContractError> {
    let begin = match from {
        None => 0,
        Some(from) => {
            let (id, label) = unpack(from)
                .ok_or_else(|| ContractError::invalid("page", "not one of this list"))?;
            let last = (label.to_owned(), id.to_owned());
            nodes.partition_point(|n| key(n) <= last)
        }
    };
    let end = nodes.len().min(begin + MAX_SERVICE_PAGE);
    let next = (end < nodes.len()).then(|| {
        let (label, id) = key(&nodes[end - 1]);
        pack(&id, &label)
    });
    Ok(ChildrenPage {
        nodes: nodes[begin..end].to_vec(),
        next,
        total: Some(nodes.len() as u64),
    })
}

/// How a container is right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Now {
    pub id: String,
    pub state: String,
    /// Empty unless it ended.
    pub code: String,
}

/// These containers as they are, without those that are gone.
pub fn now(to: &ConnectionContext, ids: &[&str]) -> Result<Vec<Now>, ContractError> {
    let filters: Vec<String> = ids.iter().map(|id| format!("id={id}")).collect();
    let all = Container::list(to, &filters)?;
    Ok(all
        .into_iter()
        .map(|c| Now {
            code: c.exit_code().to_owned(),
            id: c.id,
            state: c.state,
        })
        .collect())
}

/// One page of what is below `parent`.
pub fn children(
    to: &ConnectionContext,
    parent: Target<'_>,
    request: &ChildrenRequest,
    reading: &Reading,
    known: &Known,
) -> Result<ChildrenPage, ContractError> {
    let from = request.page.as_deref();
    let changes = reading.lists().changes;
    let kept = reading.list(to, request);
    let fresh = kept.is_none();
    let nodes = match kept {
        Some(nodes) => nodes,
        None => Arc::new(sorted(below(to, parent, request, known)?)),
    };
    let page = page(&nodes, from)?;
    if page.next.is_none() {
        if !fresh {
            reading.lists().kept = None;
        }
    } else if fresh {
        reading.keep(to, request, nodes, changes);
    }
    Ok(page)
}

/// Everything below `parent` that the filter leaves.
fn below(
    to: &ConnectionContext,
    parent: Target<'_>,
    request: &ChildrenRequest,
    known: &Known,
) -> Result<Vec<ResourceNode>, ContractError> {
    let wanted = Wanted::new(&request.filter);
    let labels = &wanted.labels;
    let mut unused = labels.clone();
    if wanted.unused {
        unused.push(UNUSED.to_owned());
    }
    Ok(match parent {
        Target::Group(Group::Containers) => Container::list(to, labels)?
            .iter()
            .filter(|c| wanted.container(c))
            .filter_map(|c| c.node(CONTAINER))
            .collect(),
        Target::Group(Group::Images) => Image::list(to, labels)?
            .iter()
            .filter(|i| !wanted.unused || i.is_unused())
            .filter(|i| wanted.takes(&[&i.name(), &i.id]))
            .filter_map(Image::node)
            .collect(),
        // A file has no labels.
        Target::Group(Group::Builds) if labels.is_empty() => build::files(to)
            .iter()
            .filter_map(|f| build::node(to, f))
            .filter(|n| wanted.takes(&[&n.label, n.description.as_deref().unwrap_or_default()]))
            .collect(),
        Target::Group(Group::Volumes) => Volume::list(to, &unused)?
            .iter()
            .filter(|v| wanted.takes(&[&v.name, &v.driver]))
            .filter_map(Volume::node)
            .collect(),
        Target::Group(Group::Networks) => Network::list(to, &unused)?
            .iter()
            .filter(|n| wanted.takes(&[&n.name, &n.driver, &n.id]))
            .filter_map(Network::node)
            .collect(),
        Target::Group(Group::Projects) => {
            // The counts are over all containers, also those the filter
            // leaves out.
            let mut all = Container::list(to, &[format!("label={PROJECT_LABEL}")])?;
            all.retain(|c| !c.project.is_empty());
            let marked = with_labels(to, labels, None)?;
            let mut names: Vec<&str> = all
                .iter()
                .filter(|c| {
                    wanted.container(c) && marked.as_ref().is_none_or(|m| m.contains(&c.id))
                })
                .map(|c| c.project.as_str())
                .collect();
            let files = known.described(to)?;
            let compose = Compose {
                all: &all,
                files: &files,
            };
            // A file has no state and no labels.
            let by_text = wanted.state.is_none() && labels.is_empty();
            for d in files.iter().filter(|_| by_text) {
                if let Ok(p) = &d.project
                    && (wanted.takes(&[&p.name, &d.file.label])
                        || p.services.keys().any(|s| wanted.takes(&[s])))
                {
                    names.push(&p.name);
                }
            }
            names.sort_unstable();
            names.dedup();
            let unread = files
                .iter()
                .filter(|d| by_text && wanted.takes(&[&d.file.label]))
                .filter_map(unread);
            names
                .iter()
                .filter_map(|n| compose.project(n))
                .chain(unread)
                .collect()
        }
        Target::Project(project) => {
            let all = members(to, project)?;
            let marked = with_labels(to, labels, Some(project))?;
            let mut names: Vec<&str> = all
                .iter()
                .filter(|c| {
                    wanted.container(c) && marked.as_ref().is_none_or(|m| m.contains(&c.id))
                })
                .map(|c| c.service.as_str())
                .collect();
            let files = known.described(to)?;
            let compose = Compose {
                all: &all,
                files: &files,
            };
            if wanted.state.is_none()
                && labels.is_empty()
                && let Some((_, described)) = compose.file(project)
            {
                let takes = |s: &str| wanted.takes(&[project, s]);
                names.extend(
                    described
                        .services
                        .keys()
                        .map(String::as_str)
                        .filter(|s| takes(s)),
                );
            }
            names.sort_unstable();
            names.dedup();
            names
                .iter()
                .filter_map(|s| compose.service(project, s))
                .collect()
        }
        Target::Service(project, service) => {
            let marked = with_labels(to, labels, Some(project))?;
            members(to, project)?
                .iter()
                .filter(|c| c.service == service && wanted.container(c))
                .filter(|c| marked.as_ref().is_none_or(|m| m.contains(&c.id)))
                .filter_map(|c| c.node(MEMBER))
                .collect()
        }
        _ => Vec::new(),
    })
}

/// The ids of the containers these filters find, whatever their state.
pub fn ids(to: &ConnectionContext, filters: &[String]) -> Result<Vec<String>, ContractError> {
    #[derive(Deserialize)]
    struct Id {
        id: String,
    }
    let all: Vec<Id> = list(to, "containers", r#"{"id":{{json .ID}}}"#, filters)?;
    Ok(all.into_iter().map(|i| i.id).collect())
}

const UNUSED: &str = "dangling=true";

/// Volumes that no container has, by name.
pub fn volumes_nobody_has(to: &ConnectionContext) -> Result<Vec<String>, ContractError> {
    let all = Volume::list(to, &[UNUSED.to_owned()])?;
    Ok(all.into_iter().map(|v| v.name).collect())
}

/// Networks that no running container is in, by id.
pub fn networks_nobody_has(to: &ConnectionContext) -> Result<Vec<String>, ContractError> {
    let all = Network::list(to, &[UNUSED.to_owned()])?;
    Ok(all.into_iter().map(|n| n.id).collect())
}

/// Images that no container uses: their ids, and their names if there are
/// any. Without `named` only those that lost their names.
pub fn images_nobody_has(
    to: &ConnectionContext,
    named: bool,
) -> Result<Vec<(String, String)>, ContractError> {
    let all = Image::list(to, &[])?;
    Ok(all
        .into_iter()
        .filter(|i| i.is_unused() && (named || i.name().is_empty()))
        .map(|i| (i.id.clone(), i.name()))
        .collect())
}

/// The containers that have all these labels, when any are asked for.
fn with_labels(
    to: &ConnectionContext,
    labels: &[String],
    project: Option<&str>,
) -> Result<Option<HashSet<String>>, ContractError> {
    if labels.is_empty() {
        return Ok(None);
    }
    let mut filters = labels.to_vec();
    filters.push(match project {
        Some(name) => format!("label={PROJECT_LABEL}={name}"),
        None => format!("label={PROJECT_LABEL}"),
    });
    let found = Container::list(to, &filters)?;
    Ok(Some(found.into_iter().map(|c| c.id).collect()))
}

/// These resources as they are now, without those that are gone. Each list
/// is read once, whatever the number of ids.
pub fn nodes(
    to: &ConnectionContext,
    targets: &[(&NodeId, Target<'_>)],
    known: &Known,
) -> Result<Vec<ResourceNode>, ContractError> {
    let mut found = Vec::new();
    let mut ids = Vec::new();
    let (mut projects, mut images, mut volumes, mut networks) = (false, false, false, false);
    for (_, target) in targets {
        match target {
            Target::Container(id) => ids.push(format!("id={id}")),
            Target::Group(group) => found.push(group.node()),
            Target::Project(_) | Target::Service(..) | Target::Unread(_) => projects = true,
            Target::Image(..) => images = true,
            Target::Volume(_) => volumes = true,
            Target::Network(_) => networks = true,
            Target::Dockerfile(file) => found.extend(
                build::files(to)
                    .iter()
                    .find(|f| f.id == *file)
                    .and_then(|f| build::node(to, f)),
            ),
            Target::Engine => {}
        }
    }
    if !ids.is_empty() {
        ids.sort_unstable();
        ids.dedup();
        for c in Container::list(to, &ids)? {
            found.extend([CONTAINER, MEMBER].iter().filter_map(|p| c.node(p)));
        }
    }
    if projects {
        let all = Container::list(to, &[format!("label={PROJECT_LABEL}")])?;
        let files = known.described(to)?;
        let compose = Compose {
            all: &all,
            files: &files,
        };
        for (_, target) in targets {
            found.extend(match target {
                Target::Project(name) => compose.project(name),
                Target::Service(project, service) => compose.service(project, service),
                Target::Unread(file) => files.iter().find(|d| d.file.id == *file).and_then(unread),
                _ => None,
            });
        }
    }
    if images {
        found.extend(Image::list(to, &[])?.iter().filter_map(Image::node));
    }
    if volumes {
        found.extend(Volume::list(to, &[])?.iter().filter_map(Volume::node));
    }
    if networks {
        found.extend(Network::list(to, &[])?.iter().filter_map(Network::node));
    }
    let asked: HashSet<&NodeId> = targets.iter().map(|(id, _)| *id).collect();
    found.retain(|n| asked.contains(&n.id));
    Ok(found)
}

/// A title and what the lists say about one resource. `None`: it is gone.
pub fn detail(
    to: &ConnectionContext,
    target: Target<'_>,
) -> Result<Option<(String, DetailSection)>, ContractError> {
    let gone = Ok(None);
    match target {
        Target::Image(id, name) => {
            let all = Image::list(to, &[])?;
            let Some(i) = all.iter().find(|i| i.id == id && i.name() == name) else {
                return gone;
            };
            let title = i.node().map_or_else(String::new, |n| n.label);
            let rows = [
                field("Size", &i.size),
                field("Containers", &i.containers),
                field("Created", &i.created),
                field("Id", &i.id),
            ];
            Ok(Some((title, fields("Image", rows))))
        }
        Target::Volume(name) => {
            let all = Volume::list(to, &[])?;
            let Some(v) = all.iter().find(|v| v.name == name) else {
                return gone;
            };
            let rows = [field("Driver", &v.driver), field("Scope", &v.scope)];
            Ok(Some((v.name.clone(), fields("Volume", rows))))
        }
        Target::Network(id) => {
            let all = Network::list(to, &[])?;
            let Some(n) = all.iter().find(|n| n.id == id) else {
                return gone;
            };
            let rows = [
                field("Driver", &n.driver),
                field("Scope", &n.scope),
                field("Internal", if n.internal == "true" { "Yes" } else { "No" }),
                field("Created", &n.created),
                field("Id", &n.id),
            ];
            Ok(Some((n.name.clone(), fields("Network", rows))))
        }
        Target::Project(project) | Target::Service(project, _) => {
            let service = match target {
                Target::Service(_, service) => Some(service),
                _ => None,
            };
            let mut all = members(to, project)?;
            all.retain(|c| service.is_none_or(|s| c.service == s));
            let Some(first) = all.first() else {
                return gone;
            };
            let mut names: Vec<&str> = all.iter().map(Container::name).collect();
            names.sort_unstable();
            let rows = [
                field("Containers", &names.join(", ")),
                field("Compose files", &first.files),
            ];
            Ok(Some((
                service.unwrap_or(project).to_owned(),
                fields("Compose", rows),
            )))
        }
        Target::Group(group) => Ok(Some((
            group.title().to_owned(),
            fields(group.title(), [field("Address", &to.endpoint)]),
        ))),
        // Described by the engine itself.
        Target::Engine | Target::Container(_) => gone,
        // Its row says what is wrong with it.
        Target::Unread(_) | Target::Dockerfile(_) => gone,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// In words too, not only by a colour.
    #[test]
    fn a_project_says_that_a_container_is_unhealthy() {
        let up = |status: &str| Container {
            state: "running".into(),
            status: status.into(),
            ..Container::default()
        };
        let says = |all: &[Container]| {
            let status = counted("p:shop", "project", "shop", all).unwrap().status;
            status.map(|s| (s.label, s.tone)).unwrap()
        };
        let ended = Container {
            state: "exited".into(),
            ..Container::default()
        };
        let all = [up("Up 1 second"), up("Up 1 second (unhealthy)"), ended];
        let error = |words: &str| (words.to_owned(), Tone::Error);
        assert_eq!(says(&all[..1]), ("Running".into(), Tone::Success));
        assert_eq!(says(&all[1..2]), error("Unhealthy"));
        assert_eq!(says(&all[..2]), error("Running, 1 unhealthy"));
        assert_eq!(says(&all), error("2 of 3 running, 1 unhealthy"));
    }

    fn container(state: &str, status: &str) -> Container {
        Container {
            id: "ab12".into(),
            names: "shop-web-1/db,web".into(),
            state: state.into(),
            status: status.into(),
            project: "shop".into(),
            service: "web".into(),
            ..Container::default()
        }
    }

    #[test]
    fn a_state_is_told_in_words_that_stay_true() {
        for (state, status, label, tone) in [
            ("running", "Up 3 minutes", "Running", Tone::Success),
            (
                "running",
                "Up 3 minutes (healthy)",
                "Healthy",
                Tone::Success,
            ),
            (
                "running",
                "Up 1 second (unhealthy)",
                "Unhealthy",
                Tone::Error,
            ),
            (
                "running",
                "Up 1 second (health: starting)",
                "Starting",
                Tone::Busy,
            ),
            ("paused", "Up 3 minutes (Paused)", "Paused", Tone::Warning),
            (
                "exited",
                "Exited (0) 2 days ago",
                "Exited (0)",
                Tone::Neutral,
            ),
            (
                "exited",
                "Exited (137) 1 day ago",
                "Exited (137)",
                Tone::Error,
            ),
            ("created", "Created", "Created", Tone::Neutral),
            ("new-one", "?", "new-one", Tone::Neutral),
        ] {
            let c = container(state, status);
            assert_eq!(
                c.status(),
                Status {
                    label: label.into(),
                    tone
                }
            );
            assert_eq!(c.node(CONTAINER).unwrap().label, "web");
        }
        // An id that is none never becomes a row, nor an argument.
        let mut c = container("running", "");
        c.id = "--help".into();
        assert!(c.node(CONTAINER).is_none());
    }

    #[test]
    fn every_id_names_what_it_was_made_for() {
        let id = |t: String| NodeId::parse(&t).unwrap();
        for (first, second) in [("shop", "web"), ("a:b/c", "4:x"), ("ä", ""), ("", "x")] {
            let made = id(format!("{SERVICE}{}", pack(first, second)));
            assert_eq!(Target::of(&made), Some(Target::Service(first, second)));
        }
        for group in Group::ALL {
            assert_eq!(Target::of(&group.node_id()), Some(Target::Group(group)));
        }
        for wrong in [
            "c:", "c:--help", "n:../x", "s:9:ab", "s:x", "s:1:ä", "é", "x:1",
        ] {
            assert_eq!(Target::of(&id(wrong.into())), None, "{wrong}");
        }
        let rows = rows_of_container("ab12", "shop", "web");
        let c = container("running", "");
        assert_eq!(rows[0], c.node(CONTAINER).unwrap().id);
        assert_eq!(rows[1], c.node(MEMBER).unwrap().id);
        let compose = Compose {
            all: std::slice::from_ref(&c),
            files: &[],
        };
        assert_eq!(rows[2], compose.project("shop").unwrap().id);
        assert_eq!(rows[3], compose.service("shop", "web").unwrap().id);
        assert_eq!(rows_of_container("ab12", "", "").len(), 1);
    }

    #[test]
    fn pages_go_on_after_the_last_name_whatever_changed() {
        let named = |i: usize| {
            row(
                NodeId::parse(&format!("v:{i}")).unwrap(),
                "volume",
                format!("Name {i:04}"),
            )
        };
        let all: Vec<_> = (0..1200).rev().map(named).collect();
        let all = sorted(all);
        let first = page(&all, None).unwrap();
        assert_eq!((first.nodes.len(), first.total), (500, Some(1200)));
        assert_eq!(first.nodes[499].label, "Name 0499");
        // The last one shown went away, and a new one came before it.
        let mut now: Vec<_> = all.into_iter().filter(|n| n.label != "Name 0499").collect();
        now.push(row(NodeId::parse("v:new").unwrap(), "volume", "A".into()));
        let now = sorted(now);
        let second = page(&now, first.next.as_deref()).unwrap();
        assert_eq!(second.nodes[0].label, "Name 0500");
        let third = page(&now, second.next.as_deref()).unwrap();
        assert_eq!((third.nodes.len(), third.next), (200, None));
        assert!(page(&[], Some("nonsense")).is_err());
    }

    #[test]
    fn a_filter_leaves_labels_to_the_engine() {
        let wanted = Wanted::new(&ServiceFilter {
            text: " label:team=shop Web  label: label:x".into(),
            facets: [("state".to_owned(), "exited".to_owned())].into(),
        });
        assert_eq!(wanted.labels, ["label=team=shop", "label=x"]);
        assert_eq!(wanted.text, "web");
        assert!(wanted.container(&container("exited", "")));
        assert!(!wanted.container(&container("running", "")));
    }

    #[test]
    fn an_image_is_known_by_its_id_and_its_name() {
        let mut image = Image {
            id: format!("sha256:{}", "a".repeat(64)),
            repository: "localhost:5000/shop".into(),
            tag: "1".into(),
            containers: "2".into(),
            ..Image::default()
        };
        let node = image.node().unwrap();
        assert_eq!(node.label, "localhost:5000/shop:1");
        assert_eq!(node.description.as_deref(), Some("aaaaaaaaaaaa"));
        assert!(node.cells.is_empty());
        assert_eq!(
            Target::of(&node.id),
            Some(Target::Image(&image.id, "localhost:5000/shop:1"))
        );
        image.containers = "0".into();
        assert!(image.is_unused());
        image.containers = "N/A".into();
        assert!(!image.is_unused(), "nobody counted");
        image.repository = "<none>".into();
        assert!(image.is_unused());
        assert_eq!(image.node().unwrap().label, "Without a name");
    }
}
