//! What an installed tool is: its kind, where it came from, its version,
//! architecture and health. Snapshots are immutable once built.

use std::cmp::Ordering;
use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// What a tool does for the IDE.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ToolKind {
    Sdk,
    Compiler,
    Runtime,
    LanguageServer,
    DebugAdapter,
    BuildTool,
    PackageManager,
    FormatterOrLinter,
    Profiler,
    VcsClient,
    /// Reaches a service, such as an engine or a cluster (DS-007).
    ServiceClient,
    /// Reads compiled code back into source (Phase 3 022).
    Decompiler,
}

impl ToolKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sdk => "SDK",
            Self::Compiler => "compiler",
            Self::Runtime => "runtime",
            Self::LanguageServer => "language server",
            Self::DebugAdapter => "debug adapter",
            Self::BuildTool => "build tool",
            Self::PackageManager => "package manager",
            Self::FormatterOrLinter => "formatter or linter",
            Self::Profiler => "profiler",
            Self::VcsClient => "version control client",
            Self::ServiceClient => "service client",
            Self::Decompiler => "decompiler",
        }
    }
}

/// Who set an explicit override.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OverrideScope {
    /// The user's own settings.
    User,
    /// The workspace (all folders of one workspace).
    Workspace,
    /// One project.
    Project,
}

/// Where an installation was found. Earlier variants take precedence
/// ([`Origin::rank`]).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    /// An explicit executable or directory override.
    Override(OverrideScope),
    /// Installed by Sorite (task 013C).
    Managed,
    /// A version manager (rustup, pyenv, nvm, SDKMAN…).
    VersionManager(String),
    /// A package manager's prefix (Homebrew, Scoop…).
    PackageManager(String),
    /// A vendor locator (registry, `vswhere`, `xcode-select`, `java_home`).
    Vendor(String),
    /// A standard operating-system location.
    System,
    /// Found on `PATH` (the process's or the imported login shell's).
    Path,
}

impl Origin {
    /// Lower is preferred. Overrides: project, then workspace, then user.
    pub fn rank(&self) -> u8 {
        match self {
            Self::Override(OverrideScope::Project) => 0,
            Self::Override(OverrideScope::Workspace) => 1,
            Self::Override(OverrideScope::User) => 2,
            Self::Managed => 3,
            Self::VersionManager(_) => 4,
            Self::PackageManager(_) | Self::Vendor(_) => 5,
            Self::System => 6,
            Self::Path => 7,
        }
    }

    /// The version manager or package manager it came from.
    pub fn manager(&self) -> Option<&str> {
        match self {
            Self::VersionManager(name) | Self::PackageManager(name) => Some(name),
            _ => None,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Override(OverrideScope::User) => "your override".into(),
            Self::Override(OverrideScope::Workspace) => "the workspace's override".into(),
            Self::Override(OverrideScope::Project) => "the project's override".into(),
            Self::Managed => "installed by Sorite".into(),
            Self::VersionManager(name) => format!("version manager {name}"),
            Self::PackageManager(name) => format!("package manager {name}"),
            Self::Vendor(name) => format!("located by {name}"),
            Self::System => "system location".into(),
            Self::Path => "PATH".into(),
        }
    }
}

/// Operating systems Sorite runs on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    Linux,
    Macos,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else {
            Self::Linux
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
        }
    }
}

/// A CPU architecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Arch {
    X86_64,
    Aarch64,
    X86,
    Arm,
}

impl Arch {
    pub fn current() -> Option<Self> {
        match std::env::consts::ARCH {
            "x86_64" => Some(Self::X86_64),
            "aarch64" => Some(Self::Aarch64),
            "x86" => Some(Self::X86),
            "arm" => Some(Self::Arm),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "arm64",
            Self::X86 => "x86",
            Self::Arm => "arm",
        }
    }
}

/// Where a version came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VersionSource {
    /// A metadata file, read without running anything.
    File(PathBuf),
    /// The installation's path (for example `~/.pyenv/versions/3.12.1`).
    Path,
    /// The tool's own output (supervised, time-limited).
    Command,
}

