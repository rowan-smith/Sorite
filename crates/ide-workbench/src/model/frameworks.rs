//! The Frameworks tool window (P4-020): the core's framework report
//! ([`ide_core::frameworks::FrameworkReport`]) as sections to draw. Each
//! section is one fact kind (endpoints, services, entities and so on);
//! each row says where the fact was read, what it links to, and on what
//! basis it was found ("by convention" for facts read from syntax).
//!
//! The window is registered on the right dock and offered only while a
//! report exists (contextual visibility, unified UI U11). It asks the
//! core for nothing by itself: the person runs Show Frameworks, and the
//! rows only reflect what the scan found.

use std::collections::HashSet;
use std::path::Path;

use ide_core::frameworks::{FactItem, FactKind, FrameworkReport, LinkTarget, Place, ReportState};

/// The view's id in the shell's layout.
pub const FRAMEWORKS_VIEW: &str = "frameworks";

/// What the host should do after an input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    /// Open the place the fact was read from.
    OpenFact(usize),
    /// Open a fact's resolved link (or one of its ambiguous candidates).
    OpenLink { fact: usize, candidate: usize },
    /// Fill in a run configuration from a fact that can be run. The form
    /// opens unsaved; nothing starts.
    AddRunConfiguration(usize),
    /// Scan the project again.
    Rescan,
    /// Stop a running scan.
    Cancel,
    /// Close the report and the window.
    Close,
}

/// The person's state in the window.
#[derive(Debug, Default, Clone)]
pub struct FrameworksView {
    /// Sections the person folded.
    pub collapsed: HashSet<FactKind>,
    /// Only rows whose name or detail contains this (case ignored).
    pub filter: String,
}

/// A detected framework, as one header line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameworkLine {
    /// "ASP.NET Core 10".
    pub title: String,
    /// "Microsoft.NET.Sdk.Web; supported versions 8, 9, 10".
    pub detail: String,
    /// Said when the version is outside the module's supported range or
    /// unknown.
    pub warning: Option<String>,
}

/// What a row links to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkRow {
    None,
    /// "Go to handler", with the place (`OrdersController.cs:11`).
    Go {
        label: String,
        place: String,
    },
    /// Several declarations carry the name: each candidate's place.
    Ambiguous {
        label: String,
        places: Vec<String>,
    },
    /// The name was not found among the project's declarations.
    Unresolved(String),
}

/// One fact row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactRow {
    pub fact: usize,
    pub name: String,
    pub detail: String,
    /// "by convention" or "compiler".
    pub basis: &'static str,
    /// Where the fact was read (`Program.cs:12`).
    pub place: String,
    pub link: LinkRow,
    /// Whether the fact offers a run configuration.
    pub runnable: bool,
}

/// One section: a fact kind and its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub kind: FactKind,
    pub title: String,
    pub count: usize,
    pub collapsed: bool,
    pub rows: Vec<FactRow>,
}

/// A finding with the facts it concerns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingRow {
    pub rule: &'static str,
    pub message: String,
    pub basis: &'static str,
    pub facts: Vec<usize>,
}

/// Everything the window draws.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub project: String,
    /// "Scanning…", "Failed: …" or the counts.
    pub status: String,
    pub running: bool,
    pub frameworks: Vec<FrameworkLine>,
    pub findings: Vec<FindingRow>,
    pub sections: Vec<Section>,
    /// Said when the scan stopped at a limit.
    pub truncated: Option<String>,
}

/// Said when nothing was detected.
pub const NO_FRAMEWORKS: &str = "No supported framework was detected in this project.";

fn short_place(place: &Place, root: Option<&Path>) -> String {
    let path = root
        .and_then(|r| place.path.strip_prefix(r).ok())
        .unwrap_or(&place.path);
    format!("{}:{}", path.display(), place.line + 1)
}

