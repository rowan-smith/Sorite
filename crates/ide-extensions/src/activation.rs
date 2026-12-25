//! Activation events (manifest format 4, PF-013).
//!
//! A Tier 0 extension runs no code, so activating it means registering its
//! behaviour (decorations and capability bindings) into the host's
//! registries. What lets an event fire (its languages, commands and
//! settings) is listed as soon as the extension is resolved.
//!
//! Formats 1 to 3 are upgraded with `onStartup`, which is how they behaved
//! before. A format 4 manifest activates only on the events it declares,
//! plus one implicit event per contributed language (`onLanguage`) and
//! command (`onCommand`), so nothing starts at start-up unless the
//! manifest says `onStartup`.

/// Upper bound on declared activation events.
pub const MAX_ACTIVATION_EVENTS: usize = 32;
/// Path segments an `onWorkspaceContains` path may have.
pub const MAX_CONTAINS_DEPTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ActivationEvent {
    /// Start-up finished (declarative extensions only).
    Startup,
    /// A document of this language was opened.
    Language(String),
    /// One of the extension's own commands was invoked (local id).
    Command(String),
    /// A view became visible (qualified view id).
    View(String),
    /// A workspace root contains this relative path. The last segment may
    /// use `*` (matched against one folder's names, bounded).
    WorkspaceContains(String),
    /// Project discovery reported a project of this kind (its language
    /// id, EM-007).
    Project(String),
    /// A service of this kind answered for the first time (ADR 0067): the
    /// kind's full id (`publisher.extension/name`), or its name alone for
    /// that name from any extension.
    ServiceKind(String),
}

impl ActivationEvent {
    /// Parse `onLanguage:go` and friends. `own` is the declaring
    /// extension's id: `onCommand` may name its commands as `local` or
    /// `own/local`, never another extension's.
    pub fn parse(text: &str, own: &str) -> Result<Self, String> {
        if text == "onStartup" {
            return Ok(Self::Startup);
        }
        let (kind, value) = text
            .split_once(':')
            .ok_or_else(|| format!("unknown activation event `{text}`"))?;
        let local = |s: &str| {
            !s.is_empty()
                && s.len() <= 64
                && s.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c))
        };
        match kind {
            "onLanguage" if local(value) => Ok(Self::Language(value.to_owned())),
            "onProject" if local(value) => Ok(Self::Project(value.to_owned())),
            "onServiceKind" if local(value) || ide_contracts::QualifiedId::parse(value).is_ok() => {
                Ok(Self::ServiceKind(value.to_owned()))
            }
            "onCommand" => {
                let name = match value.split_once('/') {
                    Some((owner, name)) if owner == own => name,
                    Some(_) => {
                        return Err(format!(
                            "`{text}`: an extension activates on its own commands only"
                        ));
                    }
                    None => value,
                };
                if local(name) {
                    Ok(Self::Command(name.to_owned()))
                } else {
                    Err(format!("`{text}`: invalid command id"))
                }
            }
            "onView"
                if value.split_once('/').is_some_and(|(owner, name)| {
                    ide_contracts::ExtensionId::parse(owner).is_ok() && local(name)
                }) =>
            {
                Ok(Self::View(value.to_owned()))
            }
            "onWorkspaceContains" => {
                let segments: Vec<&str> = value.split('/').collect();
                let ok = !value.is_empty()
                    && value.len() <= 256
                    && segments.len() <= MAX_CONTAINS_DEPTH
                    && segments.iter().all(|s| {
                        !s.is_empty() && *s != "." && *s != ".." && !s.contains(['\\', ':'])
                    })
                    && segments[..segments.len() - 1]
                        .iter()
                        .all(|s| !s.contains(['*', '?', '[']))
                    && !segments[segments.len() - 1].contains(['?', '[']);
                if ok {
                    Ok(Self::WorkspaceContains(value.to_owned()))
                } else {
                    Err(format!(
                        "`{text}`: use a relative path of at most {MAX_CONTAINS_DEPTH} segments; only the last may use `*`"
                    ))
                }
            }
            "onLanguage" | "onView" | "onProject" | "onServiceKind" => {
                Err(format!("`{text}`: invalid id"))
            }
            _ => Err(format!("unknown activation event `{text}`")),
        }
    }

    pub fn name(&self) -> String {
        match self {
            Self::Startup => "onStartup".into(),
            Self::Language(id) => format!("onLanguage:{id}"),
            Self::Command(id) => format!("onCommand:{id}"),
            Self::View(id) => format!("onView:{id}"),
            Self::WorkspaceContains(path) => format!("onWorkspaceContains:{path}"),
            Self::Project(kind) => format!("onProject:{kind}"),
            Self::ServiceKind(kind) => format!("onServiceKind:{kind}"),
        }
    }
}

/// Whether a file name matches the last segment of an
/// `onWorkspaceContains` path (`*` matches any run of characters).
pub fn name_matches(pattern: &str, name: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == name;
    }
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !name.starts_with(first) || name.len() < first.len() + last.len() || !name.ends_with(last) {
        return false;
    }
    let mut rest = &name[first.len()..name.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_parse_and_print() {
        for text in [
            "onStartup",
            "onLanguage:go",
            "onCommand:test-package",
            "onView:example.go/packages",
            "onWorkspaceContains:go.mod",
            "onWorkspaceContains:cmd/*.go",
        ] {
            assert_eq!(
                ActivationEvent::parse(text, "example.go").unwrap().name(),
                text
            );
        }
        assert_eq!(
            ActivationEvent::parse("onCommand:example.go/run", "example.go"),
            Ok(ActivationEvent::Command("run".into()))
        );
        for bad in [
            "onStartupFinished",
            "onLanguage:",
            "onLanguage:Go",
            "onCommand:other.ext/run",
            "onView:packages",
            "onWorkspaceContains:../x",
            "onWorkspaceContains:/etc/passwd",
            "onWorkspaceContains:a/b/c/d/e",
            "onWorkspaceContains:*/go.mod",
            "onWorkspaceContains:",
            "onTimer:5",
        ] {
            assert!(ActivationEvent::parse(bad, "example.go").is_err(), "{bad}");
        }
    }

    #[test]
    fn names_match_simple_globs() {
        assert!(name_matches("go.mod", "go.mod"));
        assert!(!name_matches("go.mod", "go.sum"));
        assert!(name_matches("*.csproj", "App.csproj"));
        assert!(!name_matches("*.csproj", "csproj"));
        assert!(name_matches("a*b*c", "aXXbYYc"));
        assert!(!name_matches("a*b*c", "acb"));
        assert!(name_matches("*", "anything"));
    }
}
