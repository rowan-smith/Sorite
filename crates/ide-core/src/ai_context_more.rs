//! More context sources for Phase 3 036 (owner review, 2026-12-15):
//! version-control annotation, definitions and references, symbol and
//! project documentation, and manifest, lockfile and dependency structure.
//!
//! Like the other sources ([`crate::ai_context_sources`]) each one reads
//! state the core already holds: what a language server answered for a
//! definition, reference or hover request the person made, the gutter's
//! annotation, the Markdown pages of the open folders and the dependency
//! graph a language provider read. Nothing is run, fetched or asked of a
//! server for them, and the core interprets no language: it passes on
//! what the providers and servers produced. Every path is shared only
//! when [`Ide::share_path`] allows it (others are counted, not named),
//! every list is bounded, and each item carries the revision it was read
//! at, so a stale bundle is recognised.

use std::fmt::Write as _;

use ide_ai::host::{ContextItem, ContextRequest, HostError};

use crate::Ide;
use crate::ai_context_sources::{clip, time_label};
use crate::ai_host::wrong_source;

/// Line ranges of an annotation listed.
const MAX_ANNOTATION_RANGES: usize = 200;
/// Locations listed.
const MAX_LOCATIONS: usize = 100;
/// Characters of symbol documentation.
const MAX_SYMBOL_DOC: usize = 8 * 1024;
/// Pages listed when no page is named.
const MAX_PAGE_LIST: usize = 200;
/// Packages listed for a dependency graph.
const MAX_PACKAGES: usize = 200;
/// Unmatched dependencies, duplicates, cycles and notes listed, each.
const MAX_FINDINGS: usize = 30;

