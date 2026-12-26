//! The Docker service (DS-007, ADR 0067 to 0069): engines on this computer,
//! reached through the installed Docker CLI. The provider says where a
//! connection leads and names commands its manifest declares; the host
//! checks, runs and stops them. Between two calls it keeps at most the one
//! list whose pages are being read.

mod actions;
mod events;
mod inspect;
mod logs;
mod place;
mod tree;
mod version;

use std::path::PathBuf;
use std::sync::Arc;

use ide_contracts::services::{
    ChangeSink, ConnectionContext, ConnectionInfo, ExecRequest, LineSink, OperationSink,
    ServiceProvider,
};
use ide_contracts::{
    ActionNeeds, CallContext, Cell, ChildrenPage, ChildrenRequest, ContractError, Detail,
    DetailField, DetailSection, NodeId, OperationEnd, ProgramCall, ResourceNode, Status,
    TerminalPlan, Tone,
};

use place::Address;
use tree::{ENGINE, Group, Reading, Target};
use version::{Side, Versions};

/// The service this provider answers for, declared in `extension.toml`.
pub const KIND: &str = "sorite.docker/docker";
/// Where Docker's programs live, read by the toolchain service.
pub const TOOLCHAIN_PROBES: &str = include_str!("toolchain.toml");

/// Answers for Docker engines.
#[derive(Debug, Clone)]
pub struct Docker {
    home: Option<PathBuf>,
    reading: Arc<Reading>,
}

impl Default for Docker {
    fn default() -> Self {
        Self::for_home(dirs::home_dir())
    }
}

impl Docker {
    /// For the person whose home folder this is.
    pub fn for_home(home: Option<PathBuf>) -> Self {
        Self {
            home,
            reading: Arc::default(),
        }
    }

    fn address(&self, to: &ConnectionContext) -> Result<Address, ContractError> {
        match to.connection_kind.as_str() {
            "engine" => to
                .settings
                .get("address")
                .map_or_else(|| Ok(Address::usual()), |a| Address::parse(a)),
            "desktop" => Address::desktop(self.home.as_deref()),
            "context" => {
                let name = to.settings.get("context").map_or("", String::as_str);
                Self::context(to, place::context_name(name)?)
            }
            _ => Err(ContractError::Unsupported),
        }
    }

    /// Where the person's own context leads.
    fn context(to: &ConnectionContext, name: &str) -> Result<Address, ContractError> {
        let end = to.program.run(ExecRequest::new(ProgramCall::new(
            "context",
            [name, "--format", "{{.Endpoints.docker.Host}}"],
        )))?;
        let said = String::from_utf8_lossy(&end.output);
        if end.code != Some(0) || said.trim().is_empty() {
            let why = end.errors.join(" ");
            return Err(ContractError::Unavailable {
                reason: format!("the context {name} could not be read. Docker said: {why}"),
            });
        }
        Address::parse(&said)
    }

    fn version(to: &ConnectionContext) -> Result<(Versions, Side), ContractError> {
        let end = to.program.run(ExecRequest::new(ProgramCall::new(
            "version",
            ["--format", "json"],
        )))?;
        version::read(&end)
    }

    fn engine(to: &ConnectionContext) -> Result<ResourceNode, ContractError> {
        let (_, server) = Self::version(to)?;
        Ok(ResourceNode {
            id: NodeId::parse(ENGINE)?,
            kind: ENGINE.into(),
            label: name_of(&server),
            description: Some(format!("{} {}", server.os, server.arch)),
            status: Some(Status {
                label: "Running".into(),
                tone: Tone::Success,
            }),
            cells: vec![Cell::Badge(server.version)],
            has_children: false,
        })
    }
}

fn gone() -> ContractError {
    ContractError::Unavailable {
        reason: "it is not there any more".into(),
    }
}

fn name_of(server: &Side) -> String {
    if server.platform.name.is_empty() {
        "Docker Engine".into()
    } else {
        server.platform.name.clone()
    }
}

impl ServiceProvider for Docker {
    fn endpoint(&self, _: &CallContext, to: &ConnectionContext) -> Result<String, ContractError> {
        self.address(to)?.locate(self.home.as_deref())
    }

