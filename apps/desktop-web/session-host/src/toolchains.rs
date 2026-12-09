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

use ide_core::tool_discovery::ShellImport;
use ide_core::toolchains::launch::LaunchKind;
use ide_core::toolchains::{Health, Installation, VersionSource};
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::{BridgeError, Event};

/// Installations returned by one `toolchain_list` call.
const MAX_WIRE_INSTALLATIONS: usize = 2_000;
/// Diagnostics returned by one call.
const MAX_WIRE_DIAGNOSTICS: usize = 500;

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
        })
    }

    /// Discover the active ecosystems again (the newer run cancels an
    /// older one).
    pub fn toolchain_rediscover(&mut self) -> Result<(), BridgeError> {
        self.ide.toolchains_rediscover();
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
