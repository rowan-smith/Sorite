//! Dependency Version Lens (`sorite.dependency-version-lens`, P4E-041):
//! what is known of the package a line of a manifest names, at its end. The
//! host reads the project's files and keeps what the person asked the
//! package manager; this only puts it in words.

use ide_contracts::decorations::{
    About, Facts, LineDecoration, LineForm, LineProvider, Requirement, ScanContext, Tone,
};

use crate::git_lens::ago;

#[derive(Debug)]
pub struct VersionLens;

/// Versions of one package that are named before they are counted.
const NAMED: usize = 3;
/// An answer is told its age after this many seconds.
const OLD: i64 = 24 * 60 * 60;

impl LineProvider for VersionLens {
    fn id(&self) -> &'static str {
        "sorite.dependency-version-lens/versions"
    }

    fn reads_requirements(&self) -> bool {
        true
    }

    fn decorate(&self, cx: &ScanContext, facts: &Facts, out: &mut Vec<LineDecoration>) {
        let (chosen, newer, advisories) = (
            cx.bool("chosen", true),
            cx.bool("newer", true),
            cx.bool("advisories", true),
        );
        for r in facts.requirements {
            let mut parts = Vec::new();
            let mut tone = Tone::Hint;
            if advisories && r.advisories > 0 {
                tone = Tone::Warning;
                let y = if r.advisories == 1 { "y" } else { "ies" };
                parts.push(format!("{} advisor{y}, {}", r.advisories, r.severity));
            }
            if chosen {
                parts.extend(r.missing.map(str::to_owned).or_else(|| versions(r)));
            }
            if newer && let Some(text) = newest(r) {
                let age = facts.now.saturating_sub(r.asked);
                let when = (age >= OLD).then(|| format!(" (asked {})", ago(age)));
                parts.push(text + when.as_deref().unwrap_or_default());
            }
            if !parts.is_empty() {
                out.push(LineDecoration {
                    line: r.line,
                    form: LineForm::Note {
                        text: parts.join(" · "),
                        tone,
                        about: Some(About::Requirement(r.at)),
                    },
                });
            }
        }
    }
}

/// The chosen versions, unless the line says just that.
fn versions(r: &Requirement) -> Option<String> {
    let exact = |v: &str| v.trim_start_matches(['=', 'v', ' ']).trim_end().to_owned();
    match r.versions {
        [] => None,
        [one] if r.written.is_some_and(|w| exact(w) == *one) => None,
        some if some.len() <= NAMED => Some(some.join(", ")),
        many => Some(format!("{} versions", many.len())),
    }
}

/// What is newer, as the package manager said it. Nothing compares versions
/// here: each ecosystem orders them in its own way.
fn newest(r: &Requirement) -> Option<String> {
    let used = |v: &str| r.versions.iter().any(|o| o == v);
    let wanted = r.wanted.filter(|v| !used(v));
    let latest = r.latest.filter(|v| !used(v));
    match (wanted, latest) {
        (Some(w), Some(l)) if w != l => Some(format!("{w} fits, {l} is the newest")),
        (Some(v), _) => Some(format!("{v} is available")),
        // The newest that fits is the one in use.
        (None, Some(l)) if r.wanted.is_some() => Some(format!(
            "{l} is the newest, outside {}",
            r.written.unwrap_or("the requirement")
        )),
        (None, Some(l)) => Some(format!("{l} is available")),
        (None, None) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    const NOW: i64 = 1_798_761_600;

    fn note(r: Requirement, settings: &[(&str, bool)]) -> Option<(String, Tone)> {
        let lookup = |key: &str| {
            let found = settings.iter().find(|(k, _)| *k == key);
            found.map(|(_, v)| SettingValue::Bool(*v))
        };
        let cx = ScanContext {
            language: "toml",
            tab_size: 4,
            comments: Default::default(),
            settings: &lookup,
        };
        let facts = Facts {
            requirements: &[r],
            now: NOW,
            ..Facts::default()
        };
        let mut out = Vec::new();
        VersionLens.decorate(&cx, &facts, &mut out);
        assert!(out.len() <= 1);
        out.pop().map(|d| match d.form {
            LineForm::Note { text, tone, about } => {
                assert_eq!((d.line, about), (7, Some(About::Requirement(90))));
                (text, tone)
            }
            other => panic!("{other:?}"),
        })
    }

    fn on(written: &'static str, versions: &'static [String]) -> Requirement<'static> {
        Requirement {
            line: 7,
            at: 90,
            written: Some(written),
            versions,
            missing: None,
            wanted: None,
            latest: None,
            asked: NOW - 60,
            advisories: 0,
            severity: "unknown",
        }
    }

    fn list(versions: &[&str]) -> &'static [String] {
        let owned: Vec<String> = versions.iter().map(|v| (*v).to_owned()).collect();
        owned.leak()
    }

    #[test]
    fn a_note_says_what_the_line_does_not() {
        let said = |r| note(r, &[]).map(|n| n.0);
        assert_eq!(said(on("1", list(&["1.0.203"]))).unwrap(), "1.0.203");
        assert_eq!(said(on("=1.0.203", list(&["1.0.203"]))), None);
        assert_eq!(said(on("1.0.203", list(&["1.0.203"]))), None);
        assert_eq!(said(on("1", list(&[]))), None);
        let two = on(">=1", list(&["1.0", "2.0"]));
        assert_eq!(said(two).unwrap(), "1.0, 2.0");
        let many = on(">=1", list(&["1", "2", "3", "4"]));
        assert_eq!(said(many).unwrap(), "4 versions");
        let gone = Requirement {
            missing: Some("not in the lockfile"),
            ..on("1", list(&[]))
        };
        assert_eq!(said(gone).unwrap(), "not in the lockfile");
    }

    #[test]
    fn newer_versions_are_told_apart_by_the_requirement_and_by_age() {
        let base = on("1", list(&["1.2"]));
        let said = |wanted, latest, asked| {
            let r = Requirement {
                wanted,
                latest,
                asked,
                ..base
            };
            note(r, &[("chosen", false)]).map(|n| n.0)
        };
        let now = NOW - 60;
        let text = |t: &str| Some(t.to_owned());
        assert_eq!(
            said(Some("1.3"), Some("1.3"), now),
            text("1.3 is available")
        );
        assert_eq!(
            said(Some("1.3"), Some("2.0"), now),
            text("1.3 fits, 2.0 is the newest")
        );
        assert_eq!(
            said(Some("1.2"), Some("2.0"), now),
            text("2.0 is the newest, outside 1")
        );
        assert_eq!(said(None, Some("2.0"), now), text("2.0 is available"));
        assert_eq!(said(Some("1.2"), Some("1.2"), now), None);
        assert_eq!(
            said(None, Some("2.0"), NOW - 3 * OLD),
            text("2.0 is available (asked 3 days ago)")
        );
    }

    #[test]
    fn advisories_come_first_and_each_part_can_be_off() {
        let r = Requirement {
            advisories: 2,
            severity: "high",
            latest: Some("2.0"),
            ..on("1", list(&["1.2"]))
        };
        let all = note(r, &[]).unwrap();
        assert_eq!(all.0, "2 advisories, high · 1.2 · 2.0 is available");
        assert_eq!(all.1, Tone::Warning);
        let quiet = note(r, &[("advisories", false), ("newer", false)]).unwrap();
        assert_eq!(quiet, ("1.2".to_owned(), Tone::Hint));
        let off = [("advisories", false), ("newer", false), ("chosen", false)];
        assert_eq!(note(r, &off), None);
    }
}
