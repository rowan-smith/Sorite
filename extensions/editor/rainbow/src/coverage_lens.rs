//! Coverage Lens (`sorite.coverage-lens`, P4E-049): what the tests ran,
//! at the line. The host keeps the coverage results and knows where their
//! lines are now; this only colours them and puts them in words.

use ide_contracts::decorations::{
    About, Covered, Facts, LineDecoration, LineForm, LineProvider, Ran, ScanContext, Tone,
};

#[derive(Debug)]
pub struct CoverageLens;

impl LineProvider for CoverageLens {
    fn id(&self) -> &'static str {
        "sorite.coverage-lens/lines"
    }

    fn reads_coverage(&self) -> bool {
        true
    }

    fn decorate(&self, cx: &ScanContext, facts: &Facts, out: &mut Vec<LineDecoration>) {
        let (notes, tint) = (cx.text("notes"), cx.text("tint"));
        let lost = cx.bool("lost", true);
        for c in facts.coverage {
            let tone = match c.ran {
                Ran::Never => Tone::Error,
                Ran::InPart => Tone::Warning,
                Ran::Whole => Tone::Success,
            };
            let mut push = |form| out.push(LineDecoration { line: c.line, form });
            let tinted = match tint.as_deref() {
                Some("all") => true,
                Some("none") => false,
                _ => c.ran != Ran::Whole,
            };
            // A colour would say more than is known.
            if tinted && !c.uncertain {
                push(LineForm::Tint(tone));
            }
            let less = lost && c.before.is_some_and(|b| rank(c.ran) < rank(b));
            let said = match notes.as_deref() {
                Some("all") => true,
                Some("none") => false,
                _ => facts.caret_line == Some(c.line),
            };
            if said || less {
                push(LineForm::Note {
                    text: note(c, less),
                    tone: if c.uncertain { Tone::Hint } else { tone },
                    about: Some(About::Coverage),
                });
            }
        }
    }
}

fn rank(ran: Ran) -> u8 {
    match ran {
        Ran::Never => 0,
        Ran::InPart => 1,
        Ran::Whole => 2,
    }
}

fn note(c: &Covered, less: bool) -> String {
    let mut parts = vec![match (c.ran, c.hits, c.branches) {
        (Ran::Never, ..) if less => "no longer runs".to_owned(),
        (Ran::Never, ..) => "did not run".to_owned(),
        (Ran::InPart, _, Some((some, all))) => format!("{some} of {all} branches ran"),
        (Ran::InPart, ..) => "ran in part".to_owned(),
        (_, Some(1), _) => "ran once".to_owned(),
        (_, Some(n), _) => format!("ran {n} times"),
        (_, None, _) => "ran".to_owned(),
    }];
    if less && c.ran == Ran::InPart {
        parts.push("all ran before".to_owned());
    }
    match c.tests {
        Some(1) => parts.push("1 test".to_owned()),
        Some(n) if n > 1 => parts.push(format!("{n} tests")),
        _ => {}
    }
    if c.uncertain {
        parts.push("the file changed before this was read".to_owned());
    }
    parts.join(" \u{b7} ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::decorations::SettingValue;

    fn on(ran: Ran) -> Covered {
        Covered {
            line: 4,
            ran,
            hits: Some(12),
            branches: None,
            before: None,
            tests: None,
            uncertain: false,
        }
    }

    fn shown(
        c: Covered,
        caret: usize,
        settings: &[(&str, &str)],
    ) -> (Option<Tone>, Option<String>) {
        let lookup = |key: &str| {
            let found = settings.iter().find(|(k, _)| *k == key);
            found.map(|(_, v)| SettingValue::Text((*v).to_owned()))
        };
        let cx = ScanContext {
            language: "rust",
            tab_size: 4,
            comments: Default::default(),
            settings: &lookup,
        };
        let facts = Facts {
            coverage: &[c],
            caret_line: Some(caret),
            ..Facts::default()
        };
        let mut out = Vec::new();
        CoverageLens.decorate(&cx, &facts, &mut out);
        let (mut tint, mut said) = (None, None);
        for d in out {
            assert_eq!(d.line, 4);
            match d.form {
                LineForm::Tint(t) => tint = Some(t),
                LineForm::Note { text, .. } => said = Some(text),
                LineForm::Mark(_) => panic!("the gutter has its marks already"),
            }
        }
        (tint, said)
    }

    #[test]
    fn missed_lines_are_tinted_and_the_caret_line_is_told() {
        let note = |c| shown(c, 4, &[]).1.unwrap();
        assert_eq!(shown(on(Ran::Never), 0, &[]), (Some(Tone::Error), None));
        assert_eq!(shown(on(Ran::Whole), 0, &[]), (None, None));
        assert_eq!(note(on(Ran::Never)), "did not run");
        assert_eq!(note(on(Ran::Whole)), "ran 12 times");
        let tested = Covered {
            hits: None,
            tests: Some(3),
            ..on(Ran::Whole)
        };
        assert_eq!(note(tested), "ran \u{b7} 3 tests");
        let part = Covered {
            branches: Some((1, 2)),
            ..on(Ran::InPart)
        };
        assert_eq!(note(part), "1 of 2 branches ran");
        assert_eq!(
            shown(on(Ran::Never), 4, &[("notes", "none"), ("tint", "none")]),
            (None, None)
        );
        let all = shown(on(Ran::Whole), 0, &[("notes", "all"), ("tint", "all")]);
        assert_eq!(all, (Some(Tone::Success), Some("ran 12 times".into())));
    }

    #[test]
    fn what_ran_before_is_told_everywhere_and_what_is_uncertain_has_no_colour() {
        let gone = Covered {
            before: Some(Ran::Whole),
            ..on(Ran::Never)
        };
        assert_eq!(shown(gone, 0, &[]).1.unwrap(), "no longer runs");
        let more = Covered {
            before: Some(Ran::Never),
            ..on(Ran::Whole)
        };
        assert_eq!(shown(more, 0, &[]).1, None);
        let maybe = Covered {
            uncertain: true,
            ..on(Ran::Never)
        };
        let (tint, said) = shown(maybe, 4, &[]);
        assert_eq!(tint, None);
        assert_eq!(
            said.unwrap(),
            "did not run \u{b7} the file changed before this was read"
        );
    }
}
