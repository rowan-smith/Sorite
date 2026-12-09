//! Supporting files in the core: structured analysis of JSON, JSONC, YAML
//! and TOML documents (syntax and duplicate-key diagnostics, outline,
//! folding) without any language server, toolchain or AI.
//!
//! The analysis runs on its own worker ([`StructuredService`]); results
//! are applied only for the revision they describe. When a language
//! server serves the document (an extension may contribute one), the
//! server owns diagnostics, outline and folding and this stays quiet.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use ide_languages::lsp::lsp_types;
use ide_languages::lsp::semantic::Fold;
use ide_languages::structured::markdown::{
    Heading, LinkBase, MarkdownDoc, Preview, anchors_of_file, local_destination, render_preview,
};
use ide_languages::structured::schema::{SchemaDoc, SchemaProblem, SchemaSet, info_at};
use ide_languages::structured::{self, Analysis, Format, Limits, analyze};
use ide_schemas::{Association, SchemaRef};

use super::Ide;
use crate::documents::DocumentId;
use crate::documents::{DiagnosticsFreshness, DocumentDiagnostic, Severity};
use crate::semantics::{Folds, Outline, OutlineEntry};

/// Most files and folders proposed in a Markdown link.
const MAX_PATH_PROPOSALS: usize = 500;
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
    /// The document's schema and why, once decided.
    pub(crate) schema: Option<(Association, Result<Arc<SchemaSet>, String>)>,
    /// Schema problems of the analysis in `analysis`.
    pub(crate) schema_problems: Vec<SchemaProblem>,
}

/// A schema as loaded, or why it could not be.
type Loaded = Result<Arc<SchemaSet>, String>;
/// The outcome of a download, once it finished.
type DownloadResult = Arc<std::sync::Mutex<Option<Result<Vec<String>, String>>>>;

/// Loaded schemas, by reference (bounded).
#[derive(Debug, Default)]
pub(crate) struct SchemaCache {
    sets: HashMap<SchemaRef, (Option<std::time::SystemTime>, Loaded)>,
}

/// Schemas kept loaded.
const MAX_LOADED_SCHEMAS: usize = 32;
/// Largest local or cached schema file read.
const MAX_SCHEMA_BYTES: usize = 4 * 1024 * 1024;

/// A schema download running in the background.
#[derive(Debug)]
pub(crate) struct Download {
    pub(crate) url: String,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) result: DownloadResult,
}

/// What the status bar and hover say about a document's schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaStatus {
    /// Bundled schema name, URL or path.
    pub name: String,
    /// Why this schema applies.
    pub provenance: String,
    /// `None` when loaded; otherwise why it is not used.
    pub problem: Option<String>,
    /// A URL that can be downloaded (with the user's consent).
    pub downloadable: Option<String>,
    pub downloading: bool,
}

