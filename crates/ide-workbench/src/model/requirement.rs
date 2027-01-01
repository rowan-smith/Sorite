//! What is known of the package at a line of a manifest (P4E-041): what the
//! popup of Dependency Version Lens says and offers.

use ide_core::Ide;
use ide_core::dependencies::Facts;
use ide_core::documents::DocumentId;
use ide_core::languages::packages::PackageRequest;
use ide_core::requirements::KnownRequirement;

use super::vcs_history::format_time;

/// The extension that shows it.
pub const EXTENSION: &str = "sorite.dependency-version-lens";

/// An advisory as it is shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdvisoryLine {
    pub id: String,
    pub url: Option<String>,
    /// Severity, title and the version that fixes it.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub project: String,
    pub name: String,
    pub at: usize,
    /// Sentences, in this order: the version, newer ones, the audit.
    pub facts: Vec<String>,
    pub advisories: Vec<AdvisoryLine>,
    /// A lockfile entry can be shown.
    pub locked: bool,
    /// The version offered, and the change that moves to it.
    pub update: Option<(String, PackageRequest)>,
    /// Whether the package manager can be asked about it.
    pub askable: bool,
}

/// What is known at 0-based `line` of `doc`, at `now` (seconds since the
/// Unix epoch).
pub fn requirement(ide: &Ide, doc: DocumentId, line: usize, now: i64) -> Option<Shown> {
    let known = ide.requirements_on(doc, line..line + 1);
    Some(shown(known.into_iter().next()?, now))
}

