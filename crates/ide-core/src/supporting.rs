//! Supporting files in the core: structured analysis of JSON, JSONC, YAML
//! and TOML documents (syntax and duplicate-key diagnostics, outline,
//! folding) without any language server, toolchain or AI.
//!
//! The analysis runs on its own worker ([`StructuredService`]); results
//! are applied only for the revision they describe. When a language
//! server serves the document (an extension may contribute one), the
//! server owns diagnostics, outline and folding and this stays quiet.

use std::sync::Arc;

use ide_languages::lsp::semantic::Fold;
use ide_languages::structured::{self, Analysis, Format};

use super::Ide;
use crate::documents::DocumentId;
use crate::documents::{DiagnosticsFreshness, DocumentDiagnostic, Severity};
use crate::semantics::{Folds, Outline, OutlineEntry};

/// Most folds produced from one analysis.
const MAX_FOLDS: usize = 5000;

/// Structured state of one open document.
#[derive(Debug, Clone)]
pub(crate) struct StructuredDoc {
    pub(crate) format: Format,
    /// The latest analysis and the revision it describes.
    pub(crate) analysis: Option<(u64, Arc<Analysis>)>,
    /// The text was too large to analyse.
    pub(crate) skipped: bool,
}

/// Outline and folding asked for while the analysis was running.
#[derive(Debug, Default)]
pub(crate) struct Wanted {
    pub(crate) outline: Option<DocumentId>,
    pub(crate) folds: Option<DocumentId>,
}

impl Ide {
    /// Start (or stop) structured analysis after a document's language
    /// was decided.
    pub(crate) fn start_structured(&mut self, id: DocumentId) {
        self.structured.close(id.0);
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        doc.structured = Format::for_language(doc.language.as_str()).map(|format| StructuredDoc {
            format,
            analysis: None,
            skipped: false,
        });
        self.post_structured(id);
    }

    /// Send the current text for analysis (after an edit or a start).
    pub(crate) fn post_structured(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        let Some(state) = &mut doc.structured else {
            return;
        };
        let posted = self.structured.post(
            id.0,
            state.format,
            doc.text.revision().0,
            doc.text.rope().clone(),
        );
        state.skipped = !posted;
    }

    /// The current analysis of a document, if it matches its revision.
    pub fn structured_analysis(&self, id: DocumentId) -> Option<(Format, &Arc<Analysis>)> {
        let doc = self.documents.get(&id)?;
        let state = doc.structured.as_ref()?;
        state
            .analysis
            .as_ref()
            .filter(|(revision, _)| *revision == doc.revision().0)
            .map(|(_, a)| (state.format, a))
    }

    /// True when the core (not a language server) answers structure
    /// requests for this document.
    pub(crate) fn serves_structure(&self, id: DocumentId) -> bool {
        self.documents
            .get(&id)
            .is_some_and(|d| d.structured.is_some() && d.service.is_none())
    }

    /// Take finished analyses. Returns `true` if anything visible changed.
    pub(crate) fn apply_structured_results(&mut self) -> bool {
        let mut changed = false;
        for result in self.structured.take_results() {
            let id = DocumentId(result.doc);
            let Some(doc) = self.documents.get_mut(&id) else {
                continue;
            };
            let Some(state) = &mut doc.structured else {
                continue;
            };
            if result.revision != doc.text.revision().0 || result.format != state.format {
                continue; // a newer text is on its way
            }
            state.analysis = Some((result.revision, Arc::clone(&result.analysis)));
            if doc.service.is_some() {
                continue;
            }
            changed |= self.structured_diagnostics(id, result.format, &result.analysis);
            if self.wanted.outline == Some(id) {
                self.wanted.outline = None;
                self.fill_structured_outline(id);
                changed = true;
            }
            if self.wanted.folds == Some(id) {
                self.wanted.folds = None;
                self.fill_structured_folds(id);
                changed = true;
            }
        }
        changed
    }