/// One completion proposal made by the core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredCompletion {
    pub label: String,
    pub insert: String,
    pub kind: lsp_types::CompletionItemKind,
    pub detail: Option<String>,
    pub documentation: Option<String>,
    pub deprecated: bool,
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
            schema: None,
            schema_problems: Vec::new(),
        });
        self.post_structured(id);
    }

    /// Post every document edited since the last poll.
    pub(crate) fn flush_structured(&mut self) {
        let ids: Vec<DocumentId> = std::mem::take(&mut self.structured_pending)
            .into_iter()
            .collect();
        for id in ids {
            self.post_structured(id);
        }
    }

    /// Decide the document's schema and load it (cached).
    fn decide_schema(&mut self, id: DocumentId) -> Option<Arc<SchemaSet>> {
        if !self.settings.schemas.enabled {
            if let Some(state) = self
                .documents
                .get_mut(&id)
                .and_then(|d| d.structured.as_mut())
            {
                state.schema = None;
            }
            return None;
        }
        let doc = self.documents.get(&id)?;
        let format = doc.structured.as_ref()?.format;
        let rope = doc.text.rope();
        let head_end = rope.len_chars().min(ide_schemas::associate_head_chars());
        let head = rope.slice(..head_end).to_string();
        let relative = match self.owner_root(&doc.path) {
            Some(w) => doc
                .path
                .strip_prefix(w.root())
                .unwrap_or(&doc.path)
                .to_path_buf(),
            None => doc.path.clone(),
        };
        let dir = doc
            .path
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_default();
        let association = self
            .schema_associations
            .associate(&relative, format, &head, &dir);
        let loaded = association.as_ref().map(|a| self.load_schema(&a.schema));
        let schema = loaded.as_ref().and_then(|l| l.as_ref().ok().cloned());
        let state = self.documents.get_mut(&id)?.structured.as_mut()?;
        state.schema = association.zip(loaded);
        schema
    }

    fn load_schema(&mut self, reference: &SchemaRef) -> Result<Arc<SchemaSet>, String> {
        let stamp = match reference {
            SchemaRef::File(path) => std::fs::metadata(path).and_then(|m| m.modified()).ok(),
            _ => None,
        };
        if let Some((seen, loaded)) = self.schema_cache.sets.get(reference)
            && *seen == stamp
        {
            return loaded.clone();
        }
        let loaded = self.read_schema(reference).map(Arc::new);
        if self.schema_cache.sets.len() >= MAX_LOADED_SCHEMAS {
            self.schema_cache.sets.clear();
        }
        self.schema_cache
            .sets
            .insert(reference.clone(), (stamp, loaded.clone()));
        loaded
    }

    fn read_schema(&self, reference: &SchemaRef) -> Result<SchemaSet, String> {
        match reference {
            SchemaRef::Bundled(id) => {
                let b = ide_schemas::bundled::find(id)
                    .ok_or_else(|| format!("no built-in schema `{id}`"))?;
                Ok(SchemaSet {
                    main: SchemaDoc {
                        id: b.base_url().to_owned(),
                        root: b.value(),
                    },
                    others: Vec::new(),
                })
            }
            SchemaRef::File(path) => {
                let inside = self.roots.iter().any(|w| {
                    crate::workspace::canonicalize(path).is_ok_and(|p| p.starts_with(w.root()))
                });
                if !inside {
                    return Err(format!(
                        "{} is outside the workspace folders",
                        path.display()
                    ));
                }
                let meta =
                    std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
                if meta.len() > MAX_SCHEMA_BYTES as u64 {
                    return Err(format!(
                        "{} is larger than {} MiB",
                        path.display(),
                        MAX_SCHEMA_BYTES >> 20
                    ));
                }
                let text = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
                let root: serde_json::Value = serde_json::from_slice(&text)
                    .map_err(|e| format!("{} is not JSON: {e}", path.display()))?;
                Ok(SchemaSet {
                    main: SchemaDoc {
                        id: format!("file://{}", path.display()),
                        root: Arc::new(root),
                    },
                    others: Vec::new(),
                })
            }
            SchemaRef::Url(url) => {
                ide_schemas::fetch::check_url(url).map_err(|e| e.to_string())?;
                let cache = self.paths.schema_cache();
                let root = ide_schemas::fetch::cached(&cache, url, MAX_SCHEMA_BYTES)
                    .ok_or_else(|| "not downloaded".to_owned())?;
                // The schemas it references that were downloaded with it.
                let mut others = Vec::new();
                let mut stack = vec![(url.clone(), root.clone())];
                while let Some((base, value)) = stack.pop() {
                    if others.len() >= 16 {
                        break;
                    }
                    let base = value
                        .get("$id")
                        .and_then(serde_json::Value::as_str)
                        .map_or(base, str::to_owned);
                    for r in schema_refs(&value) {
                        let absolute = structured::schema::join_url(&base, &r);
                        let absolute = absolute.split('#').next().unwrap_or("").to_owned();
                        if absolute.is_empty()
                            || absolute == *url
                            || others.iter().any(|d: &SchemaDoc| d.id == absolute)
                        {
                            continue;
                        }
                        if let Some(b) = ide_schemas::bundled::find(&absolute) {
                            others.push(SchemaDoc {
                                id: absolute,
                                root: b.value(),
                            });
                        } else if let Some(v) =
                            ide_schemas::fetch::cached(&cache, &absolute, MAX_SCHEMA_BYTES)
                        {
                            others.push(SchemaDoc {
                                id: absolute.clone(),
                                root: Arc::new(v.clone()),
                            });
                            stack.push((absolute, v));
                        }
                    }
                }
                Ok(SchemaSet {
                    main: SchemaDoc {
                        id: url.clone(),
                        root: Arc::new(root),
                    },
                    others,
                })
            }
        }
    }

    /// Send the current text for analysis (after an edit or a start).
    pub(crate) fn post_structured(&mut self, id: DocumentId) {
        let Some(doc) = self.documents.get_mut(&id) else {
            return;
        };
        if doc.structured.is_none() {
            return;
        }
        let schema = self.decide_schema(id);
        let links = self.link_base(id);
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
            schema,
            links,
        );
        state.skipped = !posted;
    }

    /// Where a Markdown document's relative links resolve: its folder,
    /// inside its workspace folder. `None` for other formats and for files
    /// outside the workspace (their links are not checked).
    fn link_base(&self, id: DocumentId) -> Option<LinkBase> {
        let doc = self.documents.get(&id)?;
        if doc.structured.as_ref()?.format != Format::Markdown {
            return None;
        }
        let root = self.owner_root(&doc.path)?.root().to_path_buf();
        let dir = doc.path.parent()?.to_path_buf();
        Some(LinkBase { dir, root })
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
            state.schema_problems = result.schema_problems;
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
        let state = doc.structured.as_ref().expect("structured");
        let mut problems: Vec<structured::Problem> = analysis.problems.clone();
        problems.extend(state.schema_problems.iter().map(|p| structured::Problem {
            range: p.range.clone(),
            severity: p.severity,
            message: p.message.clone(),
            code: p.code,
        }));
        if let Some((association, Err(why))) = &state.schema {
            let message = match &association.schema {
                SchemaRef::Url(url) if why == "not downloaded" => {
                    format!(
                        "Schema {url} is not downloaded: run \"Download Schema\" to check this file with it"
                    )
                }
                _ => format!("Schema {} is not used: {why}", association.reference),
            };
            problems.push(structured::Problem {
                range: 0..0,
                severity: structured::Severity::Info,
                message,
                code: "schema-unavailable",
            });
        }
        let converted: Vec<DocumentDiagnostic> = problems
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
        let doc = self.documents.get_mut(&id).expect("checked above");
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

    /// The analysis to answer a request at the current text: the stored
    /// one when it is current, else a fresh parse of a small text.
    fn current_analysis(&self, id: DocumentId) -> Option<(Format, Arc<Analysis>)> {
        if let Some((format, a)) = self.structured_analysis(id) {
            return Some((format, Arc::clone(a)));
        }
        let doc = self.documents.get(&id)?;
        let state = doc.structured.as_ref()?;
        if doc.text.len_bytes() > 1024 * 1024 {
            return state
                .analysis
                .as_ref()
                .map(|(_, a)| (state.format, Arc::clone(a)));
        }
        let text = doc.text.text();
        Some((
            state.format,
            Arc::new(analyze(state.format, &text, Limits::default())),
        ))
    }

    fn loaded_schema(&self, id: DocumentId) -> Option<Arc<SchemaSet>> {
        match &self.documents.get(&id)?.structured.as_ref()?.schema {
            Some((_, Ok(set))) => Some(Arc::clone(set)),
            _ => None,
        }
    }

    /// Proposals at the caret, with the number of chars typed before it
    /// that they replace: schema keys and values, and in Markdown link
    /// paths and heading anchors. `None` when the core does not serve the
    /// document or has nothing to offer there.
    pub fn structured_completions(
        &self,
        id: DocumentId,
    ) -> Option<(usize, bool, Vec<StructuredCompletion>)> {
        if !self.serves_structure(id) {
            return None;
        }
        let (format, analysis) = self.current_analysis(id)?;
        let doc = self.documents.get(&id)?;
        let caret = doc.selection.head.min(doc.text.len_chars());
        let (format, from) = match format {
            Format::Markdown => {
                let markdown = analysis.markdown.as_ref()?;
                match markdown.front_matter {
                    Some(front) if front.content().contains(&caret) || front.content.1 == caret => {
                        (front.format, front.content.0)
                    }
                    _ => return self.markdown_link_completions(id, markdown, caret),
                }
            }
            other => {
                let first_line = doc.text.char_to_line(caret).saturating_sub(4000);
                (other, doc.text.line_to_char(first_line))
            }
        };
        let set = self.loaded_schema(id)?;
        let before = doc.text.rope().slice(from..caret).to_string();
        let ctx = structured::context::context(format, &before, Some(&analysis))?;
        let after_quote = ctx.in_quotes && doc.text.char_at(caret) == Some('"');
        let items = structured::context::proposals(format, &set, &ctx, Some(&analysis))
            .into_iter()
            .map(|p| StructuredCompletion {
                label: p.label.trim_matches('"').to_owned(),
                insert: p.insert,
                kind: if p.property {
                    lsp_types::CompletionItemKind::PROPERTY
                } else {
                    lsp_types::CompletionItemKind::VALUE
                },
                detail: p.detail,
                documentation: p.documentation,
                deprecated: p.deprecated,
            })
            .collect();
        Some((ctx.typed, after_quote, items))
    }

    /// Paths and anchors inside a Markdown link destination (`](` up to
    /// the caret): files and folders next to the document (bounded, inside
    /// its workspace folder), headings of this file after `#`, and
    /// headings of another Markdown file after `file.md#`.
    fn markdown_link_completions(
        &self,
        id: DocumentId,
        markdown: &MarkdownDoc,
        caret: usize,
    ) -> Option<(usize, bool, Vec<StructuredCompletion>)> {
        let doc = self.documents.get(&id)?;
        let line_start = doc.text.line_to_char(doc.text.char_to_line(caret));
        let line = doc.text.slice_to_string(line_start..caret);
        let dest = &line[line.rfind("](")? + 2..];
        if dest.contains([' ', ')', '<']) || local_destination(dest).is_none() {
            return None;
        }
        let anchor_item = |h: &Heading| StructuredCompletion {
            label: h.anchor.clone(),
            insert: h.anchor.clone(),
            kind: lsp_types::CompletionItemKind::REFERENCE,
            detail: Some(format!("{} {}", "#".repeat(usize::from(h.level)), h.text)),
            documentation: None,
            deprecated: false,
        };
        if let Some((path, fragment)) = dest.split_once('#') {
            let typed = fragment.chars().count();
            let items: Vec<StructuredCompletion> = if path.is_empty() {
                markdown.headings.iter().map(anchor_item).collect()
            } else {
                let base = self.link_base(id)?;
                let (path, _) = local_destination(path)?;
                let target = base.resolve(&path)?;
                anchors_of_file(&target)?.iter().map(anchor_item).collect()
            };
            return Some((typed, false, items));
        }
        let base = self.link_base(id)?;
        let (folder, typed_text) = match dest.rfind('/') {
            Some(i) => (&dest[..=i], &dest[i + 1..]),
            None => ("", dest),
        };
        let dir = if folder.is_empty() {
            base.dir.clone()
        } else {
            base.resolve(&local_destination(folder)?.0)?
        };
        let mut items = Vec::new();
        for entry in std::fs::read_dir(&dir)
            .ok()?
            .flatten()
            .take(MAX_PATH_PROPOSALS)
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            let folder = entry.file_type().is_ok_and(|t| t.is_dir());
            let insert = name.replace(' ', "%20");
            items.push(StructuredCompletion {
                label: name,
                insert: if folder { format!("{insert}/") } else { insert },
                kind: if folder {
                    lsp_types::CompletionItemKind::FOLDER
                } else {
                    lsp_types::CompletionItemKind::FILE
                },
                detail: None,
                documentation: None,
                deprecated: false,
            });
        }
        items.sort_by(|a, b| {
            (a.kind != lsp_types::CompletionItemKind::FOLDER, &a.label)
                .cmp(&(b.kind != lsp_types::CompletionItemKind::FOLDER, &b.label))
        });
        Some((typed_text.chars().count(), false, items))
    }

    /// A safe HTML preview of a Markdown document (see
    /// [`structured::markdown::render_preview`]), with the revision it
    /// shows. Works whether or not a language server serves the file.
    pub fn markdown_preview(&self, id: DocumentId) -> Option<(u64, Preview)> {
        let doc = self.documents.get(&id)?;
        if doc.language.as_str() != ide_languages::formats::ids::MARKDOWN {
            return None;
        }
        Some((doc.revision().0, render_preview(&doc.text.text())))
    }

    /// Follow a Markdown link destination written in document `id`: a
    /// heading of this file, or a file inside the workspace folder (at
    /// the heading its fragment names). Web links are not opened.
    pub fn follow_markdown_link(
        &mut self,
        id: DocumentId,
        dest: &str,
    ) -> Result<Vec<crate::IdeEvent>, String> {
        let mut events = Vec::new();
        let (path, fragment) = local_destination(dest).ok_or_else(|| {
            format!("{dest} is not a local link; Sorite does not open web links from Markdown")
        })?;
        let heading_line = |headings: &[Heading], fragment: &str| {
            let wanted = fragment.to_lowercase();
            headings
                .iter()
                .find(|h| h.anchor == wanted)
                .map(|h| h.line)
                .ok_or_else(|| format!("No heading with the anchor #{fragment}"))
        };
        if path.is_empty() {
            let fragment = fragment.unwrap_or_default();
            let (_, analysis) = self.current_analysis(id).ok_or("not a Markdown document")?;
            let markdown = analysis
                .markdown
                .as_ref()
                .ok_or("not a Markdown document")?;
            let line = heading_line(&markdown.headings, &fragment)?;
            let position = ide_text::Utf16Position {
                line: u32::try_from(line).unwrap_or(u32::MAX),
                character: 0,
            };
            self.reveal(id, position, &mut events);
            events.push(crate::IdeEvent::Navigate(id));
            return Ok(events);
        }
        let base = self
            .link_base(id)
            .ok_or("Links are followed only in files inside a workspace folder")?;
        let target = base
            .resolve(&path)
            .ok_or_else(|| format!("{path} is outside the workspace folder"))?;
        if target.is_dir() {
            return Err(format!("{path} is a folder"));
        }
        if !target.is_file() {
            return Err(format!("No file {path}"));
        }
        let line = match fragment.filter(|f| !f.is_empty()) {
            Some(fragment) => {
                let headings = anchors_of_file(&target)
                    .ok_or_else(|| format!("{path} is too large or unreadable"))?;
                heading_line(&headings, &fragment)?
            }
            None => 0,
        };
        let position = ide_text::Utf16Position {
            line: u32::try_from(line).unwrap_or(u32::MAX),
            character: 0,
        };
        self.go_to_path(&target, position, &mut events);
        Ok(events)
    }

    /// The link destination under `offset` in a Markdown document the
    /// core serves.
    pub fn markdown_link_at(&self, id: DocumentId, offset: usize) -> Option<String> {
        if !self.serves_structure(id) {
            return None;
        }
        let (_, analysis) = self.current_analysis(id)?;
        let markdown = analysis.markdown.as_ref()?;
        markdown
            .links
            .iter()
            .find(|l| l.range.start <= offset && offset < l.range.end)
            .map(|l| l.dest.clone())
    }

    /// Markdown describing the value or key at `offset` from the schema.
    pub fn structured_hover(&self, id: DocumentId, offset: usize) -> Option<String> {
        if !self.serves_structure(id) {
            return None;
        }
        let set = self.loaded_schema(id)?;
        let (_, analysis) = self.current_analysis(id)?;
        let node = analysis.node_at(offset)?;
        let path = analysis.path_of(node);
        let info = info_at(&set, &path)?;
        let mut text = String::new();
        if let Some(title) = &info.title {
            text.push_str(&format!("**{title}**\n\n"));
        }
        if let Some(d) = &info.description {
            text.push_str(d);
            text.push_str("\n\n");
        }
        if !info.types.is_empty() {
            text.push_str(&format!("Type: `{}`", info.types.join(" | ")));
            if let Some(d) = &info.default {
                text.push_str(&format!(" · Default: `{d}`"));
            }
            text.push_str("\n\n");
        }
        if info.deprecated {
            text.push_str("*Deprecated.*\n\n");
        }
        if let Some(status) = self.schema_status(id) {
            text.push_str(&format!("Schema: {} ({})", status.name, status.provenance));
        }
        Some(text.trim_end().to_owned())
    }

    /// The document's schema and why it applies.
    pub fn schema_status(&self, id: DocumentId) -> Option<SchemaStatus> {
        let (association, loaded) = self
            .documents
            .get(&id)?
            .structured
            .as_ref()?
            .schema
            .as_ref()?;
        let name = match &association.schema {
            SchemaRef::Bundled(b) => {
                ide_schemas::bundled::find(b).map_or((*b).to_owned(), |b| b.name.to_owned())
            }
            SchemaRef::Url(url) => url.clone(),
            SchemaRef::File(path) => path.display().to_string(),
        };
        let downloadable = match (&association.schema, loaded) {
            (SchemaRef::Url(url), Err(_)) if ide_schemas::fetch::check_url(url).is_ok() => {
                Some(url.clone())
            }
            (SchemaRef::Url(url), Ok(_)) => Some(url.clone()),
            _ => None,
        };
        Some(SchemaStatus {
            name,
            provenance: association.provenance.describe(),
            problem: loaded.as_ref().err().cloned(),
            downloading: self
                .schema_download
                .as_ref()
                .is_some_and(|d| Some(&d.url) == downloadable.as_ref()),
            downloadable,
        })
    }

    /// Download (or refresh) the document's remote schema and the schemas
    /// it references. Only after the user confirmed in the host: the
    /// bridge passes `confirmed` from a native dialog.
    pub fn download_schema(&mut self, id: DocumentId, confirmed: bool) -> Result<String, String> {
        if !confirmed {
            return Err("downloading a schema needs your confirmation".into());
        }
        if self.schema_download.is_some() {
            return Err("a schema download is already running".into());
        }
        let url = self
            .schema_status(id)
            .and_then(|s| s.downloadable)
            .ok_or("this file has no schema to download")?;
        let cancel = Arc::new(AtomicBool::new(false));
        let result = Arc::new(std::sync::Mutex::new(None));
        let cache = self.paths.schema_cache();
        let waker = Arc::clone(&self.waker);
        let job = Download {
            url: url.clone(),
            cancel: Arc::clone(&cancel),
            result: Arc::clone(&result),
        };
        let target = url.clone();
        std::thread::Builder::new()
            .name("schema-download".into())
            .spawn(move || {
                let outcome = ide_schemas::fetch::download(
                    &target,
                    &cache,
                    ide_schemas::fetch::FetchLimits::default(),
                    &cancel,
                )
                .map_err(|e| e.to_string());
                *result.lock().unwrap_or_else(|e| e.into_inner()) = Some(outcome);
                waker();
            })
            .map_err(|e| e.to_string())?;
        self.schema_download = Some(job);
        Ok(url)
    }

    /// Cancel a running schema download.
    pub fn cancel_schema_download(&mut self) {
        if let Some(d) = &self.schema_download {
            d.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// Apply a finished download: reload schemas and recheck documents.
    pub(crate) fn schema_download_tick(&mut self, events: &mut Vec<crate::IdeEvent>) {
        let Some(job) = &self.schema_download else {
            return;
        };
        let Some(outcome) = job.result.lock().unwrap_or_else(|e| e.into_inner()).take() else {
            return;
        };
        let url = job.url.clone();
        self.schema_download = None;
        match outcome {
            Ok(stored) => {
                self.schema_cache.sets.clear();
                events.push(crate::IdeEvent::Notice(crate::Notice::Info(format!(
                    "Downloaded {} schema file{} from {url}",
                    stored.len(),
                    if stored.len() == 1 { "" } else { "s" }
                ))));
            }
            Err(why) => events.push(crate::IdeEvent::Notice(crate::Notice::Warning(format!(
                "Schema {url}: {why}"
            )))),
        }
        let ids: Vec<DocumentId> = self
            .documents
            .iter()
            .filter(|(_, d)| d.structured.is_some())
            .map(|(id, _)| *id)
            .collect();
        self.structured_pending.extend(ids);
        events.push(crate::IdeEvent::Changed);
    }
}

/// `$ref` values that point to other documents (bounded walk).
fn schema_refs(value: &serde_json::Value) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![value];
    let mut steps = 0;
    while let Some(v) = stack.pop() {
        steps += 1;
        if steps > 200_000 || out.len() > 64 {
            break;
        }
        match v {
            serde_json::Value::Object(map) => {
                if let Some(serde_json::Value::String(r)) = map.get("$ref")
                    && !r.starts_with('#')
                    && !out.contains(r)
                {
                    out.push(r.clone());
                }
                stack.extend(map.values());
            }
            serde_json::Value::Array(list) => stack.extend(list),
            _ => {}
        }
    }
    out
}
