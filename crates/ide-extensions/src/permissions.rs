//! Extension permissions (manifest format 4, PF-013).
//!
//! An extension names what it needs, each with a reason shown to the user
//! before it is enabled. A permission maps onto one access class of the
//! core's single access check (PF-005), so an extension caller is allowed
//! exactly what the user granted it, per workspace. Some permissions only
//! allow registering into a host registry and have no class.
//!
//! There is deliberately no permission for reading outside the workspace,
//! writing without review, an arbitrary shell, changing trust or security
//! settings, other extensions' data or the model provider's credentials.

use ide_contracts::wire::{AccessClass, Privilege, Sensitivity};

/// Longest reason a manifest may give for one permission.
pub const MAX_PERMISSION_REASON: usize = 200;
/// Upper bound on permissions one manifest requests.
pub const MAX_PERMISSIONS: usize = 32;
const MAX_TARGET: usize = 64;

/// One permission an extension asks for.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Permission {
    /// Queries over files and documents inside the granted roots.
    WorkspaceRead,
    /// File names, project graph, symbols.
    WorkspaceStructure,
    /// Returning proposals for review.
    WorkspacePropose,
    /// Invoking named commands.
    CommandsRun,
    VcsRead,
    DebugRead,
    TerminalRead,
    TasksRead,
    /// Starting one tool, resolved by the toolchain service.
    ProcessLaunch(String),
    /// Starting the language servers the manifest declares (PF-014).
    ProcessLanguageServer,
    /// Starting the debug adapters the manifest declares (PF-014).
    ProcessDebugAdapter,
    /// Requests to one host through the single outbound client.
    Network(String),
    /// One named secret from the operating system's store.
    Secret(String),
    AiTools,
    AiContext,
    AiWorkflows,
    /// Calling a model through the AI service, under the user's grants.
    AiModel,
    /// An isolated custom view (Tier 3; refused until that tier exists).
    UiCustomView,
}

impl Permission {
    /// Parse a permission name such as `workspace.read` or
    /// `process.launch:gopls`.
    pub fn parse(name: &str) -> Result<Self, String> {
        if let Some((kind, target)) = name.split_once(':') {
            let check = |valid: fn(&str) -> bool, what: &str| {
                if valid(target) {
                    Ok(target.to_owned())
                } else {
                    Err(format!("`{name}`: `{target}` is not a valid {what}"))
                }
            };
            return match kind {
                "process.launch" => check(valid_tool, "tool name").map(Self::ProcessLaunch),
                "network" => check(valid_host, "host name").map(Self::Network),
                "secrets" => check(valid_secret, "secret name").map(Self::Secret),
                _ => Err(format!("unknown permission `{name}`")),
            };
        }
        Ok(match name {
            "workspace.read" => Self::WorkspaceRead,
            "workspace.structure" => Self::WorkspaceStructure,
            "workspace.propose" => Self::WorkspacePropose,
            "commands.run" => Self::CommandsRun,
            "vcs.read" => Self::VcsRead,
            "debug.read" => Self::DebugRead,
            "terminal.read" => Self::TerminalRead,
            "tasks.read" => Self::TasksRead,
            "ai.tools" => Self::AiTools,
            "ai.context" => Self::AiContext,
            "ai.workflows" => Self::AiWorkflows,
            "ai.model" => Self::AiModel,
            "ui.customView" => Self::UiCustomView,
            "process.languageServer" => Self::ProcessLanguageServer,
            "process.debugAdapter" => Self::ProcessDebugAdapter,
            "process.launch" | "network" | "secrets" => {
                return Err(format!("`{name}` needs a target, as in `{name}:<name>`"));
            }
            _ => return Err(format!("unknown permission `{name}`")),
        })
    }

    /// The name as written in a manifest.
    pub fn name(&self) -> String {
        match self {
            Self::WorkspaceRead => "workspace.read".into(),
            Self::WorkspaceStructure => "workspace.structure".into(),
            Self::WorkspacePropose => "workspace.propose".into(),
            Self::CommandsRun => "commands.run".into(),
            Self::VcsRead => "vcs.read".into(),
            Self::DebugRead => "debug.read".into(),
            Self::TerminalRead => "terminal.read".into(),
            Self::TasksRead => "tasks.read".into(),
            Self::ProcessLaunch(tool) => format!("process.launch:{tool}"),
            Self::ProcessLanguageServer => "process.languageServer".into(),
            Self::ProcessDebugAdapter => "process.debugAdapter".into(),
            Self::Network(host) => format!("network:{host}"),
            Self::Secret(name) => format!("secrets:{name}"),
            Self::AiTools => "ai.tools".into(),
            Self::AiContext => "ai.context".into(),
            Self::AiWorkflows => "ai.workflows".into(),
            Self::AiModel => "ai.model".into(),
            Self::UiCustomView => "ui.customView".into(),
        }
    }