    fn test_connection(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
    ) -> Result<ConnectionInfo, ContractError> {
        let (_, server) = Self::version(to)?;
        Ok(ConnectionInfo {
            summary: format!("{} {}", name_of(&server), server.version),
        })
    }

    fn children(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
        request: &ChildrenRequest,
    ) -> Result<ChildrenPage, ContractError> {
        if let Some(parent) = &request.parent {
            return match Target::of(parent) {
                Some(target) => tree::children(to, target, request, &self.reading),
                None => Ok(ChildrenPage::default()),
            };
        }
        let mut nodes = vec![Self::engine(to)?];
        nodes.extend(Group::ALL.map(Group::node));
        Ok(ChildrenPage {
            total: Some(nodes.len() as u64),
            nodes,
            next: None,
        })
    }

    fn nodes(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
        ids: &[NodeId],
    ) -> Result<Vec<ResourceNode>, ContractError> {
        let targets: Vec<_> = ids
            .iter()
            .filter_map(|id| Some((id, Target::of(id)?)))
            .collect();
        let mut found = tree::nodes(to, &targets)?;
        if targets.iter().any(|(_, t)| *t == Target::Engine) {
            found.push(Self::engine(to)?);
        }
        Ok(found)
    }

    fn detail(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
        node: &NodeId,
    ) -> Result<Detail, ContractError> {
        let target = Target::of(node).ok_or_else(gone)?;
        if let Target::Container(id) = target {
            let found = inspect::read(to, &[id])?;
            let c = found.first().ok_or_else(gone)?;
            return Ok(Detail {
                title: c.name().to_owned(),
                sections: c.detail(),
                truncated: false,
            });
        }
        if target != Target::Engine {
            let (title, section) = tree::detail(to, target)?.ok_or_else(gone)?;
            return Ok(Detail {
                title,
                sections: vec![section],
                truncated: false,
            });
        }
        let (all, server) = Self::version(to)?;
        let row = |key: &str, value: &str| DetailField {
            key: key.into(),
            value: value.into(),
            sensitive: false,
        };
        let fields = |title: &str, rows: Vec<DetailField>| DetailSection::Fields {
            title: title.into(),
            rows: rows.into_iter().filter(|r| !r.value.is_empty()).collect(),
        };
        Ok(Detail {
            title: name_of(&server),
            sections: vec![
                fields(
                    "Engine",
                    vec![
                        row("Version", &server.version),
                        row("API", &server.api_version),
                        row("System", &format!("{} {}", server.os, server.arch)),
                        row("Kernel", &server.kernel_version),
                        row("Address", &to.endpoint),
                    ],
                ),
                fields(
                    "Docker program",
                    vec![
                        row("Version", &all.client.version),
                        row("API", &all.client.default_api_version),
                    ],
                ),
                DetailSection::Table {
                    title: "Parts".into(),
                    columns: vec!["Name".into(), "Version".into()],
                    rows: server
                        .components
                        .into_iter()
                        .map(|c| vec![Cell::Text(c.name), Cell::Text(c.version)])
                        .collect(),
                },
            ],
            truncated: false,
        })
    }

    fn needs(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
        action: &str,
        nodes: &[NodeId],
    ) -> Result<ActionNeeds, ContractError> {
        actions::needs(to, action, nodes)
    }

    fn invoke(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        action: &str,
        nodes: &[NodeId],
        progress: &OperationSink,
    ) -> Result<OperationEnd, ContractError> {
        actions::invoke(cx, to, action, nodes, progress)
    }

    fn terminal(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        action: &str,
        node: &NodeId,
    ) -> Result<TerminalPlan, ContractError> {
        actions::terminal(cx, to, action, node)
    }

    fn stream(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
        node: &NodeId,
        stream: &str,
        lines: &LineSink,
    ) -> Result<(), ContractError> {
        match Target::of(node) {
            Some(Target::Container(id)) if stream == "logs" => logs::follow(to, id, lines),
            _ => Err(ContractError::Unsupported),
        }
    }

    fn watch(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        changes: &ChangeSink,
    ) -> Result<(), ContractError> {
        events::watch(cx, to, changes, &self.reading, || {
            Self::version(to).map(|_| ())
        })
    }
}
