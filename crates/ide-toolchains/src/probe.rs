//! Discovery probes: data an ecosystem contributes (usually a TOML file
//! compiled into its crate) saying where its tools live. This crate reads
//! them and knows no ecosystem itself.
//!
//! ```toml
//! format = 1
//! ecosystem = "python"
//! languages = ["python"]
//! watch = [".python-version"]
//!
//! [[tool]]
//! id = "python"
//! kind = "runtime"
//! executables = ["python3", "python"]
//!
//! [[tool.location]]
//! origin = { version-manager = "pyenv" }
//! roots = ["$PYENV_ROOT/versions/*", "~/.pyenv/versions/*"]
//! bin = "bin"
//!
//! [[tool.version]]
//! from = "path"
//! pattern = "versions/([0-9][^/]*)$"
//! ```

use regex::Regex;
use serde::Deserialize;

use crate::components::{ComponentProbe, MAX_PROBES};
use crate::model::{Origin, Os, ToolKind};

/// Probe format this build reads.
pub const FORMAT: u32 = 1;
/// Tools one probe set may describe.
pub const MAX_TOOLS: usize = 64;
/// Locations one tool may list.
pub const MAX_LOCATIONS: usize = 64;

/// The probes of one ecosystem.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeSet {
    pub format: u32,
    pub ecosystem: String,
    /// Language ids whose projects activate this ecosystem.
    #[serde(default)]
    pub languages: Vec<String>,
    /// File names whose changes call for rediscovery (version files).
    #[serde(default)]
    pub watch: Vec<String>,
    #[serde(rename = "tool", default)]
    pub tools: Vec<ToolProbe>,
}

/// Where to find one tool.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolProbe {
    pub id: String,
    pub kind: ToolKind,
    /// Executable names without suffix (`.exe`, `.cmd` and `.bat` are
    /// tried on Windows).
    pub executables: Vec<String>,
    /// Also accept `<name>-<major>` (Debian's `clangd-18`), newest first.
    #[serde(default)]
    pub versioned_names: bool,
    /// Search `PATH` too (lowest precedence).
    #[serde(default = "yes")]
    pub path: bool,
    #[serde(rename = "location", default)]
    pub locations: Vec<Location>,
    #[serde(rename = "version", default)]
    pub versions: Vec<VersionRule>,
    /// Variables an IDE-side service gets when this tool serves it
    /// (`DOTNET_ROOT = "{bin}"`): `{root}` is the installation folder,
    /// `{bin}` the executable's folder. Never given to projects.
    #[serde(default)]
    pub environment: std::collections::BTreeMap<String, String>,
    /// The tool that runs this one (`dotnet` for an SDK or runtime
    /// folder). An installation is only used through its own host, so one
    /// whose host is not the host that would run is never picked.
    #[serde(default)]
    pub host: Option<String>,
    /// Arguments that make the host print the version it would use in a
    /// project folder (`dotnet --version` follows `global.json`). The
    /// host's answer is the authority over the static resolution.
    #[serde(default)]
    pub effective_version: Vec<String>,
    /// What an installation may have or lack beyond the executable.
    #[serde(rename = "component", default)]
    pub components: Vec<ComponentProbe>,
}

fn yes() -> bool {
    true
}

/// A family of installation folders.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Location {
    pub origin: Origin,
    /// Installation folders. `~` is the home folder, `$NAME` an
    /// environment variable (a root with an unset variable is skipped),
    /// and `*` in a path component matches folder names.
    #[serde(default)]
    pub roots: Vec<String>,
    /// Instead of `roots`: ask the operating system.
    #[serde(default)]
    pub locator: Option<Locator>,
    /// The executables' folder, relative to a root (`.` for the root;
    /// `..` and `*` components allowed).
    #[serde(default = "default_bin")]
    pub bin: String,
    /// Only on these systems (empty: all).
    #[serde(default)]
    pub os: Vec<Os>,
    /// Executables here are launchers (rustup proxies, shims).
    #[serde(default)]
    pub shim: bool,
}

fn default_bin() -> String {
    "bin".into()
}

/// Vendor locators. Each runs only fixed system programs or reads the
/// registry; nothing from a workspace.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub enum Locator {
    /// Run a program at an absolute path (after `$NAME` expansion) with
    /// fixed arguments; each non-empty output line is a root.
    Command { program: String, args: Vec<String> },
    /// Windows registry: under `key` (one `*` component allowed), the
    /// value `value` (empty: the default value) is a root.
    Registry { key: String, value: String },
}

/// How to read a version, tried in order.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionRule {
    pub from: VersionFrom,
    /// For `file`: relative to the root.
    #[serde(default)]
    pub file: Option<String>,
    /// For `command`: the arguments.
    #[serde(default)]
    pub args: Vec<String>,
    /// For `command`: run this program from the folder of the tool's
    /// resolved (link-free) executable instead of the tool itself, for
    /// tools that print no version (lldb-dap: `lldb --version`).
    #[serde(default)]
    pub program: Option<String>,
    /// Regular expression; the first group is the version.
    pub pattern: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VersionFrom {
    File,
    /// The root's path, then the executable's, with `/` separators.
    Path,
    Command,
}

