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
    suppress: Vec<(String, Option<GlobSet>)>,
}

impl Inspections {
    pub fn new(settings: &InspectionSettings) -> Self {
        let mut rules: BTreeMap<String, Level> = settings
            .rules
            .iter()
            .take(MAX_RULES)
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        if settings.profiles.len() <= MAX_PROFILES
            && let Some(profile) = settings.profiles.get(&settings.profile)
        {
            rules.extend(profile.iter().take(MAX_RULES).map(|(k, v)| (k.clone(), *v)));
        }
        let suppress = settings
            .suppress
            .iter()
            .take(MAX_SUPPRESSIONS)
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
            .collect();
        Self { rules, suppress }
    }

    pub fn is_empty(&self) -> bool {
        self.rules.is_empty() && self.suppress.is_empty()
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
        match names.iter().find_map(|n| self.rules.get(n)) {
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
}
