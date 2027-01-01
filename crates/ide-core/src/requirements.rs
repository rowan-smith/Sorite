//! What is known of the packages a manifest names, at the lines that name
//! them (P4E-041): the versions of the project's graph, and what the person
//! last asked the package manager for. Nothing here reads a registry or
//! starts a program; the graph is the one of the Dependencies window.

use std::borrow::Cow;
use std::ops::Range;

use ide_contracts::decorations::Requirement;
use ide_languages::dependencies::Origin;
use ide_languages::packages::{Advisory, Severity};

use crate::dependencies::{DependencyView, Facts, Written};
use crate::documents::DocumentId;
use crate::session::Ide;

/// A newer version the package manager named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newer {
    /// The newest that the requirement allows.
    pub wanted: Option<String>,
    pub latest: Option<String>,
}

/// One requirement of a manifest, where it is in the open document now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownRequirement {
    pub project: String,
    pub name: String,
    /// What the package manager calls it: for its changes.
    pub managed: String,
    /// 0-based.
    pub line: usize,
    /// Char offset in the document.
    pub at: usize,
    pub written: Option<String>,
    /// Chosen versions, without doubles; empty when no file says one.
    pub versions: Vec<String>,
    /// What the versions come from.
    pub facts: Facts,
    /// Why no package was found.
    pub missing: Option<String>,
    /// Comes from a registry, as far as the files say.
    pub registry: bool,
    /// When newer versions were last asked for. With no `newer`, none was
    /// named then.
    pub asked: Option<i64>,
    pub newer: Option<Newer>,
    /// When the last audit answered, and whether it checked everything.
    pub audited: Option<(i64, bool)>,
    pub advisories: Vec<Advisory>,
}

impl KnownRequirement {
    /// As decoration providers read it.
    pub(crate) fn fact(&self) -> Requirement<'_> {
        let newer = self.newer.as_ref();
        let worst = self.advisories.iter().map(|a| a.severity).max();
        Requirement {
            line: self.line,
            at: self.at,
            written: self.written.as_deref(),
            versions: &self.versions,
            missing: self.missing.as_deref(),
            wanted: newer.and_then(|n| n.wanted.as_deref()),
            latest: newer.and_then(|n| n.latest.as_deref()),
            asked: self.asked.unwrap_or_default(),
            advisories: self.advisories.len(),
            severity: worst.unwrap_or(Severity::Unknown).label(),
        }
    }
}

impl Ide {
    /// What is known of the requirements on `lines` of `doc`. A line that
    /// was edited since the manifest was read has none until it is saved;
    /// the others keep theirs, wherever they moved.
    pub fn requirements_on(&self, doc: DocumentId, lines: Range<usize>) -> Vec<KnownRequirement> {
        let mut out = Vec::new();
        let Some(d) = self.documents.get(&doc) else {
            return out;
        };
        let Some(view) = self.dependencies.of_manifest(&d.path) else {
            return out;
        };
        let Some(here) = view.written.get(&d.path) else {
            return out;
        };
        if lines.start >= d.text.len_lines() {
            return out;
        }
        // Along the lines once: this runs for every frame, and finding a
        // line's place in the text costs more than reading it.
        let mut start = d.text.line_to_char(lines.start);
        for (line, text) in lines.clone().zip(d.text.rope().lines_at(lines.start)) {
            let (from, whole) = (start, Cow::from(text));
            start += text.len_chars();
            let text = whole.trim();
            if text.is_empty() {
                continue;
            }
            let first = here.partition_point(|w| *w.text < *text);
            let same = here[first..].iter().take_while(|w| w.text == text);
            // The same line may stand in two tables: the nearest counts.
            let near = same.clone().map(|w| w.line);
            let near = near.min_by_key(|l| l.abs_diff(line));
            let indent = whole.chars().take_while(|c| c.is_whitespace()).count();
            for w in same.filter(|w| Some(w.line) == near) {
                out.extend(self.known(&view, w, line, from + indent + w.start));
            }
        }
        out
    }

    fn known(
        &self,
        view: &DependencyView,
        w: &Written,
        line: usize,
        at: usize,
    ) -> Option<KnownRequirement> {
        let g = &view.graph;
        let edges = || w.edges.iter().filter_map(|&e| g.edges.get(e));
        let absent = w.missing.iter().find_map(|&m| g.missing.get(m));
        let first = edges().next().map(|e| &g.packages[e.to]);
        let name = first.map(|p| &p.name).or(absent.map(|m| &m.name))?;
        // The project's own packages have no other version.
        let others = || edges().map(|e| &g.packages[e.to]);
        if first.is_some_and(|p| p.origin == Origin::Member) {
            return None;
        }
        let mut versions: Vec<String> = others().filter_map(|p| p.version.clone()).collect();
        versions.sort();
        versions.dedup();
        let registry = others().all(|p| !matches!(p.origin, Origin::Path(_) | Origin::Git(_)));
        let provider = self.dependencies.provider_of(&view.project)?;
        let managed = first.map_or_else(|| name.clone(), |p| provider.managed_name(p));
        let this = |other: &str| provider.same_package(other, &managed);
        let of = self.dependencies.answers(&view.project);
        // An answer about a version that is no longer used says nothing.
        let ours = |version: Option<&str>| {
            versions.is_empty() || version.is_none_or(|v| versions.iter().any(|o| o == v))
        };
        let outdated = of.and_then(|a| a.outdated.as_ref());
        let newer = outdated.and_then(|(_, list)| {
            let p = (list.iter()).find(|p| this(&p.name) && ours(p.current.as_deref()))?;
            Some(Newer {
                wanted: p.wanted.clone(),
                latest: p.latest.clone(),
            })
        });
        let audit = of.and_then(|a| a.audit.as_ref());
        let advisories = audit.map_or_else(Vec::new, |(_, report)| {
            (report.findings.iter())
                .filter(|a| this(&a.package) && ours(a.version.as_deref()))
                .cloned()
                .collect()
        });
        let written = (edges().find_map(|e| e.requested.clone()))
            .or_else(|| absent.and_then(|m| m.requested.clone()));
        Some(KnownRequirement {
            project: view.project.clone(),
            name: name.clone(),
            managed,
            line,
            at,
            written,
            facts: g.facts,
            missing: (absent.filter(|_| first.is_none())).map(|m| m.reason.clone()),
            registry,
            asked: outdated.map(|(t, _)| *t),
            newer,
            audited: audit.map(|(t, report)| (*t, report.is_complete())),
            advisories,
            versions,
        })
    }
}