/// A stable fingerprint of `text`, for items without a revision of their
/// own.
fn fingerprint(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Ide {
    /// Context source `sorite.context.vcs_annotation`: which revision last
    /// changed each line of an open document, as consecutive line ranges
    /// (no email addresses).
    pub(crate) fn vcs_annotation_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::VcsAnnotation { document } = request else {
            return Err(wrong_source());
        };
        let id = crate::documents::DocumentId(*document);
        let doc = self
            .document(id)
            .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
        self.share_path(&doc.path)?;
        let annotation = match self.vcs_document_annotation(id) {
            Some(crate::vcs::history::AnnotationState::Ready(a)) => a,
            Some(crate::vcs::history::AnnotationState::Loading) => {
                return Err(HostError::Unavailable(
                    "the annotation is still loading".into(),
                ));
            }
            Some(crate::vcs::history::AnnotationState::Failed(reason)) => {
                return Err(HostError::Unavailable(format!(
                    "the annotation failed: {reason}"
                )));
            }
            None => {
                return Err(HostError::Unavailable(
                    "the document is not annotated; turn on Annotate first".into(),
                ));
            }
        };
        if annotation.revision != doc.revision().0 {
            return Err(HostError::Unavailable(
                "the annotation is for an earlier version of the document".into(),
            ));
        }
        let shown = self
            .shared_display(&doc.path)
            .unwrap_or_else(|| doc.file_name());
        let provider = self
            .vcs_owner(&annotation.repo_root)
            .map(|r| r.provider_label)
            .unwrap_or_else(|| annotation.provider.clone());
        let mut text = format!("annotation of {shown} (provider: {provider})\n");
        let mut ranges = 0usize;
        let mut start = 0usize;
        let lines = &annotation.lines;
        while start < lines.len() {
            let mut end = start;
            while end + 1 < lines.len() && lines[end + 1] == lines[start] {
                end += 1;
            }
            if ranges == MAX_ANNOTATION_RANGES {
                let _ = writeln!(text, "lines {}-{} not listed", start + 1, lines.len());
                break;
            }
            ranges += 1;
            let origin = match &lines[start] {
                crate::vcs::history::LineOrigin::Revision(n) => {
                    match annotation.revisions.get(*n as usize) {
                        Some(r) => format!(
                            "{} {} {} {}",
                            r.short_id,
                            time_label(r.time),
                            clip(&r.author, 60),
                            clip(&r.subject, 200)
                        ),
                        None => "unknown revision".into(),
                    }
                }
                crate::vcs::history::LineOrigin::Uncommitted => "not committed yet".into(),
                crate::vcs::history::LineOrigin::Unsaved => "not saved".into(),
            };
            let _ = writeln!(text, "lines {}-{}: {origin}", start + 1, end + 1);
            start = end + 1;
        }
        Ok(ContextItem {
            file_name: Some(format!("annotation of {}", doc.file_name())),
            path: None,
            language: "vcs-annotation".into(),
            text,
            revision: annotation.revision,
            lines: None,
        })
    }

    /// Context source `sorite.context.locations`: the definitions or
    /// references the person asked the language server for, as listed.
    pub(crate) fn locations_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Locations = request else {
            return Err(wrong_source());
        };
        let list = self.locations().ok_or_else(|| {
            HostError::Unavailable("no definitions or references list is open".into())
        })?;
        let kind = if list.references {
            "references"
        } else {
            "definitions"
        };
        let mut text = format!("{kind}: {}\n", clip(&list.title, 200));
        let mut listed = 0usize;
        let mut withheld = 0usize;
        for item in &list.items {
            let Some(shown) = self.shared_display(&item.path) else {
                withheld += 1;
                continue;
            };
            if listed == MAX_LOCATIONS {
                break;
            }
            listed += 1;
            let _ = write!(
                text,
                "{shown}:{}:{}",
                item.position.line + 1,
                item.position.character + 1
            );
            match &item.preview {
                Some(line) => {
                    let _ = writeln!(text, ": {}", clip(line.trim(), 300));
                }
                None => text.push('\n'),
            }
        }
        if listed == 0 {
            return Err(HostError::Unavailable(format!(
                "none of the {kind} may be shared"
            )));
        }
        let rest = list.items.len() - listed - withheld;
        if rest > 0 {
            let _ = writeln!(text, "({rest} more not listed)");
        }
        if withheld > 0 {
            let _ = writeln!(text, "({withheld} in files that are not shared)");
        }
        Ok(ContextItem {
            file_name: Some(kind.into()),
            path: None,
            language: "locations".into(),
            revision: fingerprint(&text),
            text,
            lines: None,
        })
    }

    /// Context source `sorite.context.symbol_documentation`: what the
    /// language server answered for the last hover, while its document
    /// may be shared.
    pub(crate) fn symbol_documentation_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::SymbolDocumentation = request else {
            return Err(wrong_source());
        };
        let hover = self
            .hover()
            .ok_or_else(|| HostError::Unavailable("no symbol documentation is shown".into()))?;
        let doc = self
            .document(hover.doc)
            .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
        self.share_path(&doc.path)?;
        let mut text = clip(hover.text.trim(), MAX_SYMBOL_DOC);
        text.push('\n');
        Ok(ContextItem {
            file_name: Some(format!("documentation from {}", doc.file_name())),
            path: None,
            language: "markdown".into(),
            revision: doc.revision().0,
            text,
            lines: None,
        })
    }

    /// Context source `sorite.context.project_documentation`: a Markdown
    /// page of the open folders (read like an attached file: inside the
    /// folders, bounded, shared only where allowed), or the list of
    /// pages.
    pub(crate) fn project_documentation_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::ProjectDocumentation { path } = request else {
            return Err(wrong_source());
        };
        if let Some(path) = path {
            if !crate::documentation::is_page(path) {
                return Err(HostError::Unavailable(
                    "only Markdown pages are documentation".into(),
                ));
            }
            let mut item = self.file_context(path)?;
            item.language = "markdown".into();
            return Ok(item);
        }
        if !self.file_list_ready() {
            return Err(HostError::Unavailable(
                "the folder's files have not been listed yet".into(),
            ));
        }
        let mut text = String::from("documentation pages:\n");
        let mut listed = 0usize;
        let mut more = 0usize;
        for page in self
            .listed_files()
            .iter()
            .filter(|p| crate::documentation::is_page(p))
        {
            let Some(shown) = self.shared_display(page) else {
                continue;
            };
            if listed == MAX_PAGE_LIST {
                more += 1;
                continue;
            }
            listed += 1;
            let _ = writeln!(text, "  {shown}");
        }
        if listed == 0 {
            return Err(HostError::Unavailable(
                "no documentation page may be shared".into(),
            ));
        }
        if more > 0 {
            let _ = writeln!(text, "  {more} more pages");
        }
        Ok(ContextItem {
            file_name: Some("documentation pages".into()),
            path: None,
            language: "documentation".into(),
            revision: fingerprint(&text),
            text,
            lines: None,
        })
    }

    /// Context source `sorite.context.dependencies`: a project's manifest
    /// and lockfile structure and its dependency graph, as its language
    /// provider read it (declared, locked or resolved), with what the
    /// shared analysis found.
    pub(crate) fn dependencies_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Dependencies { project } = request else {
            return Err(wrong_source());
        };
        let entry = self
            .dependency_projects()
            .into_iter()
            .find(|p| &p.id == project)
            .ok_or_else(|| HostError::Unavailable(format!("no project `{project}`")))?;
        self.share_path(&entry.root)?;
        let view = self.dependency_graph(project).ok_or_else(|| {
            HostError::Unavailable("the project's dependencies have not been read yet".into())
        })?;
        let graph = &view.graph;
        let root = self
            .shared_display(&entry.root)
            .filter(|r| !r.is_empty())
            .unwrap_or_else(|| ".".into());
        let mut text = format!(
            "dependencies of {project} ({}, {root}): {} as {}{}\n",
            entry.language,
            graph.packages.len(),
            graph.facts.label(),
            if entry.stale {
                "; a file changed since it was read"
            } else {
                ""
            }
        );
        text.push_str("files:\n");
        let mut withheld = 0usize;
        for (path, role) in &view.files {
            match self.shared_display(path) {
                Some(shown) => {
                    let role = match role {
                        ide_languages::dependencies::FileRole::Manifest => "manifest",
                        ide_languages::dependencies::FileRole::Lockfile => "lockfile",
                    };
                    let _ = writeln!(text, "  {shown} ({role})");
                }
                None => withheld += 1,
            }
        }
        if withheld > 0 {
            let _ = writeln!(text, "  ({withheld} files that are not shared)");
        }
        // Members first, then by depth from them, then by name.
        let mut order: Vec<usize> = (0..graph.packages.len()).collect();
        order.sort_by_key(|&i| {
            (
                view.analysis
                    .depth
                    .get(i)
                    .copied()
                    .flatten()
                    .unwrap_or(u32::MAX),
                graph.packages[i].name.clone(),
            )
        });
        text.push_str("packages (depth from the project's own packages):\n");
        for &i in order.iter().take(MAX_PACKAGES) {
            let p = &graph.packages[i];
            let origin = match &p.origin {
                ide_languages::dependencies::Origin::Member => "member".to_owned(),
                ide_languages::dependencies::Origin::Registry(name) => match name {
                    Some(name) => format!("registry {}", clip(name, 80)),
                    None => "registry".into(),
                },
                // Local folders and repository addresses are named only
                // by kind: they may hold private names.
                ide_languages::dependencies::Origin::Path(_) => "local folder".into(),
                ide_languages::dependencies::Origin::Git(_) => "git repository".into(),
                ide_languages::dependencies::Origin::Unknown => "origin not stated".into(),
            };
            let depth = view
                .analysis
                .depth
                .get(i)
                .copied()
                .flatten()
                .map_or("unreached".to_owned(), |d| d.to_string());
            let kinds: Vec<String> = view
                .dependents_of(i)
                .into_iter()
                .filter_map(|(edge, _)| graph.edges.get(edge))
                .map(|e| {
                    let mut k = e.kind.label().to_owned();
                    if let Some(req) = &e.requested {
                        let _ = write!(k, " {}", clip(req, 40));
                    }
                    k
                })
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .take(4)
                .collect();
            let _ = writeln!(
                text,
                "  {} {} [{origin}, depth {depth}]{}",
                clip(&p.name, 120),
                p.version.as_deref().map_or("(no version)", |v| v),
                if kinds.is_empty() {
                    String::new()
                } else {
                    format!(" requested as {}", kinds.join("; "))
                }
            );
        }
        if graph.packages.len() > MAX_PACKAGES || graph.truncated {
            text.push_str("  (more packages not listed)\n");
        }
        if !graph.missing.is_empty() {
            text.push_str("not matched to a package:\n");
            for m in graph.missing.iter().take(MAX_FINDINGS) {
                let _ = writeln!(
                    text,
                    "  {} {}: {}",
                    clip(&m.name, 120),
                    m.requested.as_deref().unwrap_or(""),
                    clip(&m.reason, 200)
                );
            }
        }
        if !view.analysis.duplicates.is_empty() {
            text.push_str("in more than one version:\n");
            for d in view.analysis.duplicates.iter().take(MAX_FINDINGS) {
                let versions: Vec<&str> = d
                    .packages
                    .iter()
                    .filter_map(|&i| graph.packages.get(i)?.version.as_deref())
                    .collect();
                let _ = writeln!(text, "  {}: {}", clip(&d.name, 120), versions.join(", "));
            }
        }
        if !view.analysis.cycles.is_empty() {
            text.push_str("cycles:\n");
            for c in view.analysis.cycles.iter().take(MAX_FINDINGS) {
                let names: Vec<&str> = c
                    .iter()
                    .filter_map(|&i| graph.packages.get(i).map(|p| p.name.as_str()))
                    .collect();
                let _ = writeln!(text, "  {}", names.join(" -> "));
            }
        }
        for note in graph.notes.iter().take(MAX_FINDINGS) {
            let _ = writeln!(text, "note: {}", clip(note, 300));
        }
        self.write_audit(&mut text, project);
        Ok(ContextItem {
            file_name: Some(format!("dependencies of {project}")),
            path: None,
            language: "dependency-graph".into(),
            revision: fingerprint(&text),
            text,
            lines: None,
        })
    }
}

