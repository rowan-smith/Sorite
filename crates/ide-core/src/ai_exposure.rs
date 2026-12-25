//! What Sorite offers to whom, for people (P4-035A, ADR 0115): the
//! capability registry with each entry's place in the agent's tool list
//! and in the external catalogue, and the adapters the host knows.
//!
//! A read of what the dispatch itself uses. Nothing here calls a
//! capability, makes up a caller, reserves a budget or asks for an
//! approval, and nothing says an operation *is* allowed: that is decided
//! for each real call, by the host.
//!
//! A project's `.mcp.json` can be looked at on request. It is configuration
//! of other clients: only server names and the kind of connection are kept,
//! nothing in it is started, contacted or imported.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};

use ide_ai::agents::AgentDriver;
use ide_ai::registry::Purpose;
use ide_ai::run::RunId;
use ide_ai::tools::ToolAccess;
use ide_contracts::{AccessClass, Privilege, Sensitivity};

use crate::Ide;
use crate::ai_session::AiSession;
use crate::capabilities::{CapabilityCounters, CapabilityFilter, origin_label, tool_access};
use crate::invalidations::Invalidation;
use crate::trust::Permission;
use crate::workspace_fs::{AccessError, WorkspaceFs};

/// Longest input schema shown.
const MAX_SCHEMA_CHARS: usize = 16 * 1024;
/// The recognised project configuration of MCP clients.
pub const MCP_FILE: &str = ".mcp.json";
const MAX_MCP_BYTES: usize = 64 * 1024;
const MAX_MCP_SERVERS: usize = 64;

/// What an entry is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CapabilityRole {
    /// Offered to models as a tool.
    Tool,
    /// Supplies context for a request the person sends.
    Context,
    /// Used by Sorite itself.
    Internal,
}

impl CapabilityRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tool => "Tool",
            Self::Context => "Context source",
            Self::Internal => "Used by Sorite",
        }
    }
}

/// Whether a consumer's catalogue lists the entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Offer {
    /// Listed under this exact name.
    Listed(String),
    /// Not listed, and why.
    Not(&'static str),
}

/// One registered capability, explained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityRow {
    pub id: String,
    pub version: u32,
    pub contract: String,
    pub description: String,
    /// What the result contains.
    pub output: String,
    pub origin: String,
    /// Who answers it: `native` is the only kind that runs today.
    pub handler: &'static str,
    pub role: CapabilityRole,
    pub access: &'static str,
    /// The input's JSON Schema, indented and bounded.
    pub schema: String,
    pub limits: String,
    /// It may wait on a service and answer later.
    pub may_wait: bool,
    /// In the tool list of Sorite's own agent.
    pub agent: Offer,
    /// In the catalogue an external agent is given.
    pub external: Offer,
    /// What is missing before any call could answer; empty when nothing
    /// general is. Whether a call can answer also depends on its target.
    pub missing: Vec<String>,
    /// What decides whether a call is allowed.
    pub authority: String,
}

/// The registry, and the use the host counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityReport {
    pub rows: Vec<CapabilityRow>,
    /// The model agent runs use, and whether it can call tools; or why
    /// there is none.
    pub agent_model: Result<(String, bool), String>,
    /// Why an external agent could not start a run now: it needs sharing
    /// the person allowed themselves, not only the default.
    pub external_missing: Vec<String>,
    /// Tool calls and context reads, by who registered the capability and by
    /// who asked. The host does not count per tool.
    pub by_origin: Vec<(String, CapabilityCounters)>,
    pub by_caller: Vec<(String, CapabilityCounters)>,
}

/// Which way an adapter connects, seen from Sorite.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// An external agent uses Sorite's tools.
    Outward,
    /// Sorite would use an external source's tools.
    Inward,
}

/// An adapter registered with the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub id: String,
    pub title: String,
    pub direction: Direction,
    pub state: ConnectionState,
    /// Tools offered to it (outward) or listed by it (inward), by name.
    pub tools: Vec<String>,
    /// Live runs, each with the folders it may propose changes in.
    pub runs: Vec<(RunId, Vec<PathBuf>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// Registered; no run.
    Idle,
    Running,
    /// Waiting for its list of tools.
    Listing,
    Listed,
    /// It listed no tools in time.
    NoTools,
}

impl ConnectionState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "Registered, not running",
            Self::Running => "Running",
            Self::Listing => "Waiting for its tools",
            Self::Listed => "Tools listed",
            Self::NoTools => "Listed no tools",
        }
    }
}

/// How a configured server is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpTransport {
    /// It starts a program and talks to it.
    Program,
    /// It connects to an address.
    Network,
    Unknown,
}