    fn structured_diagnostics(
        &mut self,
        id: DocumentId,
        format: Format,
        analysis: &Analysis,
    ) -> bool {
        let inspections = crate::inspections::Inspections::new(&self.settings.inspections);
        let Some(path) = self.documents.get(&id).map(|d| d.path.clone()) else {
            return false;
        };
        let relative = match self.owner_root(&path) {
            Some(w) => path.strip_prefix(w.root()).unwrap_or(&path).to_path_buf(),
            None => path,
        };
        let doc = self.documents.get_mut(&id).expect("checked above");
        let len = doc.text.len_chars();
        let source = format.source();
        let converted: Vec<DocumentDiagnostic> = analysis
            .problems
            .iter()
            .filter_map(|p| {
                let severity = match p.severity {
                    structured::Severity::Error => Severity::Error,
                    structured::Severity::Warning => Severity::Warning,
                    structured::Severity::Info => Severity::Information,
                };
                let severity =
                    inspections.severity(severity, Some(source), Some(p.code), &relative)?;
                let start = p.range.start.min(len);
                Some(DocumentDiagnostic {
                    range: start..p.range.end.clamp(start, len),
                    severity,
                    message: p.message.clone(),
                    source: Some(source.to_owned()),
                    code: Some(p.code.to_owned()),
                })
            })
            .collect();
        let unchanged = doc.diagnostics == converted;
        doc.diagnostics = converted;
        doc.diagnostics_freshness = DiagnosticsFreshness::Versioned {
            version: doc.lsp_version(),
            mapped: false,
        };
        !unchanged
    }

    /// Answer an outline request from the analysis (now, or when it
    /// arrives). Returns `false` if the core does not serve this document.
    pub(crate) fn request_structured_outline(&mut self, id: DocumentId) -> bool {
        if !self.serves_structure(id) {
            return false;
        }
        if self.structured_analysis(id).is_some() {
            self.fill_structured_outline(id);
        } else {
            self.wanted.outline = Some(id);
        }
        true
    }

    pub(crate) fn request_structured_folds(&mut self, id: DocumentId) -> bool {
        if !self.serves_structure(id) {
            return false;
        }
        if self.structured_analysis(id).is_some() {
            self.fill_structured_folds(id);
        } else {
            self.wanted.folds = Some(id);
        }
        true
    }

    fn fill_structured_outline(&mut self, id: DocumentId) {
        let Some((_, analysis)) = self.structured_analysis(id) else {
            return;
        };
        let symbols = analysis.symbols();
        let truncated = symbols.len() >= structured::MAX_SYMBOLS || analysis.truncated;
        let entries = symbols
            .into_iter()
            .map(|s| OutlineEntry {
                name: s.name,
                detail: s.detail,
                kind: s.kind,
                range: s.range,
                selection: s.selection,
                depth: s.depth,
            })
            .collect();
        let revision = self.documents[&id].revision();
        self.semantic_set_outline(Outline {
            doc: id,
            revision,
            entries,
            truncated,
        });
    }

    fn fill_structured_folds(&mut self, id: DocumentId) {
        let Some((_, analysis)) = self.structured_analysis(id) else {
            return;
        };
        let doc = &self.documents[&id];
        let text = &doc.text;
        let len = text.len_chars();
        let mut folds: Vec<Fold> = analysis
            .folds()
            .into_iter()
            .filter_map(|range| {
                let start_line = text.char_to_line(range.start.min(len));
                let end = range.end.min(len);
                let mut end_line =
                    text.char_to_line(end.saturating_sub(1).max(range.start.min(len)));
                // A closing bracket alone on its line stays visible.
                let line_start = text.line_to_char(end_line);
                let before: String = text
                    .rope()
                    .slice(line_start..end.max(line_start))
                    .to_string();
                if matches!(before.trim(), "}" | "]" | "}," | "],") {
                    end_line = end_line.saturating_sub(1);
                }
                (end_line > start_line).then(|| Fold {
                    start_line: u32::try_from(start_line).unwrap_or(u32::MAX),
                    end_line: u32::try_from(end_line).unwrap_or(u32::MAX),
                    kind: None,
                })
            })
            .take(MAX_FOLDS)
            .collect();
        folds.sort_by_key(|f| (f.start_line, std::cmp::Reverse(f.end_line)));
        folds.dedup_by_key(|f| f.start_line);
        let revision = doc.revision();
        self.semantic_set_folds(Folds {
            doc: id,
            revision,
            folds,
        });
    }
}
