//! What the dialogs of the Gitignore Generator (P4E-029) say.

use ide_core::ignore_files::templates::{Addition, Decided};
use ide_core::ignore_files::{Effect, Verdict};

use super::vcs::explain_ignore;

/// Names said before the rest is a number.
const SAID: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Warning,
}

fn some(names: &[String], count: usize) -> String {
    let said = names[..names.len().min(SAID)].join(", ");
    match count.saturating_sub(SAID) {
        0 => said,
        more => format!("{said} and {more} more"),
    }
}

fn many(count: usize, one: &str, more: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { more })
}

/// What the chosen templates add to the file `label`, and leave out.
pub fn adds(addition: &Addition, label: &str, exists: bool) -> Vec<(Tone, String)> {
    let rules = many(addition.added, "rule", "rules");
    let first = match (addition.added, exists) {
        (0, _) if addition.present.is_empty() && addition.opposed.is_empty() => {
            "Choose what the project uses.".to_owned()
        }
        (0, _) => format!("Nothing to add to {label}."),
        (_, true) => format!("Adds {rules} at the end of {label}."),
        (_, false) => format!("Creates {label} with {rules}."),
    };
    let at = |d: &Decided| format!("{} (line {})", d.rule, d.line);
    let mut out = vec![(Tone::Plain, first)];
    if !addition.present.is_empty() {
        let all: Vec<_> = addition.present.iter().map(at).collect();
        let text = format!("There already: {}.", some(&all, all.len()));
        out.push((Tone::Plain, text));
    }
    if !addition.opposed.is_empty() {
        let all: Vec<_> = addition.opposed.iter().map(at).collect();
        let text = format!(
            "Left out, because your file says the opposite: {}.",
            some(&all, all.len())
        );
        out.push((Tone::Warning, text));
    }
    out
}

/// What they would do to the files. `coming`: that is being worked out.
pub fn effect(effect: Option<&Effect>, coming: bool) -> Vec<(Tone, String)> {
    let Some(effect) = effect else {
        let text = if coming {
            "Looking at your files…"
        } else {
            "This folder is in no repository that Sorite knows, so it cannot say which files the rules hide."
        };
        return vec![(Tone::Plain, text.to_owned())];
    };
    let mut out = Vec::new();
    if effect.hidden_count > 0 {
        let files = many(effect.hidden_count, "file", "files");
        let text = format!(
            "Hides {files} that Git shows now: {}.",
            some(&effect.hidden, effect.hidden_count)
        );
        out.push((Tone::Warning, text));
    } else {
        let text = "Hides none of the files that Sorite lists now.";
        out.push((Tone::Plain, text.to_owned()));
    }
    if effect.tracked_count > 0 {
        let (files, stay) = if effect.tracked_count == 1 {
            ("1 file is".to_owned(), "stays")
        } else {
            (format!("{} files are", effect.tracked_count), "stay")
        };
        let text = format!(
            "{files} matched but already in the repository, and {stay} there: {}.",
            some(&effect.tracked, effect.tracked_count)
        );
        out.push((Tone::Plain, text));
    }
    out
}

/// Whether a tested path is hidden, in a word, and why. `shown` writes a
/// path as the person knows it.
pub fn verdict(v: &Verdict, shown: impl Fn(&std::path::Path) -> String) -> (&'static str, String) {
    let Some(status) = &v.status else {
        let text = format!("{} is in no repository that Sorite knows.", v.path);
        return ("Unknown", text);
    };
    let source = v.why.as_ref().map(|w| shown(&w.source));
    let via = v.why.as_ref().and_then(|w| w.via_parent.as_deref());
    let mut text = explain_ignore(
        &v.path,
        v.why.as_ref(),
        status.tracked,
        &source.unwrap_or_default(),
        via.map(shown).as_deref(),
    );
    if v.missing {
        text.push_str(" Nothing is there now.");
    }
    let word = match (status.tracked, status.ignored_by_rule) {
        (true, _) => "Tracked",
        (false, true) => "Ignored",
        (false, false) => "Not ignored",
    };
    (word, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_added_and_left_out_is_said() {
        let mut a = Addition::default();
        assert_eq!(
            adds(&a, ".gitignore", true)[0].1,
            "Choose what the project uses."
        );
        a.added = 1;
        assert_eq!(
            adds(&a, ".gitignore", false)[0].1,
            "Creates .gitignore with 1 rule."
        );
        a.added = 3;
        a.present = vec![Decided {
            rule: "target/",
            line: 4,
        }];
        a.opposed = vec![Decided {
            rule: "*.log",
            line: 9,
        }];
        let said = adds(&a, "web/.gitignore", true);
        assert_eq!(said[0].1, "Adds 3 rules at the end of web/.gitignore.");
        assert_eq!(said[1].1, "There already: target/ (line 4).");
        assert_eq!(
            said[2],
            (
                Tone::Warning,
                "Left out, because your file says the opposite: *.log (line 9).".to_owned()
            )
        );
    }

    #[test]
    fn what_is_hidden_is_named_and_counted() {
        assert!(effect(None, true)[0].1.starts_with("Looking"));
        assert!(effect(None, false)[0].1.contains("no repository"));
        let named = |n: usize| (0..n).map(|i| format!("f{i}")).collect::<Vec<_>>();
        let e = Effect {
            hidden: named(100),
            hidden_count: 250,
            tracked: named(1),
            tracked_count: 1,
            files: 300,
        };
        let said = effect(Some(&e), false);
        assert_eq!(
            said[0],
            (
                Tone::Warning,
                "Hides 250 files that Git shows now: f0, f1, f2, f3, f4 and 245 more.".to_owned()
            )
        );
        assert_eq!(
            said[1].1,
            "1 file is matched but already in the repository, and stays there: f0."
        );
        assert_eq!(effect(Some(&Effect::default()), false).len(), 1);
    }
}