impl Ide {
    /// The project's latest audit as the Dependencies view shows it: its
    /// outcome (never "clean" when packages went unchecked), its source,
    /// and advisories by severity. Observed by the audit tool, not by
    /// Sorite.
    fn write_audit(&self, text: &mut String, project: &str) {
        use crate::package_ops::{AuditStatus, PackageRunState};
        use ide_languages::packages::PackageAnswer;
        let Some(run) = self.latest_audit(project) else {
            text.push_str("vulnerability audit: none run this session\n");
            return;
        };
        let status = match run.audit_status() {
            Some(AuditStatus::Successful) => "complete",
            Some(AuditStatus::Incomplete) => "incomplete (some packages were not checked)",
            Some(AuditStatus::Unavailable) => "unavailable",
            Some(AuditStatus::Failed) | None => "failed",
        };
        let _ = writeln!(text, "vulnerability audit ({status}):");
        let report = match &run.state {
            PackageRunState::Answered(PackageAnswer::Audit(report)) => report,
            PackageRunState::Unavailable(why) | PackageRunState::Failed(why) => {
                let _ = writeln!(text, "  {}", clip(why, 300));
                return;
            }
            _ => return,
        };
        let _ = writeln!(text, "  source: {}", clip(&report.source, 200));
        let mut findings: Vec<_> = report.findings.iter().collect();
        findings.sort_by(|a, b| b.severity.cmp(&a.severity).then(a.package.cmp(&b.package)));
        for a in findings.iter().take(MAX_FINDINGS) {
            let _ = writeln!(
                text,
                "  {} {} {}: {:?} {}{}",
                clip(&a.package, 120),
                a.version.as_deref().unwrap_or("(version not stated)"),
                clip(&a.id, 60),
                a.severity,
                clip(&a.title, 200),
                a.fixed
                    .as_deref()
                    .map_or(String::new(), |f| format!(" (fixed in {})", clip(f, 40)))
            );
        }
        if report.findings.len() > MAX_FINDINGS {
            text.push_str("  (more advisories not listed)\n");
        }
        for u in report.unchecked.iter().take(MAX_FINDINGS) {
            let _ = writeln!(
                text,
                "  not checked: {}: {}",
                clip(&u.package, 120),
                clip(&u.reason, 200)
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fingerprints_follow_the_text() {
        assert_eq!(super::fingerprint("a"), super::fingerprint("a"));
        assert_ne!(super::fingerprint("a"), super::fingerprint("b"));
    }
}