impl McpTransport {
    pub fn label(self) -> &'static str {
        match self {
            Self::Program => "Starts a program",
            Self::Network => "Connects to an address",
            Self::Unknown => "Unknown kind",
        }
    }
}

/// A server an MCP client's configuration names. Command, arguments,
/// environment, headers and address are never kept, only counted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub transport: McpTransport,
    pub hidden_values: usize,
}

/// One folder's configuration file, as it was when it was looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpFile {
    pub path: PathBuf,
    /// `None` when the folder has no such file.
    pub servers: Option<Result<Vec<McpServer>, String>>,
}

/// The person asked to look at the folders' MCP configuration.
#[derive(Debug, Default)]
pub(crate) struct McpInspection {
    job: Option<Receiver<Vec<McpFile>>>,
    found: Option<Vec<McpFile>>,
}

fn access_label(class: AccessClass) -> &'static str {
    match class {
        AccessClass::Event => "Observes changes",
        AccessClass::Query(Sensitivity::Structure) => "Reads names and structure",
        AccessClass::Query(Sensitivity::Content) => "Reads source text",
        AccessClass::Query(Sensitivity::History) => "Reads version control history",
        AccessClass::Query(Sensitivity::Runtime) => "Reads program and task output",
        AccessClass::Query(Sensitivity::Debugger) => "Reads the paused program",
        AccessClass::Command => "Runs a Sorite command",
        AccessClass::Proposal => "Proposes a change",
        AccessClass::Privileged(Privilege::Process) => "Starts a program",
        AccessClass::Privileged(Privilege::Network) => "Uses the network",
        AccessClass::Privileged(Privilege::UnreviewedWrite) => "Changes files",
        AccessClass::Privileged(Privilege::DebuggerControl) => "Acts in an agent session",
        AccessClass::Privileged(Privilege::Secret) => "Uses a stored secret",
        _ => "Unknown access",
    }
}

fn limits_text(b: &ide_contracts::Budget) -> String {
    let size = |n: u64| {
        if n >= 1024 {
            format!("{} KiB", n.div_ceil(1024))
        } else {
            format!("{n} bytes")
        }
    };
    format!(
        "input up to {}, output up to {}, {} items, {} s",
        size(b.max_input_bytes),
        size(b.max_output_bytes),
        b.max_items,
        b.time.duration().as_secs_f32()
    )
}

impl Ide {
    /// Whether `name`, as a guidance file writes it, is a capability of
    /// this Sorite: its id. Names of other clients' tools are not guessed
    /// at, even when a similar one exists.
    pub fn declared_tool(&self, name: &str) -> Option<String> {
        self.external_tool_id(name)
    }

    /// Why sending content of the open folders is refused now, if it is.
    fn sharing_missing(&self) -> Vec<String> {
        if self.roots().is_empty() {
            return vec!["no folder is open".into()];
        }
        self.roots()
            .iter()
            .filter_map(|r| {
                self.authorize_in(Permission::ExternalSharing, r.root())
                    .err()
                    .map(|why| format!("{}: {why}", r.label()))
            })
            .collect()
    }

    fn capability_rows(&self) -> Vec<CapabilityRow> {
        let registry = self.capability_registry();
        let agent: std::collections::HashMap<String, String> = registry
            .tools()
            .into_iter()
            .map(|t| (t.id.clone(), t.wire_name()))
            .collect();
        let external: std::collections::HashSet<String> = self
            .external_tool_catalogue()
            .into_iter()
            .map(|t| t.name)
            .collect();
        let sharing = self.sharing_missing();
        let rows = registry.list(&CapabilityFilter::default());
        rows.into_iter()
            .map(|d| {
                let role = if d.tool {
                    CapabilityRole::Tool
                } else if d.context.is_some() {
                    CapabilityRole::Context
                } else {
                    CapabilityRole::Internal
                };
                let wire = agent.get(&d.id);
                let not_a_tool = match role {
                    CapabilityRole::Context => {
                        "a context source: it answers when you add it to a request"
                    }
                    _ => "not registered as a tool",
                };
                let mut missing = if role == CapabilityRole::Internal {
                    Vec::new()
                } else {
                    sharing.clone()
                };
                if d.class == AccessClass::Query(Sensitivity::Debugger)
                    && self.debug_snapshot().is_none()
                {
                    missing.push("no program is paused in the debugger".into());
                }
                let authority = match role {
                    CapabilityRole::Tool => match tool_access(d.class) {
                        ToolAccess::Read => {
                            "Checked at each call against the run's folders and the sharing settings."
                        }
                        ToolAccess::Debugger => {
                            "Needs your permission to share debugger state, and is checked at each call."
                        }
                        ToolAccess::Propose => "You review every change before it is applied.",
                        ToolAccess::Execute => "You approve each call.",
                        ToolAccess::Charter => {
                            "Needs an agent session whose charter you approved, and stays inside it."
                        }
                    },
                    CapabilityRole::Context => {
                        "You choose it, and see it in the request's preview before it is sent."
                    }
                    CapabilityRole::Internal => "Not offered to any model.",
                };
                let handler = registry.get(&d.id).map_or("unknown", |c| c.handler.kind());
                CapabilityRow {
                    id: d.id.clone(),
                    version: d.version,
                    contract: d.contract.to_string(),
                    description: d.description.clone(),
                    output: d.output.clone(),
                    origin: origin_label(&d.origin),
                    handler,
                    role,
                    access: access_label(d.class),
                    schema: schema_text(&d.input_schema),
                    limits: limits_text(&d.limits),
                    may_wait: d.cost.may_block,
                    agent: match wire {
                        Some(name) => Offer::Listed(name.clone()),
                        None => Offer::Not(not_a_tool),
                    },
                    external: match wire {
                        Some(name) if external.contains(name) => Offer::Listed(name.clone()),
                        Some(_) => Offer::Not("external agents are given read-only tools only"),
                        None => Offer::Not(not_a_tool),
                    },
                    missing,
                    authority: authority.into(),
                }
            })
            .collect()
    }