    /// The access class of the core's check this permission allows, or
    /// `None` for permissions that only allow registering into a registry.
    pub fn class(&self) -> Option<AccessClass> {
        Some(match self {
            Self::WorkspaceRead => AccessClass::Query(Sensitivity::Content),
            Self::WorkspaceStructure => AccessClass::Query(Sensitivity::Structure),
            Self::WorkspacePropose => AccessClass::Proposal,
            Self::CommandsRun => AccessClass::Command,
            Self::VcsRead => AccessClass::Query(Sensitivity::History),
            Self::DebugRead => AccessClass::Query(Sensitivity::Debugger),
            Self::TerminalRead | Self::TasksRead => AccessClass::Query(Sensitivity::Runtime),
            Self::ProcessLaunch(_) | Self::ProcessLanguageServer | Self::ProcessDebugAdapter => {
                AccessClass::Privileged(Privilege::Process)
            }
            Self::Network(_) | Self::AiModel => AccessClass::Privileged(Privilege::Network),
            Self::Secret(_) => AccessClass::Privileged(Privilege::Secret),
            Self::AiTools | Self::AiContext | Self::AiWorkflows | Self::UiCustomView => {
                return None;
            }
        })
    }

    /// The permission that allows a query of `class`, for telling an
    /// author or a person what is missing.
    pub fn for_query(class: AccessClass) -> Option<Self> {
        [
            Self::WorkspaceRead,
            Self::WorkspaceStructure,
            Self::VcsRead,
            Self::DebugRead,
            Self::TasksRead,
        ]
        .into_iter()
        .find(|p| p.class() == Some(class))
    }

    /// Starts a program (consent must name it; a change asks again).
    pub fn is_executable(&self) -> bool {
        matches!(
            self,
            Self::ProcessLaunch(_) | Self::ProcessLanguageServer | Self::ProcessDebugAdapter
        )
    }

    /// What the permission allows, for the consent prompt.
    pub fn summary(&self) -> String {
        match self {
            Self::WorkspaceRead => "Read files and documents in the workspace".into(),
            Self::WorkspaceStructure => "See file names, the project graph and symbols".into(),
            Self::WorkspacePropose => "Propose changes for your review".into(),
            Self::CommandsRun => "Run commands".into(),
            Self::VcsRead => "Read version control history and authors".into(),
            Self::DebugRead => "Read paused program state".into(),
            Self::TerminalRead => "Read terminal output".into(),
            Self::TasksRead => "Read task output".into(),
            Self::ProcessLaunch(tool) => format!(
                "Start `{tool}`, found by Sorite's toolchain service; it runs with your full privileges and is not sandboxed"
            ),
            Self::ProcessLanguageServer => "Start the language servers it declares, found by Sorite's toolchain service; they run with your full privileges and are not sandboxed".into(),
            Self::ProcessDebugAdapter => "Start the debug adapters it declares, found by Sorite's toolchain service; they run with your full privileges and are not sandboxed".into(),
            Self::Network(host) => format!("Connect to {host}"),
            Self::Secret(name) => format!("Read the secret `{name}`"),
            Self::AiTools => "Add tools for AI agents".into(),
            Self::AiContext => "Add context sources for AI requests".into(),
            Self::AiWorkflows => "Add AI workflows".into(),
            Self::AiModel => "Call an AI model with your AI settings".into(),
            Self::UiCustomView => "Show its own isolated view".into(),
        }
    }
}

impl std::fmt::Display for Permission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name())
    }
}

/// A tool name as the toolchain service knows it: never a path.
fn valid_tool(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_TARGET
        && s.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.+".contains(c))
        && !s.contains("..")
}

/// A lowercase DNS name: no scheme, port, path or wildcard.
fn valid_host(s: &str) -> bool {
    s.len() <= 253
        && s.contains('.')
        && s.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        })
}

fn valid_secret(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_TARGET
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_.".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_map_to_classes() {
        for name in [
            "workspace.read",
            "workspace.structure",
            "workspace.propose",
            "commands.run",
            "vcs.read",
            "debug.read",
            "terminal.read",
            "tasks.read",
            "process.launch:gopls",
            "network:api.example.com",
            "secrets:token",
            "ai.tools",
            "ai.context",
            "ai.workflows",
            "ai.model",
            "ui.customView",
        ] {
            let permission = Permission::parse(name).unwrap();
            assert_eq!(permission.name(), name);
            assert!(!permission.summary().is_empty());
        }
        assert_eq!(
            Permission::parse("workspace.read").unwrap().class(),
            Some(AccessClass::Query(Sensitivity::Content))
        );
        assert_eq!(
            Permission::parse("process.launch:dlv").unwrap().class(),
            Some(AccessClass::Privileged(Privilege::Process))
        );
        assert_eq!(Permission::parse("ai.tools").unwrap().class(), None);
    }

    #[test]
    fn nothing_outside_the_table_parses() {
        for bad in [
            "workspace.write",
            "fs.read",
            "shell",
            "trust.change",
            "process.launch",
            "process.launch:/bin/sh",
            "process.launch:../x",
            "process.launch:Go",
            "network:http://x.com",
            "network:*.example.com",
            "network:localhost:80",
            "network:nodot",
            "secrets:",
            "secrets:a b",
            "",
        ] {
            assert!(Permission::parse(bad).is_err(), "{bad}");
        }
    }
}
