//! Inspection profiles: the user's severity for diagnostics (from language
//! servers and the linters they run), and suppressions.
//!
//! Servers decide *what* is a problem; settings decide how loudly it is
//! shown. A rule is named by the diagnostic's `source/code` (for example
//! `clippy/needless_return`), its `code`, or its `source`, tried in that
//! order. `settings.toml`:
//!
//! ```toml
//! [inspections]
//! profile = "strict"          # empty: the base rules only
//!
//! [inspections.rules]         # every profile starts from these
//! "clippy/needless_return" = "off"
//!
//! [inspections.profiles.strict]
//! "rustc/unused_variables" = "error"
//!
//! [[inspections.suppress]]    # a rule off for some files
//! rule = "E501"
//! path = "generated/**"       # glob, relative to the workspace folder
//! ```
//!
//! Levels are `error`, `warning`, `info`, `hint` and `off`.
//!
//! A folder can carry its own rules in `.sorite/inspections.toml` (shared
//! with the repository; P4-016), with the same tables plus rules per
//! project folder:
//!
//! ```toml
//! [rules]
//! "clippy/needless_return" = "warning"
//! [profiles.strict]               # used when the user picks "strict"
//! "rustc/dead_code" = "error"
//! [projects."crates/legacy"]      # files under that folder
//! "clippy/needless_return" = "off"
//! [[suppress]]
//! rule = "E501"
//! path = "generated/**"
//! ```
//!
//! The most specific rule wins: the project folder's, then the folder
//! profile of the active name, the folder's rules, the user's profile,
//! the user's rules, and finally the tool's own severity. Suppressions of
//! the user and the folder both apply.

use std::collections::BTreeMap;
use std::path::Path;

use globset::{Glob, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

use crate::documents::Severity;

/// Rules kept per table and suppressions kept (the rest are ignored).
pub const MAX_RULES: usize = 1024;
pub const MAX_PROFILES: usize = 32;
pub const MAX_SUPPRESSIONS: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
    Info,
    Hint,
    Off,
}