/// Whether an installation can be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Health {
    Ok,
    /// Usable but sandboxed (Snap, Flatpak): it may not see every file.
    Confined(String),
    /// Present but cannot run (not executable, dangling link, failed).
    Broken(String),
    /// Built for another architecture that this machine cannot run.
    WrongArchitecture {
        found: Vec<Arch>,
        host: Arch,
    },
    /// Cannot be read (permissions).
    Inaccessible(String),
}

impl Health {
    pub fn usable(&self) -> bool {
        matches!(self, Self::Ok | Self::Confined(_))
    }
}

/// One installation of one tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installation {
    /// Tool id from its probe (`rustc`, `python`, `node`…).
    pub tool: String,
    pub ecosystem: String,
    pub kind: ToolKind,
    pub version: Option<String>,
    pub version_source: Option<VersionSource>,
    /// Why the version is unknown, when it is.
    pub version_note: Option<String>,
    /// Architectures of the executable (empty: unknown, or a script).
    pub archs: Vec<Arch>,
    /// The installation folder.
    pub root: PathBuf,
    pub executable: PathBuf,
    pub origin: Origin,
    pub health: Health,
    /// A launcher that forwards to another installation (rustup proxies,
    /// pyenv shims, `.cmd` wrappers).
    pub shim: bool,
    /// Position of the executable's folder on the launch `PATH` (then the
    /// login shell's), when it is on it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_order: Option<u32>,
    /// The tool whose executable runs this installation (`dotnet` for an
    /// SDK folder): only the installations of the host that would run are
    /// eligible ([`crate::requirements::resolve`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// What it has beyond its executable, and lacks (P4-037). Empty for a
    /// launcher and for a tool whose probe describes none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<crate::components::Component>,
}

impl Installation {
    /// The precedence tier: the origin's rank, except that system folders
    /// and `PATH` form one tier ordered by the launch `PATH`, as a terminal
    /// would (a folder the user put before `/usr/bin` wins), with system
    /// folders that are not on `PATH` after it.
    pub fn tier(&self) -> (u8, u32) {
        match self.origin {
            Origin::System | Origin::Path => {
                (Origin::System.rank(), self.path_order.unwrap_or(u32::MAX))
            }
            _ => (self.origin.rank(), 0),
        }
    }

    /// Precedence: tier, then newer versions, then path (stable order).
    pub fn precedence(&self, other: &Self) -> Ordering {
        self.tier()
            .cmp(&other.tier())
            .then_with(|| compare_versions(other.version.as_deref(), self.version.as_deref()))
            .then_with(|| self.executable.cmp(&other.executable))
    }
}

/// What is wrong, for a diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Problem {
    Missing,
    Broken,
    WrongArchitecture,
    Inaccessible,
    /// An override that does not point at the tool.
    InvalidOverride,
}

/// One diagnostic shape for every toolchain problem: the tool, the
/// reason, and where Sorite looked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub tool: String,
    pub ecosystem: String,
    pub problem: Problem,
    pub detail: String,
    pub searched: Vec<PathBuf>,
}

impl Diagnostic {
    /// One line naming the tool, the reason and the searched locations.
    pub fn message(&self) -> String {
        let reason = match self.problem {
            Problem::Missing => "was not found".to_owned(),
            Problem::Broken => format!("is broken: {}", self.detail),
            Problem::WrongArchitecture => format!("has the wrong architecture: {}", self.detail),
            Problem::Inaccessible => format!("cannot be read: {}", self.detail),
            Problem::InvalidOverride => format!("override is not usable: {}", self.detail),
        };
        let mut text = format!("{} {reason}", self.tool);
        if !self.searched.is_empty() {
            let shown: Vec<String> = self
                .searched
                .iter()
                .take(12)
                .map(|p| p.display().to_string())
                .collect();
            text.push_str(&format!(". Searched: {}", shown.join(", ")));
            if self.searched.len() > shown.len() {
                text.push_str(&format!(" and {} more", self.searched.len() - shown.len()));
            }
        }
        text
    }
}

/// Cost of one discovery run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    pub wall: Duration,
    pub spawned: usize,
    pub folders_read: usize,
    pub files_read: usize,
}