fn shown(k: KnownRequirement, now: i64) -> Shown {
    let ago = |t: i64| format_time(t, now);
    let mut facts = Vec::new();
    let in_use = k.versions.join(", ");
    facts.push(match (&k.missing, k.facts) {
        (Some(why), _) => format!("No package was found for it: {why}."),
        _ if k.versions.is_empty() => "No lockfile says which version is used.".to_owned(),
        (_, Facts::Resolved) => format!("In use: {in_use}, as the package manager resolved it."),
        (_, Facts::Locked) => format!("In use: {in_use}, from the lockfile."),
        (_, Facts::Declared) => format!("Written: {in_use}. No lockfile says which is used."),
    });
    let used = |v: &String| k.versions.contains(v);
    let newer = k.newer.as_ref();
    let wanted = newer.and_then(|n| n.wanted.clone()).filter(|v| !used(v));
    let latest = newer.and_then(|n| n.latest.clone()).filter(|v| !used(v));
    if k.registry {
        facts.push(match (k.asked, &wanted, &latest) {
            (None, ..) => "Newer versions have not been asked for.".to_owned(),
            (Some(t), Some(w), Some(l)) if w != l => {
                format!(
                    "{w} fits the requirement, {l} is the newest. Asked {}.",
                    ago(t)
                )
            }
            (Some(t), None, Some(l)) if newer.is_some_and(|n| n.wanted.is_some()) => {
                format!(
                    "{l} is the newest, outside the requirement. Asked {}.",
                    ago(t)
                )
            }
            (Some(t), Some(v), _) | (Some(t), None, Some(v)) => {
                format!("{v} is available. Asked {}.", ago(t))
            }
            (Some(t), None, None) => format!("No newer version was named {}.", ago(t)),
        });
        facts.push(match k.audited {
            None => "Advisories have not been asked for.".to_owned(),
            Some((t, _)) if !k.advisories.is_empty() => {
                format!("The last audit ({}) named:", ago(t))
            }
            Some((t, true)) => format!("The last audit ({}) named no advisory.", ago(t)),
            Some((t, false)) => format!(
                "The last audit ({}) named no advisory, but it did not check every package.",
                ago(t)
            ),
        });
    }
    let advisories = k.advisories.iter().map(|a| {
        let fixed = a.fixed.as_ref().map(|v| format!(", fixed in {v}"));
        AdvisoryLine {
            id: a.id.clone(),
            url: a.url.clone().filter(|u| u.starts_with("https://")),
            text: format!(
                "{}: {}{}",
                a.severity.label(),
                a.title,
                fixed.unwrap_or_default()
            ),
        }
    });
    let update = wanted.clone().or(latest.clone()).map(|to| {
        // The newest that fits is what an update without a version finds.
        let version = wanted.is_none().then(|| to.clone());
        let name = k.managed.clone();
        (to, PackageRequest::Update { name, version })
    });
    Shown {
        advisories: advisories.collect(),
        at: k.at,
        locked: !k.versions.is_empty() && k.facts != Facts::Declared,
        askable: k.registry,
        project: k.project,
        name: k.name,
        facts,
        update,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::languages::packages::{Advisory, Severity};
    use ide_core::requirements::Newer;

    const NOW: i64 = 1_798_761_600;

    fn known() -> KnownRequirement {
        KnownRequirement {
            project: "p".into(),
            name: "slf4j-api".into(),
            managed: "org.slf4j:slf4j-api".into(),
            line: 3,
            at: 40,
            written: Some("2".into()),
            versions: vec!["2.0.9".into()],
            facts: Facts::Locked,
            missing: None,
            registry: true,
            asked: None,
            newer: None,
            audited: None,
            advisories: Vec::new(),
        }
    }

    #[test]
    fn what_was_not_asked_is_not_said_to_be_fine() {
        let s = shown(known(), NOW);
        assert_eq!(
            s.facts,
            [
                "In use: 2.0.9, from the lockfile.",
                "Newer versions have not been asked for.",
                "Advisories have not been asked for.",
            ]
        );
        assert!(s.update.is_none() && s.locked && s.askable);
        let some = KnownRequirement {
            asked: Some(NOW - 7200),
            audited: Some((NOW - 7200, false)),
            ..known()
        };
        let s = shown(some, NOW);
        assert_eq!(s.facts[1], "No newer version was named 2 h ago.");
        assert!(s.facts[2].ends_with("but it did not check every package."));
        // A folder or repository has no registry to ask.
        let path = KnownRequirement {
            registry: false,
            ..known()
        };
        let s = shown(path, NOW);
        assert_eq!((s.facts.len(), s.askable), (1, false));
    }

    #[test]
    fn an_update_goes_by_the_managers_name_and_the_requirement() {
        let with = |wanted: Option<&str>, latest: &str| {
            let newer = Newer {
                wanted: wanted.map(str::to_owned),
                latest: Some(latest.to_owned()),
            };
            let k = KnownRequirement {
                asked: Some(NOW),
                newer: Some(newer),
                ..known()
            };
            shown(k, NOW).update.unwrap()
        };
        let to = |version: Option<&str>| PackageRequest::Update {
            name: "org.slf4j:slf4j-api".into(),
            version: version.map(str::to_owned),
        };
        assert_eq!(with(Some("2.0.17"), "3.0"), ("2.0.17".into(), to(None)));
        assert_eq!(with(Some("2.0.9"), "3.0"), ("3.0".into(), to(Some("3.0"))));
        assert_eq!(with(None, "3.0"), ("3.0".into(), to(Some("3.0"))));
    }

    #[test]
    fn advisories_are_named_with_what_fixes_them() {
        let k = KnownRequirement {
            audited: Some((NOW, true)),
            advisories: vec![Advisory {
                package: "x".into(),
                version: None,
                id: "GHSA-1".into(),
                severity: Severity::High,
                title: "reads too much".into(),
                affected: None,
                fixed: Some("2.1".into()),
                url: Some("javascript:alert(1)".into()),
            }],
            ..known()
        };
        let s = shown(k, NOW);
        assert_eq!(s.advisories[0].text, "high: reads too much, fixed in 2.1");
        assert_eq!(s.advisories[0].url, None, "only web addresses are links");
    }
}
