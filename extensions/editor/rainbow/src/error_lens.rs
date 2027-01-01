//! Error Lens (`sorite.error-lens`, P4E-048): the problems of a line shown
//! at its end. It shows what the language servers and analysers reported
//! and finds nothing itself.

use ide_contracts::decorations::{
    About, Facts, LineDecoration, LineForm, LineProvider, Problem, ScanContext, Tone,
};

#[derive(Debug)]
pub struct ErrorLens;

/// Characters of a message when the setting says nothing.
const LENGTH: i64 = 120;

impl LineProvider for ErrorLens {
    fn id(&self) -> &'static str {
        "sorite.error-lens/problems"
    }

    fn decorate(&self, cx: &ScanContext, facts: &Facts, out: &mut Vec<LineDecoration>) {
        let least = match cx.text("severity").as_deref() {
            Some("error") => Tone::Error,
            Some("information") => Tone::Information,
            Some("hint") => Tone::Hint,
            _ => Tone::Warning,
        };
        let show = cx.text("messages");
        let (all, caret_only) = (
            show.as_deref().is_none_or(|s| s == "all"),
            show.as_deref() == Some("caret"),
        );
        let (tint, mark) = (cx.bool("tint", true), cx.bool("marks", false));
        let named = cx.bool("source", true);
        let length = cx.integer("length", LENGTH).clamp(20, 400);
        let length = usize::try_from(length).unwrap_or(120);
        let mut shown: Vec<&Problem> = facts.problems.iter().filter(|p| p.tone <= least).collect();
        // The worst of a line first, then the order of their places.
        shown.sort_by_key(|p| (p.line, p.tone));
        for line in shown.chunk_by(|a, b| a.line == b.line) {
            let first = line[0];
            let mut push = |form| {
                out.push(LineDecoration {
                    line: first.line,
                    form,
                });
            };
            if tint {
                push(LineForm::Tint(first.tone));
            }
            if mark {
                push(LineForm::Mark(first.tone));
            }
            if all || (caret_only && facts.caret_line == Some(first.line)) {
                push(LineForm::Note {
                    text: note(line, named, length),
                    tone: first.tone,
                    about: Some(About::Problem(first.at)),
                });
            }
        }
    }
}

/// The first problem in words, and how many others the line has.
fn note(line: &[&Problem], named: bool, length: usize) -> String {
    let first = line[0];
    // Two analysers may report the same: counted once.
    let mut said: Vec<&str> = line.iter().map(|p| p.message.trim()).collect();
    said.sort_unstable();
    said.dedup();
    let mut text = one_line(first.message, length);
    if named {
        let by: Vec<&str> = [first.source, first.code].into_iter().flatten().collect();
        if !by.is_empty() {
            text.push_str(&format!(" ({})", one_line(&by.join(" "), 60)));
        }
    }
    if said.len() > 1 {
        text.push_str(&format!("  +{} more", said.len() - 1));
    }
    text
}

/// The first line with something in it, cut to `length` characters.
fn one_line(text: &str, length: usize) -> String {
    let line = text.lines().map(str::trim).find(|l| !l.is_empty());
    let line = line.unwrap_or_default();
    if line.chars().count() <= length {
        return line.to_owned();
    }
    let cut: String = line.chars().take(length - 1).collect();
    format!("{}…", cut.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    fn problem(line: usize, tone: Tone, message: &str) -> Problem<'_> {
        Problem {
            line,
            at: line * 10,
            tone,
            message,
            source: Some("rustc"),
            code: Some("E0308"),
        }
    }

    fn lens(
        problems: &[Problem],
        caret_line: Option<usize>,
        settings: &[(&str, SettingValue)],
    ) -> Vec<LineDecoration> {
        let lookup = |key: &str| {
            let found = settings.iter().find(|(k, _)| *k == key);
            found.map(|(_, v)| v.clone())
        };
        let cx = ScanContext {
            language: "rust",
            tab_size: 4,
            comments: Default::default(),
            settings: &lookup,
        };
        let mut out = Vec::new();
        let facts = Facts {
            problems,
            caret_line,
            ..Facts::default()
        };
        ErrorLens.decorate(&cx, &facts, &mut out);
        out
    }

    fn notes(found: &[LineDecoration]) -> Vec<(usize, &str, Tone)> {
        found
            .iter()
            .filter_map(|d| match &d.form {
                LineForm::Note { text, tone, .. } => Some((d.line, text.as_str(), *tone)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_line_shows_its_worst_problem_and_counts_the_others() {
        let problems = [
            problem(2, Tone::Warning, "unused variable"),
            problem(2, Tone::Error, "mismatched types\nexpected `i32`"),
            problem(2, Tone::Warning, "unused variable"),
            problem(5, Tone::Warning, "never read"),
            problem(7, Tone::Hint, "could be shorter"),
        ];
        let found = lens(&problems, None, &[]);
        assert_eq!(
            notes(&found),
            [
                (2, "mismatched types (rustc E0308)  +1 more", Tone::Error),
                (5, "never read (rustc E0308)", Tone::Warning),
            ],
            "hints are left out unless asked for"
        );
        let about = found.iter().find_map(|d| match d.form {
            LineForm::Note { about, .. } => about,
            _ => None,
        });
        assert_eq!(about, Some(About::Problem(20)));
        let text = |s: &str| SettingValue::Text(s.into());
        assert_eq!(
            notes(&lens(&problems, None, &[("severity", text("hint"))])).len(),
            3
        );
        assert_eq!(
            notes(&lens(&problems, None, &[("severity", text("error"))])).len(),
            1
        );
    }

    #[test]
    fn settings_choose_where_and_how_much() {
        let long = "x".repeat(500);
        let problems = [
            problem(1, Tone::Error, &long),
            problem(4, Tone::Error, "short"),
        ];
        let text = |s: &str| SettingValue::Text(s.into());
        let found = lens(&problems, Some(4), &[("messages", text("caret"))]);
        assert_eq!(notes(&found), [(4, "short (rustc E0308)", Tone::Error)]);
        assert_eq!(
            found
                .iter()
                .filter(|d| matches!(d.form, LineForm::Tint(_)))
                .count(),
            2,
            "the other line keeps its tint"
        );
        let quiet = [
            ("messages", text("none")),
            ("tint", SettingValue::Bool(false)),
            ("marks", SettingValue::Bool(true)),
        ];
        let found = lens(&problems, Some(4), &quiet);
        assert!(found.iter().all(|d| d.form == LineForm::Mark(Tone::Error)));
        assert_eq!(found.len(), 2);
        let short = [
            ("length", SettingValue::Integer(30)),
            ("source", SettingValue::Bool(false)),
        ];
        let found = lens(&problems, None, &short);
        let first = notes(&found)[0].1;
        assert_eq!(first.chars().count(), 30);
        assert!(first.ends_with('…'));
    }
}