    /// Look at the open folders' `.mcp.json` once, on a worker. Nothing it
    /// names is started or contacted.
    pub fn inspect_mcp_files(&mut self) -> Result<(), String> {
        if !self.ai_enabled() {
            return Err("AI is turned off".into());
        }
        let roots: Vec<PathBuf> = self
            .roots()
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect();
        let waker = self.waker_handle();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("mcp-files".into())
            .spawn(move || {
                let _ = tx.send(roots.iter().map(|r| read_mcp(r)).collect());
                waker();
            })
            .map_err(|e| format!("the files cannot be read now: {e}"))?;
        self.mcp_inspection = Some(McpInspection {
            job: Some(rx),
            found: None,
        });
        Ok(())
    }

    /// What the last look found; `None` before one is asked for or done.
    pub fn mcp_files(&self) -> Option<&[McpFile]> {
        self.mcp_inspection.as_ref()?.found.as_deref()
    }

    pub fn forget_mcp_files(&mut self) {
        self.mcp_inspection = None;
    }

    pub(crate) fn mcp_tick(&mut self) {
        let Some(m) = &mut self.mcp_inspection else {
            return;
        };
        let Some(job) = &m.job else {
            return;
        };
        match job.try_recv() {
            Ok(found) => m.found = Some(found),
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => m.found = Some(Vec::new()),
        }
        m.job = None;
        self.mark(Invalidation::Ai);
    }
}

impl AiSession {
    /// Every registered capability, explained. Reads the registry and the
    /// catalogues the dispatch uses; calls nothing.
    pub fn capability_report(&mut self, ide: &Ide) -> CapabilityReport {
        let agent_model = self.ensure_service(ide).and_then(|()| {
            let service = self.service().ok_or("AI is not set up")?;
            service
                .registry()
                .route_to(Purpose::Agent, None)
                .map(|r| (r.route.to_string(), r.capabilities.tools))
                .map_err(|e| e.to_string())
        });
        let registry = ide.capability_registry();
        CapabilityReport {
            rows: ide.capability_rows(),
            agent_model,
            external_missing: if ide.roots().is_empty() {
                vec!["no folder is open".into()]
            } else {
                ide.roots()
                    .iter()
                    .filter(|r| !ide.sharing_explicitly_granted(r.root()))
                    .map(|r| format!("{}: you have not allowed sharing yourself", r.label()))
                    .collect()
            },
            by_origin: registry.origin_counters(),
            by_caller: registry.caller_counters(),
        }
    }

