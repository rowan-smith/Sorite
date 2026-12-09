//! Toolchains (Phase 3 task 013A): what the core's discovery found, for
//! diagnostics and, from 013D, the toolchain settings.
//!
//! `toolchain_list` activates every ecosystem (the listing is the one
//! place that needs them all) and returns the latest snapshot, which may
//! still be in progress (`discovering`); `toolchainsChanged` says a newer
//! one arrived. `toolchain_rediscover` starts a run on request. Nothing
//! here runs a tool: the core decides what may run, and under which
//! folder permission, on its worker.

use std::path::Path;

use ide_core::ProjectsState;
use ide_core::tool_discovery::ShellImport;
use ide_core::toolchains::launch::LaunchKind;
use ide_core::toolchains::requirements::{Outcome, Resolution, Role};
use ide_core::toolchains::{Health, Installation, VersionSource};
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Installations returned by one `toolchain_list` call.
const MAX_WIRE_INSTALLATIONS: usize = 2_000;
/// Diagnostics returned by one call.
const MAX_WIRE_DIAGNOSTICS: usize = 500;
/// Overrides returned by one call.
const MAX_WIRE_OVERRIDES: usize = 200;
/// Candidates listed per requirement.
const MAX_WIRE_CANDIDATES: usize = 20;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireInstallation {
    pub tool: String,
    pub ecosystem: String,
    /// Kind label (`Compiler`, `Language server`…).
    pub kind: String,
    pub version: Option<String>,
    /// Where the version came from, or why it is unknown.
    pub version_from: String,
    pub archs: Vec<String>,
    pub root: String,
    pub executable: String,
    /// How it was found (`rustup`, `PATH`, `user override`…).
    pub origin: String,
    /// `ok`, `confined`, `broken`, `wrongArchitecture`, `inaccessible`.
    pub health: String,
    pub health_detail: Option<String>,
    pub shim: bool,
    /// The one the core would choose for this tool.
    pub preferred: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireToolDiagnostic {
    pub tool: String,
    pub ecosystem: String,
    pub message: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WireShellImport {
    Off,
    Running,
    Done {
        shell: String,
        path_entries: u32,
        variables: u32,
        millis: u64,
    },
    Failed {
        reason: String,
    },
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireToolchains {
    pub discovering: bool,
    /// Ecosystems discovery covers now.
    pub ecosystems: Vec<String>,
    pub installations: Vec<WireInstallation>,
    pub diagnostics: Vec<WireToolDiagnostic>,
    /// `terminal`, `desktop` or `unknown`.
    pub launch: String,
    pub shell_import: WireShellImport,
    pub millis: u64,
    pub spawned: u32,
    pub cancelled: bool,
    /// Bounds were hit (here or in discovery): not everything is listed.
    pub truncated: bool,
    /// The user's overrides (settings and those set here).
    pub overrides: Vec<WireOverride>,
    /// Tool ids an override can be set for.
    pub tools: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireOverride {
    pub tool: String,
    pub path: String,
    /// Set from this view (it can be cleared here); otherwise it is in
    /// settings.toml.
    pub from_view: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireToolDir {
    pub tool: String,
    pub dir: String,
}

/// The environment a task or launch of a project gets, before it runs.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireTaskEnvironment {
    /// Folders of the resolved tools, first on `PATH`.
    pub tool_dirs: Vec<WireToolDir>,
    /// The whole `PATH`, in order.
    pub path: Vec<String>,
    /// Discovery had not finished: a quick discovery (nothing run) was used.
    pub quick: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireCandidate {
    pub executable: String,
    pub version: Option<String>,
    pub origin: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireRequirement {
    pub tool: String,
    /// `project` or `service`.
    pub role: String,
    /// Workspace path of the file that states it.
    pub file: Option<String>,
    pub line: Option<u32>,
    /// As written.
    pub text: String,
    /// The constraint in words.
    pub wanted: String,
    /// `chosen`, `ambiguous` or `none`.
    pub outcome: String,
    pub chosen: Option<WireCandidate>,
    pub explanation: String,
    pub problems: Vec<String>,
    /// The tool's usable installations, for choosing one.
    pub candidates: Vec<WireCandidate>,
    /// The requirement that decides for this tool (others are checked
    /// against it).
    pub deciding: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireFileProblem {
    pub file: String,
    pub message: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireProjectToolchains {
    pub project: String,
    pub language: String,
    pub root: String,
    pub requirements: Vec<WireRequirement>,
    pub file_problems: Vec<WireFileProblem>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireRequirements {
    pub reading: bool,
    pub projects: Vec<WireProjectToolchains>,
}

fn candidate(i: &ide_core::toolchains::Installation) -> WireCandidate {
    WireCandidate {
        executable: text(&i.executable),
        version: i.version.clone(),
        origin: i.origin.describe(),
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn wire_installation(i: &Installation, preferred: bool) -> WireInstallation {
    let (health, health_detail) = match &i.health {
        Health::Ok => ("ok", None),
        Health::Confined(why) => ("confined", Some(why.clone())),
        Health::Broken(why) => ("broken", Some(why.clone())),
        Health::WrongArchitecture { found, host } => (
            "wrongArchitecture",
            Some(format!(
                "built for {}, this machine is {}",
                found
                    .iter()
                    .map(|a| a.label())
                    .collect::<Vec<_>>()
                    .join(", "),
                host.label()
            )),
        ),
        Health::Inaccessible(why) => ("inaccessible", Some(why.clone())),
    };
    let version_from = match (&i.version_source, &i.version_note) {
        (Some(VersionSource::File(f)), _) => format!("read from {}", text(f)),
        (Some(VersionSource::Path), _) => "from the installation folder".to_owned(),
        (Some(VersionSource::Command), _) => "reported by the tool".to_owned(),
        (None, Some(note)) => note.clone(),
        (None, None) => "unknown".to_owned(),
    };
    WireInstallation {
        tool: i.tool.clone(),
        ecosystem: i.ecosystem.clone(),
        kind: i.kind.label().to_owned(),
        version: i.version.clone(),
        version_from,
        archs: i.archs.iter().map(|a| a.label().to_owned()).collect(),
        root: text(&i.root),
        executable: text(&i.executable),
        origin: i.origin.describe(),
        health: health.to_owned(),
        health_detail,
        shim: i.shim,
        preferred,
    }
}

fn wire_import(import: &ShellImport) -> WireShellImport {
    match import {
        ShellImport::Off => WireShellImport::Off,
        ShellImport::Running => WireShellImport::Running,
        ShellImport::Done {
            shell,
            path,
            variables,
            millis,
        } => WireShellImport::Done {
            shell: text(shell),
            path_entries: u32::try_from(path.len()).unwrap_or(u32::MAX),
            variables: u32::try_from(*variables).unwrap_or(u32::MAX),
            millis: *millis,
        },
        ShellImport::Failed(reason) => WireShellImport::Failed {
            reason: reason.clone(),
        },
    }
}

impl Owner {
    /// The toolchains found so far, activating every ecosystem.
    pub fn toolchain_list(&mut self) -> Result<WireToolchains, BridgeError> {
        self.ide.toolchains_activate_all();
        self.toolchains_seen = self.ide.toolchains_version();
        let launch = match self.ide.launch_environment().kind {
            LaunchKind::Terminal => "terminal",
            LaunchKind::Desktop => "desktop",
            LaunchKind::Unknown => "unknown",
        };
        let snapshot = self.ide.toolchains();
        let mut installations = Vec::new();
        let mut diagnostics = Vec::new();
        let mut truncated = false;
        let (mut millis, mut spawned, mut cancelled) = (0, 0, false);
        if let Some(snapshot) = &snapshot {
            // Installations come ordered by tool, then precedence: the
            // first usable one of each tool is the core's choice.
            let mut chosen: Option<&str> = None;
            for i in &snapshot.installations {
                let preferred = i.health.usable() && chosen != Some(i.tool.as_str());
                if preferred {
                    chosen = Some(i.tool.as_str());
                }
                if installations.len() == MAX_WIRE_INSTALLATIONS {
                    truncated = true;
                    break;
                }
                installations.push(wire_installation(i, preferred));
            }
            for d in &snapshot.diagnostics {
                if diagnostics.len() == MAX_WIRE_DIAGNOSTICS {
                    truncated = true;
                    break;
                }
                diagnostics.push(WireToolDiagnostic {
                    tool: d.tool.clone(),
                    ecosystem: d.ecosystem.clone(),
                    message: d.message(),
                });
            }
            truncated |= snapshot.truncated;
            millis = u64::try_from(snapshot.stats.wall.as_millis()).unwrap_or(u64::MAX);
            spawned = u32::try_from(snapshot.stats.spawned).unwrap_or(u32::MAX);
            cancelled = snapshot.cancelled;
        }
        Ok(WireToolchains {
            discovering: self.ide.toolchains_discovering(),
            ecosystems: self.ide.toolchains_active(),
            installations,
            diagnostics,
            launch: launch.to_owned(),
            shell_import: wire_import(self.ide.shell_import()),
            millis,
            spawned,
            cancelled,
            truncated,
            overrides: self
                .ide
                .tool_overrides()
                .into_iter()
                .take(MAX_WIRE_OVERRIDES)
                .map(|(tool, path, from_view)| WireOverride {
                    tool,
                    path: text(&path),
                    from_view,
                })
                .collect(),
            tools: self.ide.known_tools().into_iter().map(|(t, _)| t).collect(),
        })
    }

    /// Set (a path the native picker returned) or clear the user's
    /// override for `tool`. The page never sends a path.
    pub fn toolchain_set_override(
        &mut self,
        tool: &str,
        path: Option<&Path>,
    ) -> Result<(), BridgeError> {
        if tool.is_empty() || tool.len() > 64 {
            return Err(BridgeError::invalid("tool"));
        }
        self.ide
            .set_tool_override(tool, path)
            .map_err(BridgeError::Refused)?;
        self.report_toolchains_changes();
        Ok(())
    }

    /// What a task of `project` (or a custom task) would get, built from
    /// the resolved installations. Nothing runs.
    pub fn toolchain_environment(
        &mut self,
        project: Option<&str>,
    ) -> Result<WireTaskEnvironment, BridgeError> {
        let descriptor = match project {
            Some(id) => match self.ide.projects() {
                ProjectsState::Ready(r) => Some(
                    r.projects
                        .iter()
                        .find(|p| p.id == id)
                        .cloned()
                        .ok_or_else(|| BridgeError::NotFound("project".into()))?,
                ),
                _ => return Err(BridgeError::NotFound("project".into())),
            },
            None => None,
        };
        let env = self.ide.task_environment(descriptor.as_ref());
        Ok(WireTaskEnvironment {
            tool_dirs: env
                .tool_dirs
                .iter()
                .map(|(tool, dir)| WireToolDir {
                    tool: tool.clone(),
                    dir: text(dir),
                })
                .collect(),
            path: env.path.iter().map(|p| text(p)).collect(),
            quick: env.quick,
        })
    }

    /// Discover the active ecosystems again (the newer run cancels an
    /// older one).
    pub fn toolchain_rediscover(&mut self) -> Result<(), BridgeError> {
        self.ide.toolchains_rediscover();
        self.report_toolchains_changes();
        Ok(())
    }

    /// What each project needs and what it gets. The first call starts
    /// reading the projects' version files; `toolchainsChanged` follows.
    pub fn toolchain_requirements(&mut self) -> Result<WireRequirements, BridgeError> {
        if self.ide.workspace().is_none() {
            return Err(BridgeError::NoWorkspace);
        }
        let view = self.ide.project_toolchains();
        self.toolchains_seen = self.ide.toolchains_version();
        let snapshot = self.ide.toolchains();
        let projects = view
            .projects
            .iter()
            .map(|p| {
                let mut deciding_seen: Vec<(&str, Role)> = Vec::new();
                WireProjectToolchains {
                    project: p.project.clone(),
                    language: p.language.clone(),
                    root: self.wire_path(&p.root),
                    requirements: p
                        .resolutions
                        .iter()
                        .map(|r| {
                            let key = (r.requirement.tool.as_str(), r.requirement.role);
                            let deciding = !deciding_seen.contains(&key);
                            deciding_seen.push(key);
                            self.wire_requirement(r, snapshot.as_deref(), deciding)
                        })
                        .collect(),
                    file_problems: p
                        .file_problems
                        .iter()
                        .map(|(f, m)| WireFileProblem {
                            file: self.wire_path(f),
                            message: m.clone(),
                        })
                        .collect(),
                }
            })
            .collect();
        Ok(WireRequirements {
            reading: view.reading,
            projects,
        })
    }

    fn wire_requirement(
        &self,
        r: &Resolution,
        snapshot: Option<&ide_core::toolchains::Snapshot>,
        deciding: bool,
    ) -> WireRequirement {
        let req = &r.requirement;
        WireRequirement {
            tool: req.tool.clone(),
            role: match req.role {
                Role::Project => "project",
                Role::Service => "service",
            }
            .into(),
            file: req.source.file.as_deref().map(|f| self.wire_path(f)),
            line: req.source.line,
            text: req.source.text.clone(),
            wanted: req.constraint.describe(),
            outcome: match r.outcome {
                Outcome::Chosen(_) => "chosen",
                Outcome::Ambiguous(_) => "ambiguous",
                Outcome::None => "none",
            }
            .into(),
            chosen: r.chosen().map(candidate),
            explanation: r.explanation.clone(),
            problems: r.problems.clone(),
            candidates: candidates(snapshot, &req.tool),
            deciding,
        }
    }

    /// Choose (or forget) the installation of `tool` for `project`. The
    /// page names an entry of the requirement's `candidates`; it never
    /// sends a path of its own.
    pub fn toolchain_select(
        &mut self,
        project: &str,
        tool: &str,
        index: Option<usize>,
        executable: Option<&str>,
    ) -> Result<(), BridgeError> {
        if tool.is_empty() || tool.len() > 64 {
            return Err(BridgeError::invalid("tool"));
        }
        match self.ide.projects() {
            ProjectsState::Ready(r) if r.projects.iter().any(|p| p.id == project) => {}
            _ => return Err(BridgeError::NotFound("project".into())),
        }
        let path = match index {
            Some(i) => {
                let snapshot = self.ide.toolchains();
                let list = candidates(snapshot.as_deref(), tool);
                let entry = list
                    .get(i)
                    .ok_or_else(|| BridgeError::invalid("toolchain index"))?;
                if executable != Some(entry.executable.as_str()) {
                    return Err(BridgeError::Refused(
                        "the toolchain list changed; choose again".into(),
                    ));
                }
                snapshot
                    .as_deref()
                    .and_then(|s| {
                        s.of(tool)
                            .iter()
                            .find(|i| text(&i.executable) == entry.executable)
                    })
                    .map(|i| i.executable.clone())
                    .map(Some)
                    .ok_or_else(|| {
                        BridgeError::Refused("the toolchain list changed; choose again".into())
                    })?
            }
            None => None,
        };
        self.ide
            .select_project_tool(project, tool, path.as_deref())
            .map_err(BridgeError::Refused)?;
        self.report_toolchains_changes();
        Ok(())
    }

    pub(crate) fn report_toolchains_changes(&mut self) {
        let seen = self.ide.toolchains_version();
        if seen != self.toolchains_seen {
            self.toolchains_seen = seen;
            self.emit(Event::ToolchainsChanged);
        }
    }
}

/// The usable installations of `tool`, in precedence order (bounded).
fn candidates(snapshot: Option<&ide_core::toolchains::Snapshot>, tool: &str) -> Vec<WireCandidate> {
    snapshot
        .map(|s| {
            s.of(tool)
                .iter()
                .filter(|i| i.health.usable())
                .take(MAX_WIRE_CANDIDATES)
                .map(candidate)
                .collect()
        })
        .unwrap_or_default()
}