/// The result of discovery for some ecosystems. Immutable.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Ecosystems this snapshot covers.
    pub ecosystems: Vec<String>,
    /// All installations, ordered by tool, then precedence.
    pub installations: Vec<Installation>,
    pub diagnostics: Vec<Diagnostic>,
    pub stats: Stats,
    /// Discovery was cancelled; the snapshot is partial.
    pub cancelled: bool,
    /// Bounds were hit; some installations are not listed.
    pub truncated: bool,
}

/// The installation a tool would use, by precedence alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice<'a> {
    None,
    One(&'a Installation),
    /// Two or more usable installations are equally good: nothing is
    /// picked silently.
    Ambiguous(&'a [Installation]),
}

impl Snapshot {
    /// The installations of `tool`, best first.
    pub fn of(&self, tool: &str) -> &[Installation] {
        let start = self
            .installations
            .partition_point(|i| i.tool.as_str() < tool);
        let end = start
            + self.installations[start..]
                .iter()
                .take_while(|i| i.tool == tool)
                .count();
        &self.installations[start..end]
    }

    /// The usable installation `tool` would use, or why there is none.
    pub fn choice(&self, tool: &str) -> Choice<'_> {
        let all = self.of(tool);
        let Some(first) = all.iter().position(|i| i.health.usable()) else {
            return Choice::None;
        };
        let best = &all[first];
        let ties = all[first..]
            .iter()
            .take_while(|i| {
                i.health.usable()
                    && i.origin.rank() == best.origin.rank()
                    && compare_versions(i.version.as_deref(), best.version.as_deref())
                        == Ordering::Equal
            })
            .count();
        if ties > 1 {
            Choice::Ambiguous(&all[first..first + ties])
        } else {
            Choice::One(best)
        }
    }
}

/// Compare dotted versions numerically (`1.10` > `1.9`); a numeric part
/// beats a word (`1.2.0` > `1.2.0-beta`); unknown versions sort last.
pub fn compare_versions(a: Option<&str>, b: Option<&str>) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Less,
        (Some(_), None) => Ordering::Greater,
        (Some(a), Some(b)) => {
            let parts = |s: &str| -> Vec<Part> {
                s.trim_start_matches(['v', 'V'])
                    .split(['.', '-', '+', '_'])
                    .map(|p| match p.parse::<u64>() {
                        Ok(n) => Part::Num(n),
                        Err(_) => Part::Word(p.to_ascii_lowercase()),
                    })
                    .collect()
            };
            let (a, b) = (parts(a), parts(b));
            for i in 0..a.len().max(b.len()) {
                let ord = match (a.get(i), b.get(i)) {
                    (Some(x), Some(y)) => x.cmp(y),
                    // `1.2` < `1.2.1`, but `1.2` > `1.2-beta`.
                    (None, Some(Part::Num(_))) => Ordering::Less,
                    (None, Some(Part::Word(_))) => Ordering::Greater,
                    (Some(Part::Num(_)), None) => Ordering::Greater,
                    (Some(Part::Word(_)), None) => Ordering::Less,
                    (None, None) => Ordering::Equal,
                };
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            Ordering::Equal
        }
    }
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    // Words sort below numbers: pre-releases come before releases.
    Word(String),
    Num(u64),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_numerically_with_prereleases_first() {
        let v = |a, b| compare_versions(Some(a), Some(b));
        assert_eq!(v("1.10.0", "1.9.9"), Ordering::Greater);
        assert_eq!(v("v20.1.0", "20.1.0"), Ordering::Equal);
        assert_eq!(v("1.2.0", "1.2.0-beta"), Ordering::Greater);
        assert_eq!(v("1.2", "1.2.1"), Ordering::Less);
        assert_eq!(v("3.12.1", "3.9.18"), Ordering::Greater);
        assert_eq!(compare_versions(None, Some("1")), Ordering::Less);
    }

    #[test]
    fn diagnostics_name_the_tool_reason_and_places() {
        let d = Diagnostic {
            tool: "node".into(),
            ecosystem: "javascript".into(),
            problem: Problem::Missing,
            detail: String::new(),
            searched: vec!["/a".into(), "/b".into()],
        };
        assert_eq!(d.message(), "node was not found. Searched: /a, /b");
    }
}