fn link_row(kind: FactKind, link: Option<&LinkTarget>, root: Option<&Path>) -> LinkRow {
    let label = format!("Go to {}", kind.link_label());
    match link {
        None => LinkRow::None,
        Some(LinkTarget::Resolved(p)) => LinkRow::Go {
            label,
            place: short_place(p, root),
        },
        Some(LinkTarget::Ambiguous(places)) => LinkRow::Ambiguous {
            label,
            places: places.iter().map(|p| short_place(p, root)).collect(),
        },
        Some(LinkTarget::Unresolved(why)) => LinkRow::Unresolved(why.clone()),
    }
}

fn matches(fact: &FactItem, filter: &str) -> bool {
    if filter.is_empty() {
        return true;
    }
    let f = filter.to_lowercase();
    fact.name.to_lowercase().contains(&f) || fact.detail.to_lowercase().contains(&f)
}

impl FrameworksView {
    /// The rows of `report`; places are shown relative to `root` when
    /// given (the project's folder).
    pub fn model(&self, report: &FrameworkReport, root: Option<&Path>) -> Model {
        let frameworks = report
            .frameworks
            .iter()
            .map(|f| {
                let title = match &f.version {
                    Some(v) => format!("{} {v}", f.name),
                    None => f.name.to_string(),
                };
                let detail = format!(
                    "{}; supported versions {}",
                    f.evidence,
                    f.supported.join(", ")
                );
                let warning = match f.version_supported() {
                    Some(true) => None,
                    Some(false) => Some(format!(
                        "Version {} is not one Sorite has checked; facts may be incomplete",
                        f.version.as_deref().unwrap_or_default()
                    )),
                    None => Some("The project does not state a version".into()),
                };
                FrameworkLine {
                    title,
                    detail,
                    warning,
                }
            })
            .collect();
        let mut sections = Vec::new();
        for kind in FactKind::ALL {
            let all: Vec<_> = report.of_kind(kind).collect();
            if all.is_empty() {
                continue;
            }
            let collapsed = self.collapsed.contains(&kind);
            let rows = if collapsed {
                Vec::new()
            } else {
                all.iter()
                    .filter(|(_, f)| matches(f, &self.filter))
                    .map(|(i, f)| FactRow {
                        fact: *i,
                        name: f.name.clone(),
                        detail: f.detail.clone(),
                        basis: f.basis.label(),
                        place: short_place(&f.place, root),
                        link: link_row(kind, f.link.as_ref(), root),
                        runnable: f.run.is_some(),
                    })
                    .collect()
            };
            sections.push(Section {
                kind,
                title: kind.label().to_string(),
                count: all.len(),
                collapsed,
                rows,
            });
        }
        let findings = report
            .findings
            .iter()
            .map(|f| FindingRow {
                rule: f.rule,
                message: f.message.clone(),
                basis: f.basis.label(),
                facts: f.facts.clone(),
            })
            .collect();
        let (status, running) = match &report.state {
            ReportState::Running => ("Scanning the project's files…".to_string(), true),
            ReportState::Failed(why) => (format!("Failed: {why}"), false),
            ReportState::Done if report.frameworks.is_empty() => (NO_FRAMEWORKS.into(), false),
            ReportState::Done => (
                format!(
                    "{} facts from {} files; read from syntax, nothing was run",
                    report.facts.len(),
                    report.files_read
                ),
                false,
            ),
        };
        Model {
            project: report.project.clone(),
            status,
            running,
            frameworks,
            findings,
            sections,
            truncated: report.truncated.clone(),
        }
    }

    /// Fold or unfold a section.
    pub fn toggle(&mut self, kind: FactKind) {
        if !self.collapsed.remove(&kind) {
            self.collapsed.insert(kind);
        }
    }
}