    /// The adapters registered with this host. Another client's own
    /// connections are unknown to Sorite and are not claimed.
    pub fn connections(&self, ide: &Ide) -> Vec<Connection> {
        let runs = self.external_runs(ide);
        let mut out: Vec<Connection> = self
            .agents()
            .iter()
            .filter_map(|a| {
                let AgentDriver::External { adapter } = &a.driver else {
                    return None;
                };
                let live: Vec<_> = runs.iter().filter(|r| r.adapter == *adapter).collect();
                let offered = live.first().and_then(|r| self.external_offered(r.run));
                Some(Connection {
                    id: adapter.clone(),
                    title: a.title.to_string(),
                    direction: Direction::Outward,
                    state: if live.is_empty() {
                        ConnectionState::Idle
                    } else {
                        ConnectionState::Running
                    },
                    tools: offered.unwrap_or_else(|| {
                        ide.external_tool_catalogue()
                            .into_iter()
                            .map(|t| t.name)
                            .collect()
                    }),
                    runs: live.iter().map(|r| (r.run, r.owns.clone())).collect(),
                })
            })
            .collect();
        for (id, listing, tools) in self.tool_sources() {
            out.push(Connection {
                title: id.clone(),
                id,
                direction: Direction::Inward,
                state: match (listing, tools.is_empty()) {
                    (true, _) => ConnectionState::Listing,
                    (false, true) => ConnectionState::NoTools,
                    (false, false) => ConnectionState::Listed,
                },
                tools,
                runs: Vec::new(),
            });
        }
        out
    }
}

fn schema_text(schema: &serde_json::Value) -> String {
    let text = serde_json::to_string_pretty(schema).unwrap_or_default();
    if text.len() <= MAX_SCHEMA_CHARS {
        return text;
    }
    let mut cut: String = text.chars().take(MAX_SCHEMA_CHARS).collect();
    cut.push_str("\n…");
    cut
}

fn read_mcp(root: &Path) -> McpFile {
    let read = || {
        let files = WorkspaceFs::open(root)?;
        let rel = files.relative(Path::new(MCP_FILE))?;
        files.read(&rel, MAX_MCP_BYTES, &|| false)
    };
    McpFile {
        path: root.join(MCP_FILE),
        servers: match read() {
            Ok(bytes) => Some(parse_mcp(&bytes)),
            Err(AccessError::NotFound) => None,
            Err(e) => Some(Err(e.to_string())),
        },
    }
}

/// The servers of a client's configuration, without any of their values.
/// A parse error is reported by its place only: its text can quote the file.
fn parse_mcp(bytes: &[u8]) -> Result<Vec<McpServer>, String> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|e| format!("not valid JSON at line {}, column {}", e.line(), e.column()))?;
    let servers = value
        .get("mcpServers")
        .and_then(|s| s.as_object())
        .ok_or("it has no `mcpServers` table")?;
    if servers.len() > MAX_MCP_SERVERS {
        return Err(format!("it names more than {MAX_MCP_SERVERS} servers"));
    }
    Ok(servers
        .iter()
        .map(|(name, server)| {
            let count = |key: &str| match server.get(key) {
                None | Some(serde_json::Value::Null) => 0,
                Some(serde_json::Value::Array(a)) => a.len(),
                Some(serde_json::Value::Object(o)) => o.len(),
                Some(_) => 1,
            };
            let transport = if server.get("command").is_some() {
                McpTransport::Program
            } else if server.get("url").is_some() {
                McpTransport::Network
            } else {
                McpTransport::Unknown
            };
            let shown: String = name
                .chars()
                .filter(|c| !c.is_control())
                .take(64)
                .collect();
            McpServer {
                name: ide_ai::context::redact(&shown).0,
                transport,
                hidden_values: ["command", "args", "env", "headers", "url"]
                    .iter()
                    .map(|k| count(k))
                    .sum(),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_client_configuration_keeps_names_and_kinds_only() {
        let text = r#"{"mcpServers":{
            "db":{"command":"npx","args":["--token","hunter2-secret"],"env":{"KEY":"${SECRET}"}},
            "web":{"type":"http","url":"https://u:hunter2-secret@example.com","headers":{"Authorization":"Bearer hunter2-secret"}},
            "odd":{}}}"#;
        let servers = parse_mcp(text.as_bytes()).unwrap();
        let kinds: Vec<_> = servers
            .iter()
            .map(|s| (s.name.as_str(), s.transport, s.hidden_values))
            .collect();
        assert_eq!(
            kinds,
            [
                ("db", McpTransport::Program, 4),
                ("odd", McpTransport::Unknown, 0),
                ("web", McpTransport::Network, 2),
            ]
        );
        assert!(!format!("{servers:?}").contains("hunter2"));
    }

    #[test]
    fn a_broken_configuration_is_reported_without_quoting_it() {
        for text in [
            "{\"mcpServers\": hunter2-secret}",
            "[\"hunter2-secret\"]",
            "\u{1}hunter2-secret",
        ] {
            let e = parse_mcp(text.as_bytes()).unwrap_err();
            assert!(!e.contains("hunter2"), "{e}");
        }
        let many: Vec<String> = (0..70).map(|i| format!("\"s{i}\":{{}}")).collect();
        let text = format!("{{\"mcpServers\":{{{}}}}}", many.join(","));
        assert!(parse_mcp(text.as_bytes()).unwrap_err().contains("64"));
    }
}
