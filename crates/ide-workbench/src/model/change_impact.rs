//! Change impact (P4-030): the core's latest analysis
//! ([`ide_core::change_impact::ImpactView`]) as sections to draw, in the
//! Version Control tool window (before a commit) and in the Refactoring
//! Preview tab (before applying). Every row says on what basis it was
//! found; nothing here claims the list is complete, and what the analysis
//! left out is shown as its own section.
//!
//! The model asks the core for nothing: the person starts an analysis
//! (Analyze Impact), and the rows only reflect what it found.

use std::path::{Path, PathBuf};

use ide_core::change_impact::{ImpactReport, ImpactState, ImpactView};
use ide_core::test_explorer::AffectedState;

/// Rows shown per section; the rest are counted.
pub const MAX_ROWS: usize = 200;

/// One line of a section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub text: String,
    /// The basis and confidence, for the person ("name match
    /// (approximate)").
    pub basis: String,
    /// Where to go when chosen: a file and a zero-based line.
    pub place: Option<(PathBuf, u32)>,
    /// A link to open (an upgrade's registry page or advisory).
    pub link: Option<String>,
    /// Drawn as a warning (an API change that may break users).
    pub warn: bool,
}

/// A titled group of rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub rows: Vec<Row>,
    /// Rows past [`MAX_ROWS`].
    pub more: usize,
}

/// What the view draws.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImpactRows {
    /// "Working changes: 3 changed declarations, 1 dependent project".
    pub heading: String,
    pub computing: bool,
    /// Why it failed or was cancelled.
    pub problem: Option<String>,
    pub sections: Vec<Section>,
}

fn shown(path: &Path, root: Option<&Path>) -> String {
    root.and_then(|r| path.strip_prefix(r).ok())
        .unwrap_or(path)
        .display()
        .to_string()
}

fn section(title: &str, rows: Vec<Row>) -> Option<Section> {
    if rows.is_empty() {
        return None;
    }
    let more = rows.len().saturating_sub(MAX_ROWS);
    Some(Section {
        title: title.to_owned(),
        rows: rows.into_iter().take(MAX_ROWS).collect(),
        more,
    })
}

/// The rows of `view`, with paths relative to `root`, and the affected
/// tests the same request asked for.
pub fn rows(
    view: &ImpactView,
    affected: Option<&AffectedState>,
    root: Option<&Path>,
) -> ImpactRows {
    let label = view.source.label();
    match &view.state {
        ImpactState::Computing => ImpactRows {
            heading: format!("{label}: analysing…"),
            computing: true,
            ..ImpactRows::default()
        },
        ImpactState::Failed(e) => ImpactRows {
            heading: label,
            problem: Some(format!("The analysis failed: {e}")),
            ..ImpactRows::default()
        },
        ImpactState::Cancelled => ImpactRows {
            heading: label,
            problem: Some("The analysis was cancelled".into()),
            ..ImpactRows::default()
        },
        ImpactState::Ready(report) => ready(&label, report, affected, root),
    }
}