impl Level {
    /// The severity shown, `None` when the rule is off.
    pub fn severity(self) -> Option<Severity> {
        match self {
            Self::Error => Some(Severity::Error),
            Self::Warning => Some(Severity::Warning),
            Self::Info => Some(Severity::Information),
            Self::Hint => Some(Severity::Hint),
            Self::Off => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Warning => "Warning",
            Self::Info => "Info",
            Self::Hint => "Hint",
            Self::Off => "Off",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Suppression {
    pub rule: String,
    /// Glob relative to the workspace folder; empty: every file.
    pub path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct InspectionSettings {
    /// The active profile (empty: none, the base rules only).
    pub profile: String,
    pub rules: BTreeMap<String, Level>,
    pub profiles: BTreeMap<String, BTreeMap<String, Level>>,
    pub suppress: Vec<Suppression>,
}

/// The folder's shared inspection file, relative to the folder.
pub const WORKSPACE_FILE: &str = ".sorite/inspections.toml";
/// Larger folder files are not read.
pub const MAX_WORKSPACE_FILE: u64 = 64 * 1024;
/// Project folders kept from a folder file.
pub const MAX_PROJECTS: usize = 256;

/// A folder's `.sorite/inspections.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WorkspaceInspections {
    pub rules: BTreeMap<String, Level>,
    pub profiles: BTreeMap<String, BTreeMap<String, Level>>,
    pub suppress: Vec<Suppression>,
    /// Rules for files under a project folder (`/`-separated, relative to
    /// the folder).
    pub projects: BTreeMap<String, BTreeMap<String, Level>>,
    /// What the unused-declaration scan treats as used (P4-017).
    pub unused: UnusedSettings,
}

/// `[unused]` in `.sorite/inspections.toml` (P4-017).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct UnusedSettings {
    /// Names called from outside the program (entry points, framework
    /// callbacks): never reported.
    pub entry_points: Vec<String>,
    /// Globs (relative to the folder) of the public API: declarations in
    /// these files are never reported.
    pub public_api: Vec<String>,
}

impl WorkspaceInspections {
    /// Read `root`'s file: `Ok(None)` when there is none, an error (for
    /// the person) when it is too large, a link, or not valid.
    pub fn load(root: &Path) -> Result<Option<Self>, String> {
        let path = root.join(WORKSPACE_FILE);
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        if !meta.is_file() {
            return Err(format!(
                "{} is not a plain file; it is not read",
                path.display()
            ));
        }
        if meta.len() > MAX_WORKSPACE_FILE {
            return Err(format!(
                "{} is larger than {} KiB; it is not read",
                path.display(),
                MAX_WORKSPACE_FILE / 1024
            ));
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        toml::from_str(&text)
            .map(Some)
            .map_err(|e| format!("{}: {}", path.display(), e.message()))
    }
}

/// The rule names a diagnostic answers to, most specific first.
pub fn rule_names(source: Option<&str>, code: Option<&str>) -> Vec<String> {
    let mut names = Vec::with_capacity(3);
    if let (Some(s), Some(c)) = (source, code) {
        names.push(format!("{s}/{c}"));
    }
    if let Some(c) = code {
        names.push(c.to_owned());
    }
    if let Some(s) = source {
        names.push(s.to_owned());
    }
    names
}

/// Settings compiled for lookups (globs built once).
#[derive(Debug, Default)]
pub struct Inspections {
    rules: BTreeMap<String, Level>,
    /// Project folders (`/`-separated, no trailing `/`) and their rules,
    /// deepest first.
    projects: Vec<(String, BTreeMap<String, Level>)>,
    suppress: Vec<(String, Option<GlobSet>)>,
}

fn compile_suppressions<'a>(
    list: impl Iterator<Item = &'a Suppression>,
) -> Vec<(String, Option<GlobSet>)> {
    list.take(MAX_SUPPRESSIONS)
        .filter(|s| !s.rule.is_empty())
        .filter_map(|s| {
            if s.path.is_empty() {
                return Some((s.rule.clone(), None));
            }
            // An invalid glob suppresses nothing.
            let glob = Glob::new(&s.path).ok()?;
            let set = GlobSetBuilder::new().add(glob).build().ok()?;
            Some((s.rule.clone(), Some(set)))
        })
        .collect()
}

impl Inspections {
    pub fn new(settings: &InspectionSettings) -> Self {
        Self::layered(settings, None)
    }

    /// The user's settings with a folder's file on top.
    pub fn layered(settings: &InspectionSettings, folder: Option<&WorkspaceInspections>) -> Self {
        let mut rules: BTreeMap<String, Level> = settings
            .rules
            .iter()
            .take(MAX_RULES)
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        let active = |profiles: &BTreeMap<String, BTreeMap<String, Level>>| {
            if profiles.len() <= MAX_PROFILES {
                profiles.get(&settings.profile).cloned()
            } else {
                None
            }
        };
        if let Some(profile) = active(&settings.profiles) {
            rules.extend(profile.into_iter().take(MAX_RULES));
        }
        let mut projects = Vec::new();
        let mut suppress = compile_suppressions(settings.suppress.iter());
        if let Some(folder) = folder {
            rules.extend(
                folder
                    .rules
                    .iter()
                    .take(MAX_RULES)
                    .map(|(k, v)| (k.clone(), *v)),
            );
            if !settings.profile.is_empty()
                && let Some(profile) = active(&folder.profiles)
            {
                rules.extend(profile.into_iter().take(MAX_RULES));
            }
            projects = folder
                .projects
                .iter()
                .take(MAX_PROJECTS)
                .map(|(dir, r)| {
                    let dir = dir.trim_matches('/').replace('\\', "/");
                    (
                        dir,
                        r.iter()
                            .take(MAX_RULES)
                            .map(|(k, v)| (k.clone(), *v))
                            .collect(),
                    )
                })
                .collect();
            projects.sort_by_key(|(dir, _): &(String, BTreeMap<String, Level>)| {
                std::cmp::Reverse(dir.matches('/').count() + usize::from(!dir.is_empty()))
            });
            let room = MAX_SUPPRESSIONS.saturating_sub(suppress.len());
            suppress.extend(compile_suppressions(folder.suppress.iter().take(room)));
        }
        Self {
            rules,
            projects,
            suppress,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.suppress.is_empty() && self.projects.is_empty()
    }

    /// The level configured for a rule in `relative`, most specific
    /// first; `None`: the tool's own severity.
    pub fn level(
        &self,
        source: Option<&str>,
        code: Option<&str>,
        relative: &Path,
    ) -> Option<Level> {
        let names = rule_names(source, code);
        let rel = relative.to_string_lossy().replace('\\', "/");
        for (dir, rules) in &self.projects {
            let inside = dir.is_empty()
                || rel
                    .strip_prefix(dir.as_str())
                    .is_some_and(|rest| rest.starts_with('/'));
            if inside && let Some(level) = names.iter().find_map(|n| rules.get(n)) {
                return Some(*level);
            }
        }
        names.iter().find_map(|n| self.rules.get(n)).copied()
    }

    /// The severity to show for a diagnostic in `relative` (a path inside
    /// the workspace folder, or the full path outside it); `None` hides it.
    pub fn severity(
        &self,
        server: Severity,
        source: Option<&str>,
        code: Option<&str>,
        relative: &Path,
    ) -> Option<Severity> {
        if self.is_empty() {
            return Some(server);
        }
        let names = rule_names(source, code);
        let suppressed = self.suppress.iter().any(|(rule, paths)| {
            names.iter().any(|n| n == rule) && paths.as_ref().is_none_or(|p| p.is_match(relative))
        });
        if suppressed {
            return None;
        }
        match self.level(source, code, relative) {
            Some(level) => level.severity(),
            None => Some(server),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_profiles_and_suppressions_set_or_hide_severity() {
        let settings: InspectionSettings = toml::from_str(
            r#"
profile = "strict"
[rules]
"clippy/needless_return" = "off"
unused_variables = "hint"
[profiles.strict]
unused_variables = "error"
[[suppress]]
rule = "E501"
path = "generated/**"
[[suppress]]
rule = "bad glob"
path = "[["
"#,
        )
        .unwrap();
        let i = Inspections::new(&settings);
        let at = Path::new("src/main.rs");
        let w = Severity::Warning;
        assert_eq!(
            i.severity(w, Some("clippy"), Some("needless_return"), at),
            None
        );
        assert_eq!(
            i.severity(w, Some("rustc"), Some("unused_variables"), at),
            Some(Severity::Error),
            "the profile wins over the base rules"
        );
        assert_eq!(i.severity(w, Some("rustc"), Some("dead_code"), at), Some(w));
        assert_eq!(
            i.severity(w, Some("ruff"), Some("E501"), Path::new("generated/x.py")),
            None
        );
        assert_eq!(
            i.severity(w, Some("ruff"), Some("E501"), Path::new("src/x.py")),
            Some(w)
        );
        assert_eq!(i.severity(w, None, Some("bad glob"), at), Some(w));
        assert!(Inspections::new(&InspectionSettings::default()).is_empty());
    }

    #[test]
    fn the_most_specific_layer_wins() {
        let user: InspectionSettings = toml::from_str(
            r#"
profile = "strict"
[rules]
a = "hint"
b = "hint"
c = "hint"
d = "hint"
[profiles.strict]
b = "info"
"#,
        )
        .unwrap();
        let folder: WorkspaceInspections = toml::from_str(
            r#"
[rules]
c = "warning"
[profiles.strict]
d = "error"
[profiles.other]
a = "error"
[projects."crates/legacy"]
c = "off"
[projects."crates/legacy/deep"]
c = "error"
[projects."crates"]
a = "warning"
[[suppress]]
rule = "e"
path = "gen/**"
"#,
        )
        .unwrap();
        let i = Inspections::layered(&user, Some(&folder));
        let w = Severity::Warning;
        let at = |p: &str| Path::new(p).to_path_buf();
        let sev = |rule: &str, p: &str| i.severity(w, None, Some(rule), &at(p));
        assert_eq!(
            sev("a", "src/x.rs"),
            Some(Severity::Hint),
            "user rule; other profile unused"
        );
        assert_eq!(
            sev("a", "crates/x/y.rs"),
            Some(Severity::Warning),
            "project folder"
        );
        assert_eq!(
            sev("b", "src/x.rs"),
            Some(Severity::Information),
            "user profile"
        );
        assert_eq!(
            sev("c", "src/x.rs"),
            Some(Severity::Warning),
            "folder rule over user"
        );
        assert_eq!(sev("c", "crates/legacy/z.rs"), None, "project off");
        assert_eq!(
            sev("c", "crates/legacy/deep/z.rs"),
            Some(Severity::Error),
            "deepest project"
        );
        assert_eq!(
            sev("c", "crates/legacyish/z.rs"),
            Some(Severity::Warning),
            "not a prefix match"
        );
        assert_eq!(
            sev("d", "src/x.rs"),
            Some(Severity::Error),
            "folder profile of the active name"
        );
        assert_eq!(sev("e", "gen/a.rs"), None, "folder suppression");
        assert_eq!(sev("f", "src/x.rs"), Some(w), "the tool's severity");
        // Without an active profile the folder profiles do not apply.
        let plain = InspectionSettings::default();
        let i = Inspections::layered(&plain, Some(&folder));
        assert_eq!(i.severity(w, None, Some("d"), &at("x")), Some(w));
    }

    #[test]
    fn folder_files_are_bounded_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(WorkspaceInspections::load(dir.path()), Ok(None));
        std::fs::create_dir_all(dir.path().join(".sorite")).unwrap();
        let path = dir.path().join(WORKSPACE_FILE);
        std::fs::write(&path, "[rules]\nx = \"loud\"\n").unwrap();
        assert!(WorkspaceInspections::load(dir.path()).is_err());
        std::fs::write(&path, "x".repeat(MAX_WORKSPACE_FILE as usize + 1)).unwrap();
        assert!(
            WorkspaceInspections::load(dir.path())
                .unwrap_err()
                .contains("larger")
        );
        std::fs::write(&path, "[rules]\nx = \"off\"\n").unwrap();
        assert_eq!(
            WorkspaceInspections::load(dir.path())
                .unwrap()
                .unwrap()
                .rules
                .get("x"),
            Some(&Level::Off)
        );
    }
}
