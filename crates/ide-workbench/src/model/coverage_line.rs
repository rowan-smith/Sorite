//! What is known of the coverage of one line (P4E-049): what the popup of
//! Coverage Lens says and offers.

use std::path::PathBuf;

use ide_core::Ide;
use ide_core::coverage::{CoverageSource, LineDetail, LineState};
use ide_core::documents::DocumentId;
use ide_core::languages::testing::{TestRef, TestSelection};

use super::tests_view::result_name;

/// The extension that shows it.
pub const EXTENSION: &str = "sorite.coverage-lens";
/// Tests named in the popup.
pub const MAX_NAMED: usize = 12;

/// A test that ran the line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RanBy {
    pub name: String,
    /// Its file, and its line from 1, when the test is still there.
    pub place: Option<(PathBuf, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    /// 0-based.
    pub line: u32,
    /// Sentences.
    pub facts: Vec<String>,
    /// The first [`MAX_NAMED`] tests that ran it.
    pub tests: Vec<RanBy>,
    pub more: usize,
    /// All of them that are still there, with their project.
    pub run: Option<(String, TestSelection)>,
}

/// What is known of 0-based `line` of `doc`, at `now` (seconds since the
/// Unix epoch).
pub fn coverage_line(ide: &Ide, doc: DocumentId, line: u32, now: u64) -> Option<Shown> {
    let d = ide.coverage_line(doc, line)?;
    let mut shown = Shown {
        line,
        facts: facts(&d, now),
        tests: Vec::new(),
        more: 0,
        run: None,
    };
    let (CoverageSource::Run { project, .. }, Some(ids)) = (&d.run.source, &d.tests) else {
        return Some(shown);
    };
    let root = ide.project(project).map(|p| p.root.clone());
    let mut known = Vec::new();
    for id in ids {
        let item = ide.test_node(project, id).map(|n| n.item);
        if item.is_some() {
            known.push(TestRef::test(id.clone()));
        }
        if shown.tests.len() == MAX_NAMED {
            shown.more += 1;
            continue;
        }
        let place = item.and_then(|i| Some((root.as_ref()?.join(i.file?), i.line?)));
        shown.tests.push(RanBy {
            name: id.clone(),
            place,
        });
    }
    if !known.is_empty() {
        shown.run = Some((project.clone(), TestSelection::Items(known)));
    }
    Some(shown)
}

fn facts(d: &LineDetail, now: u64) -> Vec<String> {
    let mut out = Vec::new();
    out.push(match (d.line.state, d.line.hits) {
        (LineState::Uncovered, _) => "The tests did not run this line.".to_owned(),
        (_, 1) if d.run.exact_counts => "The tests ran this line once.".to_owned(),
        (_, n) if d.run.exact_counts => format!("The tests ran this line {n} times."),
        _ => "The tests ran this line.".to_owned(),
    });
    if let Some((some, all)) = d.line.branches {
        out.push(format!("{some} of its {all} branches ran."));
    }
    if let Some((run, state)) = &d.baseline {
        let then = match state {
            Some(LineState::Covered) => "it ran",
            Some(LineState::Partial) => "it ran in part",
            Some(LineState::Uncovered) => "it did not run",
            None => "it was not there, or was not measured",
        };
        out.push(format!("Compared with {}: {then}.", result_name(run, now)));
    }
    let revision = d.run.revision.as_ref().map(|r| {
        let short: String = r.chars().take(8).collect();
        format!(", at {short}")
    });
    out.push(format!(
        "From {}{}.",
        result_name(&d.run, now),
        revision.unwrap_or_default()
    ));
    if d.uncertain {
        out.push(
            "The file had changed before the report was read, so this may belong to another line."
                .to_owned(),
        );
    } else if d.stale {
        out.push("The file changed since, but not this line.".to_owned());
    }
    match &d.tests {
        None => out.push("This run did not note which tests ran each line.".to_owned()),
        Some(t) if t.is_empty() && d.line.state != LineState::Uncovered => {
            out.push("It ran outside of the tests, for example while they were loaded.".to_owned());
        }
        Some(_) if !d.all_tests => {
            out.push("There were too many tests and lines to note them all.".to_owned());
        }
        Some(_) => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::coverage::{CoverageLine, CoverageRun, CoverageRunId, CoverageRunState};

    fn run() -> CoverageRun {
        CoverageRun {
            id: CoverageRunId(1),
            source: CoverageSource::Import {
                report: "lcov.info".into(),
            },
            label: "Coverage: shop".into(),
            state: CoverageRunState::Ready,
            format: None,
            totals: Default::default(),
            files: 1,
            stale_files: 0,
            unresolved: 0,
            dropped: 0,
            exact_counts: true,
            reports: 1,
            at: 10_000,
            revision: Some("0123456789abcdef".into()),
            by_test: false,
        }
    }

    #[test]
    fn what_is_not_known_is_said() {
        let line = CoverageLine {
            line: 3,
            state: LineState::Partial,
            hits: 2,
            branches: Some((1, 2)),
        };
        let mut d = LineDetail {
            run: run(),
            line,
            stale: true,
            uncertain: false,
            baseline: Some((run(), None)),
            tests: None,
            all_tests: true,
        };
        assert_eq!(
            facts(&d, 10_000 + 7_200),
            [
                "The tests ran this line 2 times.",
                "1 of its 2 branches ran.",
                "Compared with Coverage: shop, 2 h ago: it was not there, or was not measured.",
                "From Coverage: shop, 2 h ago, at 01234567.",
                "The file changed since, but not this line.",
                "This run did not note which tests ran each line.",
            ]
        );
        d.run.exact_counts = false;
        d.uncertain = true;
        d.tests = Some(Vec::new());
        let said = facts(&d, 10_000);
        assert_eq!(said[0], "The tests ran this line.");
        assert!(said[4].contains("may belong to another line"));
        assert!(said[5].contains("outside of the tests"));
    }
}