/// The place a [`Go::OpenFact`] or [`Go::OpenLink`] opens, if any.
pub fn place_of(report: &FrameworkReport, go: &Go) -> Option<Place> {
    match go {
        Go::OpenFact(i) => report.facts.get(*i).map(|f| f.place.clone()),
        Go::OpenLink { fact, candidate } => match report.facts.get(*fact)?.link.as_ref()? {
            LinkTarget::Resolved(p) => Some(p.clone()),
            LinkTarget::Ambiguous(places) => places.get(*candidate).cloned(),
            LinkTarget::Unresolved(_) => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::frameworks::{Basis, DetectedFramework, FindingItem};
    use std::path::PathBuf;

    fn place(file: &str, line: u32) -> Place {
        Place {
            path: PathBuf::from("/w").join(file),
            line,
            character: 4,
            name: "x".into(),
        }
    }

    fn report() -> FrameworkReport {
        FrameworkReport {
            project: "Shop".into(),
            injection: None,
            components: None,
            state: ReportState::Done,
            frameworks: vec![DetectedFramework {
                module: "m",
                name: "ASP.NET Core",
                supported: &["8", "9", "10"],
                version: Some("7".into()),
                evidence: "Microsoft.NET.Sdk.Web".into(),
                file: None,
            }],
            facts: vec![
                FactItem {
                    kind: FactKind::Endpoint,
                    name: "GET /orders".into(),
                    detail: "minimal API".into(),
                    basis: Basis::Convention,
                    framework: "ASP.NET Core",
                    place: place("Program.cs", 9),
                    link: Some(LinkTarget::Resolved(place("Orders.cs", 2))),
                    run: None,
                },
                FactItem {
                    kind: FactKind::Service,
                    name: "IClock".into(),
                    detail: "singleton".into(),
                    basis: Basis::Convention,
                    framework: "ASP.NET Core",
                    place: place("Program.cs", 4),
                    link: Some(LinkTarget::Ambiguous(vec![
                        place("A.cs", 0),
                        place("B.cs", 1),
                    ])),
                    run: None,
                },
            ],
            findings: vec![FindingItem {
                rule: "aspnetcore/duplicate-route",
                message: "dup".into(),
                facts: vec![0],
                basis: Basis::Convention,
            }],
            files_read: 3,
            truncated: None,
        }
    }

    #[test]
    fn sections_follow_kinds_and_say_the_basis() {
        let r = report();
        let m = FrameworksView::default().model(&r, Some(Path::new("/w")));
        assert_eq!(m.sections.len(), 2);
        assert_eq!(m.sections[0].title, "Endpoints");
        let row = &m.sections[0].rows[0];
        assert_eq!(row.basis, "by convention");
        assert_eq!(row.place, "Program.cs:10");
        assert_eq!(
            row.link,
            LinkRow::Go {
                label: "Go to handler".into(),
                place: "Orders.cs:3".into()
            }
        );
        assert!(
            matches!(m.sections[1].rows[0].link, LinkRow::Ambiguous { ref places, .. } if places.len() == 2)
        );
        assert!(
            m.frameworks[0]
                .warning
                .as_deref()
                .unwrap()
                .contains("Version 7")
        );
        assert!(m.status.contains("2 facts from 3 files"));
        assert_eq!(m.findings.len(), 1);
    }

    #[test]
    fn folding_and_filtering_hide_rows_but_keep_counts() {
        let r = report();
        let mut v = FrameworksView::default();
        v.toggle(FactKind::Endpoint);
        v.filter = "nothing".into();
        let m = v.model(&r, None);
        assert!(m.sections[0].collapsed && m.sections[0].rows.is_empty());
        assert_eq!(m.sections[0].count, 1);
        assert!(m.sections[1].rows.is_empty());
        v.toggle(FactKind::Endpoint);
        v.filter = "get".into();
        assert_eq!(v.model(&r, None).sections[0].rows.len(), 1);
    }

    #[test]
    fn links_open_the_resolved_place_or_a_candidate() {
        let r = report();
        let p = place_of(
            &r,
            &Go::OpenLink {
                fact: 0,
                candidate: 0,
            },
        )
        .unwrap();
        assert!(p.path.ends_with("Orders.cs"));
        let p = place_of(
            &r,
            &Go::OpenLink {
                fact: 1,
                candidate: 1,
            },
        )
        .unwrap();
        assert!(p.path.ends_with("B.cs"));
        assert!(
            place_of(&r, &Go::OpenFact(1))
                .unwrap()
                .path
                .ends_with("Program.cs")
        );
        assert!(place_of(&r, &Go::Rescan).is_none());
    }
}