/// A probe set that was read and checked.
#[derive(Debug, Clone)]
pub struct Probes {
    pub set: ProbeSet,
    /// Compiled `pattern`s, per tool, per rule.
    pub(crate) patterns: Vec<Vec<Regex>>,
}

impl Probes {
    /// The variables a service gets from `tool` ([`ToolProbe::environment`]).
    pub fn service_variables(&self, tool: &str) -> Option<Vec<(String, String)>> {
        let t = self.set.tools.iter().find(|t| t.id == tool)?;
        Some(
            t.environment
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        )
    }

    /// Parse and check a probe set.
    pub fn parse(text: &str) -> Result<Self, String> {
        let set: ProbeSet = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        Self::check(set)
    }

    pub fn check(set: ProbeSet) -> Result<Self, String> {
        if set.format != FORMAT {
            return Err(format!("probe format {} is not {FORMAT}", set.format));
        }
        if set.ecosystem.is_empty() || set.tools.len() > MAX_TOOLS {
            return Err("an ecosystem name and at most 64 tools are needed".into());
        }
        let mut patterns = Vec::new();
        for tool in &set.tools {
            if tool.id.is_empty() || tool.executables.is_empty() {
                return Err(format!("tool `{}` needs an id and executables", tool.id));
            }
            if tool
                .executables
                .iter()
                .any(|e| e.is_empty() || e.contains(['/', '\\']))
            {
                return Err(format!("tool `{}`: executables are plain names", tool.id));
            }
            if tool.locations.len() > MAX_LOCATIONS {
                return Err(format!("tool `{}` has too many locations", tool.id));
            }
            for location in &tool.locations {
                if matches!(location.origin, Origin::Override(_) | Origin::Path) {
                    return Err(format!(
                        "tool `{}`: probes cannot claim override or PATH origins",
                        tool.id
                    ));
                }
                if location.roots.is_empty() == location.locator.is_none() {
                    return Err(format!(
                        "tool `{}`: a location has either roots or a locator",
                        tool.id
                    ));
                }
            }
            if tool.environment.len() > 16
                || tool.environment.keys().any(|k| {
                    k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                })
            {
                return Err(format!(
                    "tool `{}`: at most 16 environment variables with plain names",
                    tool.id
                ));
            }
            if tool.components.len() > MAX_PROBES {
                return Err(format!("tool `{}` has too many components", tool.id));
            }
            for component in &tool.components {
                component
                    .check()
                    .map_err(|e| format!("tool `{}`: {e}", tool.id))?;
            }
            let mut compiled = Vec::new();
            for rule in &tool.versions {
                if (rule.from == VersionFrom::File) != rule.file.is_some() {
                    return Err(format!("tool `{}`: only `file` rules name a file", tool.id));
                }
                let re =
                    Regex::new(&rule.pattern).map_err(|e| format!("tool `{}`: {e}", tool.id))?;
                if re.captures_len() < 2 {
                    return Err(format!(
                        "tool `{}`: a version pattern needs a group",
                        tool.id
                    ));
                }
                compiled.push(re);
            }
            patterns.push(compiled);
        }
        Ok(Self { set, patterns })
    }

    pub fn ecosystem(&self) -> &str {
        &self.set.ecosystem
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
format = 1
ecosystem = "python"
languages = ["python"]
watch = [".python-version"]

[[tool]]
id = "python"
kind = "runtime"
executables = ["python3", "python"]

[[tool.location]]
origin = { version-manager = "pyenv" }
roots = ["$PYENV_ROOT/versions/*", "~/.pyenv/versions/*"]

[[tool.location]]
origin = { vendor = "registry" }
locator = { registry = { key = 'HKCU\Software\Python\PythonCore\*\InstallPath', value = "" } }
bin = "."
os = ["windows"]

[[tool.version]]
from = "path"
pattern = "versions/([0-9][^/]*)$"
"#;

    #[test]
    fn probe_sets_are_data_and_are_checked() {
        let probes = Probes::parse(SAMPLE).unwrap();
        assert_eq!(probes.ecosystem(), "python");
        let tool = &probes.set.tools[0];
        assert_eq!(
            tool.locations[0].origin,
            Origin::VersionManager("pyenv".into())
        );
        assert_eq!(tool.locations[0].bin, "bin");
        assert!(tool.path);
        assert!(matches!(
            tool.locations[1].locator,
            Some(Locator::Registry { .. })
        ));

        let bad = |from: &str, to: &str| Probes::parse(&SAMPLE.replace(from, to)).unwrap_err();
        assert!(bad("format = 1", "format = 2").contains("format"));
        assert!(bad("{ version-manager = \"pyenv\" }", "\"path\"").contains("origins"));
        assert!(bad("\"python3\"", "\"bin/python3\"").contains("plain names"));
        assert!(bad("versions/([0-9][^/]*)$", "versions/[0-9]+").contains("group"));
        assert!(bad("kind = \"runtime\"", "kind = \"oven\"").contains("unknown variant"));
    }
}
