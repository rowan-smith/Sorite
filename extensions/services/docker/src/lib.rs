//! The Docker service (DS-007, ADR 0067 to 0069): engines on this computer,
//! reached through the installed Docker CLI. The provider says where a
//! connection leads and names commands its manifest declares; the host
//! checks, runs and stops them. Between two calls it keeps at most the one
//! list whose pages are being read.

mod actions;
mod build;
mod compose;
mod events;
mod hash;
mod images;
mod inspect;
mod logs;
mod place;
mod reach;
mod registry;
mod runs;
mod stats;
mod stores;
mod tree;
mod version;
mod work;

use std::path::PathBuf;
use std::sync::Arc;

use ide_contracts::services::{
    ChangeSink, ConnectionContext, ConnectionInfo, ExecRequest, LineSink, OperationSink, RunBegun,
    SampleSink, ServiceProvider,
};
use ide_contracts::{
    ActionNeeds, CallContext, Cell, ChildrenPage, ChildrenRequest, ContractError, Detail,
    DetailField, DetailSection, NodeId, OperationEnd, ProgramCall, ResourceNode, RunPlan,
    RunRequest, Status, TerminalPlan, Tone,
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
    known: Arc<compose::Known>,
    built: Arc<build::Outputs>,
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
            known: Arc::default(),
            built: Arc::default(),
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
            file: None,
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

    /// Every engine makes itself an id when it first starts. One that took
    /// its place at the same address has another.
    fn identity(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
    ) -> Result<Option<String>, ContractError> {
        let end = to.program.run(ExecRequest::new(ProgramCall::new(
            "info",
            ["--format={{.ID}}"],
        )))?;
        if end.code != Some(0) {
            return Err(inspect::said(
                "Docker could not say which engine it is",
                &end.errors,
            ));
        }
        let id = String::from_utf8_lossy(&end.output).trim().to_owned();
        Ok((!id.is_empty()).then_some(id))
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
                Some(target) => tree::children(to, target, request, &self.reading, &self.known),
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
        let mut found = tree::nodes(to, &targets, &self.known)?;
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
        if let Target::Unread(file) = target {
            let all = self.known.described(to)?;
            let d = all.iter().find(|d| d.file.id == file).ok_or_else(gone)?;
            return Ok(Detail {
                title: d.file.label.clone(),
                sections: vec![DetailSection::Text {
                    title: "Why it cannot be used".into(),
                    text: d.project.as_ref().err().ok_or_else(gone)?.clone(),
                }],
                truncated: false,
            });
        }
        if let Target::Dockerfile(id) = target {
            let all = build::files(to);
            let file = all.iter().find(|f| f.id == id).ok_or_else(gone)?;
            return Ok(Detail {
                title: file.label.clone(),
                sections: build::detail(to, id)?,
                truncated: false,
            });
        }
        if let Some(sections) = stores::detail(to, target)? {
            let title = tree::nodes(to, &[(node, target)], &self.known)?;
            return Ok(Detail {
                title: title.into_iter().next().ok_or_else(gone)?.label,
                sections,
                truncated: false,
            });
        }
        if target != Target::Engine {
            let mut sections = Vec::new();
            let mut title = String::new();
            if let Some((project, service)) = actions::compose_target(node) {
                service.unwrap_or(project).clone_into(&mut title);
                sections = compose::detail(to, &self.known, project, service)?;
            }
            match tree::detail(to, target)? {
                Some((name, section)) => {
                    title = name;
                    sections.insert(0, section);
                }
                // Only described by a file so far.
                None if sections.is_empty() => return Err(gone()),
                None => {}
            }
            if let Target::Image(id, _) = target {
                sections.extend(images::detail(to, id)?);
            }
            return Ok(Detail {
                title,
                sections,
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
        if let [node] = nodes
            && let ("build", Some(Target::Dockerfile(file))) = (action, Target::of(node))
        {
            return build::needs(to, file);
        }
        if let Some(needs) = images::needs(to, action, nodes)? {
            return Ok(needs);
        }
        if let Some(needs) = stores::needs(to, action, nodes)? {
            return Ok(needs);
        }
        if let [node] = nodes
            && let Some((project, service)) = actions::compose_target(node)
            && let Some(needs) = compose::needs(to, &self.known, action, project, service)?
        {
            return Ok(needs);
        }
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
        if let [node] = nodes
            && let ("build", Some(Target::Dockerfile(file))) = (action, Target::of(node))
        {
            return build::invoke(cx, to, file, &self.built, progress);
        }
        if let Some(end) = images::invoke(cx, to, action, nodes, progress)? {
            return Ok(end);
        }
        if let Some(end) = stores::invoke(cx, to, action, nodes, progress)? {
            return Ok(end);
        }
        if let [node] = nodes
            && let Some(about) = actions::compose_target(node)
            && let Some(end) = compose::invoke(cx, to, &self.known, action, about, progress)?
        {
            return Ok(end);
        }
        actions::invoke(cx, to, action, nodes, progress)
    }

    fn plan_run(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
        request: &RunRequest,
    ) -> Result<RunPlan, ContractError> {
        runs::plan(to, request)
    }

    fn begin_run(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        request: &RunRequest,
        progress: &OperationSink,
    ) -> Result<RunBegun, ContractError> {
        runs::begin(cx, to, request, &self.built, progress)
    }

    fn created_by(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
        mark: &str,
    ) -> Result<Vec<ResourceNode>, ContractError> {
        tree::marked(to, mark)
    }

    fn clean_up(
        &self,
        _: &CallContext,
        to: &ConnectionContext,
        mark: &str,
        nodes: &[NodeId],
    ) -> Result<OperationEnd, ContractError> {
        runs::clean_up(to, mark, nodes)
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
        cx: &CallContext,
        to: &ConnectionContext,
        node: &NodeId,
        stream: &str,
        lines: &LineSink,
    ) -> Result<(), ContractError> {
        match Target::of(node) {
            Some(Target::Container(id)) if stream == "logs" => logs::follow(to, id, lines),
            Some(Target::Project(project)) if stream == "logs" => {
                logs::follow_project(to, project, None, lines)
            }
            Some(Target::Service(project, service)) if stream == "logs" => {
                logs::follow_project(to, project, Some(service), lines)
            }
            Some(Target::Dockerfile(file)) if stream == "build" => {
                if !build::files(to).iter().any(|f| f.id == file) {
                    return Err(gone());
                }
                self.built.follow(cx, to.connection, file, lines);
                Ok(())
            }
            _ => Err(ContractError::Unsupported),
        }
    }

    fn sample(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        nodes: &[NodeId],
        samples: &SampleSink,
    ) -> Result<(), ContractError> {
        stats::sample(cx, to, &self.reading, nodes, samples)
    }

    fn watch(
        &self,
        cx: &CallContext,
        to: &ConnectionContext,
        changes: &ChangeSink,
    ) -> Result<(), ContractError> {
        let end = events::watch(cx, to, changes, &self.reading, || {
            Self::version(to).map(|_| ())
        });
        self.built.forget(to.connection);
        end
    }
}