fn ready(
    label: &str,
    report: &ImpactReport,
    affected: Option<&AffectedState>,
    root: Option<&Path>,
) -> ImpactRows {
    let mut sections = Vec::new();
    let symbol_row = |s: &ide_core::change_impact::ChangedSymbol, api: bool| {
        let container = s
            .container
            .as_deref()
            .map(|c| format!("{c}::"))
            .unwrap_or_default();
        let what = if api {
            s.api.map(|a| a.label()).unwrap_or_default()
        } else {
            s.change.label()
        };
        Row {
            text: format!(
                "{} {container}{} ({what}) in {}:{}",
                s.kind,
                s.name,
                shown(&s.path, root),
                s.line + 1
            ),
            basis: s.confidence.label().to_owned(),
            place: Some((s.path.clone(), s.line)),
            link: None,
            warn: api
                && matches!(
                    s.api,
                    Some(
                        ide_core::change_impact::ApiChange::Breaking
                            | ide_core::change_impact::ApiChange::MaybeBreaking
                    )
                ),
        }
    };
    sections.extend(section(
        "Public API changes",
        report.api_changes().map(|s| symbol_row(s, true)).collect(),
    ));
    sections.extend(section(
        "Changed declarations",
        report
            .symbols
            .iter()
            .map(|s| symbol_row(s, false))
            .collect(),
    ));
    sections.extend(section(
        "Dependent projects",
        report
            .projects
            .iter()
            .map(|p| Row {
                text: format!("{} depends on {}", p.project, p.on),
                basis: p.confidence.label().to_owned(),
                place: None,
                link: None,
                warn: false,
            })
            .collect(),
    ));
    let file_row = |d: &ide_core::change_impact::DependentFile| Row {
        text: format!(
            "{}:{}  {}  ({})",
            shown(&d.path, root),
            d.line + 1,
            d.preview,
            d.names.join(", ")
        ),
        basis: d.confidence.label().to_owned(),
        place: Some((d.path.clone(), d.line)),
        link: None,
        warn: false,
    };
    let (likely, others): (Vec<_>, Vec<_>) = report
        .dependents
        .iter()
        .partition(|d| d.confidence.is_likely());
    sections.extend(section(
        "Files likely using changed symbols",
        likely.into_iter().map(file_row).collect(),
    ));
    sections.extend(section(
        "Other files with the same names",
        others.into_iter().map(file_row).collect(),
    ));
    let mut tests = 0;
    match affected {
        Some(AffectedState::Ready(a)) => {
            tests = a.tests.len();
            sections.extend(section(
                "Affected tests",
                a.tests
                    .iter()
                    .map(|t| Row {
                        text: format!("{} ({})", t.label, t.reason),
                        basis: t.basis.label().to_owned(),
                        place: None,
                        link: None,
                        warn: false,
                    })
                    .collect(),
            ));
        }
        Some(AffectedState::Computing) => sections.push(Section {
            title: "Affected tests".into(),
            rows: vec![Row {
                text: "Finding the affected tests…".into(),
                basis: String::new(),
                place: None,
                link: None,
                warn: false,
            }],
            more: 0,
        }),
        _ => {}
    }
    if let Some(u) = &report.upgrade {
        let mut rows = Vec::new();
        let version = |v: &Option<String>| v.clone().unwrap_or_else(|| "?".into());
        if u.current.is_some() || u.latest.is_some() {
            rows.push(Row {
                text: format!(
                    "{}: {} now, {} allowed, {} newest",
                    u.package,
                    version(&u.current),
                    version(&u.wanted),
                    version(&u.latest)
                ),
                basis: "package tool's answer".into(),
                place: None,
                link: None,
                warn: false,
            });
        }
        for a in &u.advisories {
            rows.push(Row {
                text: format!("{} ({}): {}", a.id, a.severity.label(), a.title),
                basis: "advisory source".into(),
                place: None,
                link: a.url.clone(),
                warn: true,
            });
        }
        for (name, url) in &u.links {
            if u.advisories.iter().any(|a| &a.id == name) {
                continue;
            }
            rows.push(Row {
                text: name.clone(),
                basis: "link".into(),
                place: None,
                link: Some(url.clone()),
                warn: false,
            });
        }
        sections.extend(section("Upgrade", rows));
        sections.extend(section(
            "Files using the package",
            u.usages.iter().map(file_row).collect(),
        ));
        sections.extend(section(
            "Not known",
            u.unknown
                .iter()
                .map(|w| Row {
                    text: w.clone(),
                    basis: String::new(),
                    place: None,
                    link: None,
                    warn: false,
                })
                .collect(),
        ));
    }
    let mut left_out: Vec<Row> = report
        .skipped
        .iter()
        .map(|(p, why)| Row {
            text: format!("{} not compared: {why}", shown(p, root)),
            basis: String::new(),
            place: None,
            link: None,
            warn: false,
        })
        .collect();
    left_out.extend(report.truncated.iter().map(|t| Row {
        text: format!("Cut short: {t}"),
        basis: String::new(),
        place: None,
        link: None,
        warn: false,
    }));
    sections.extend(section("Left out", left_out));
    let heading = match &report.upgrade {
        Some(u) => format!(
            "{label}: {} file(s) use it. Approximate, not complete",
            u.usages.len()
        ),
        None => format!(
            "{label}: {} changed declaration(s), {} API change(s), {} dependent project(s), {} file(s) naming them, {tests} affected test(s). Approximate, not complete",
            report.symbols.len(),
            report.api_changes().count(),
            report.projects.len(),
            report.dependents.len(),
        ),
    };
    ImpactRows {
        heading,
        computing: false,
        problem: None,
        sections,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::change_impact::{
        ApiChange, ChangedSymbol, Confidence, DependentFile, DependentProject, ImpactSource,
        SymbolChange,
    };
    use std::sync::Arc;

    #[test]
    fn rows_name_their_basis_and_what_was_left_out() {
        let root = Path::new("/w");
        let report = ImpactReport {
            files: vec!["/w/core/lib.rs".into()],
            symbols: vec![ChangedSymbol {
                path: "/w/core/lib.rs".into(),
                project: Some("core".into()),
                name: "total".into(),
                kind: "function",
                container: None,
                visibility: None,
                line: 0,
                change: SymbolChange::Removed,
                api: Some(ApiChange::Breaking),
                confidence: Confidence::Syntax,
            }],
            projects: vec![DependentProject {
                project: "app".into(),
                on: "core".into(),
                confidence: Confidence::Structural,
            }],
            dependents: vec![
                DependentFile {
                    path: "/w/app/main.rs".into(),
                    project: Some("app".into()),
                    names: vec!["total".into()],
                    line: 2,
                    preview: "core::total(&[3]);".into(),
                    confidence: Confidence::ModuleMatch,
                },
                DependentFile {
                    path: "/w/app/sums.rs".into(),
                    project: Some("app".into()),
                    names: vec!["total".into()],
                    line: 4,
                    preview: "let total = 1;".into(),
                    confidence: Confidence::NameMatch,
                },
            ],
            skipped: vec![("/w/notes.bin".into(), "no declaration grammar".into())],
            truncated: Vec::new(),
            upgrade: None,
        };
        let view = ImpactView {
            source: ImpactSource::WorkingChanges,
            state: ImpactState::Ready(Arc::new(report)),
        };
        let r = rows(&view, None, Some(root));
        let titles: Vec<&str> = r.sections.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Public API changes",
                "Changed declarations",
                "Dependent projects",
                "Files likely using changed symbols",
                "Other files with the same names",
                "Left out"
            ]
        );
        let api = &r.sections[0].rows[0];
        assert_eq!(
            api.text,
            "function total (may break users) in core/lib.rs:1"
        );
        assert!(api.warn);
        assert_eq!(api.basis, "declarations compared (approximate)");
        let file = &r.sections[3].rows[0];
        assert_eq!(file.place, Some(("/w/app/main.rs".into(), 2)));
        assert_eq!(file.basis, "name and module match (approximate)");
        let chance = &r.sections[4].rows[0];
        assert_eq!(chance.place, Some(("/w/app/sums.rs".into(), 4)));
        assert_eq!(chance.basis, "name match (approximate)");
        assert!(r.heading.contains("not complete"), "{}", r.heading);
        assert_eq!(
            r.sections[5].rows[0].text,
            "notes.bin not compared: no declaration grammar"
        );
        let computing = rows(
            &ImpactView {
                source: ImpactSource::Refactoring,
                state: ImpactState::Computing,
            },
            None,
            None,
        );
        assert!(computing.computing && computing.sections.is_empty());
    }
}
