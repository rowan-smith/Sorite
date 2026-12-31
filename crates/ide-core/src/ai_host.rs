//! The editor core as host of the AI subsystem.
//!
//! `ide-ai` defines what it may ask ([`AiHost`]); the core answers from its
//! canonical state. The AI side receives plain data, never a file or
//! process handle, and every answer reflects the workspace trust and
//! sharing permission at the moment it is asked.

use std::path::Path;

use ide_ai::context::{excluded_by, fingerprint, ignored_reason};
use ide_ai::host::{AiHost, ContextItem, ContextRequest, HostError};
use ide_ai::permission::WorkspaceScope;

use crate::Ide;
use crate::documents::DocumentId;
use crate::trust::Permission;

/// The diagnostics context had nothing to list (not a failure).
pub(crate) const NO_PROBLEMS: &str = "there are no problems to share";

/// Bounds on what one context call returns.
pub(crate) const MAX_FILE_BYTES: u64 = 256 * 1024;
const DOCUMENT_WINDOW_LINES: u32 = 40;
const MAX_LISTED: usize = 200;
/// Lines either side of top-level code shared in place of a definition.
const TOP_LEVEL_LINES: u32 = 10;
const SYNTAX_LIMIT_BYTES: usize = 1024 * 1024;
/// Largest document parsed for the definition at the caret, on the
/// caller's thread (a fresh parse of this much is a few milliseconds).
const SYMBOL_PARSE_BYTES: usize = 256 * 1024;
/// The window shared for an inline suggestion.
const INLINE_LINES_BEFORE: usize = 40;
const INLINE_LINES_AFTER: usize = 10;

impl AiHost for Ide {
    fn ai_scope(&self) -> Option<WorkspaceScope> {
        let roots = self.roots();
        self.workspace().map(|w| WorkspaceScope {
            root: w.root().to_path_buf(),
            epoch: self.permission_epoch(),
            roots: if roots.len() > 1 {
                roots
                    .iter()
                    .map(|r| (r.label().to_owned(), r.root().to_path_buf()))
                    .collect()
            } else {
                Vec::new()
            },
        })
    }

    /// Some root allows sharing. Every item is still checked against the
    /// root that owns it ([`Ide::share_path`]).
    fn sharing_allowed(&self) -> Result<(), HostError> {
        let roots = self.roots();
        if roots.is_empty() {
            return Err(HostError::NoWorkspace);
        }
        let mut first_error = None;
        for root in roots {
            match self.authorize_in(Permission::ExternalSharing, root.root()) {
                Ok(_) => return Ok(()),
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        Err(HostError::Denied(first_error.unwrap_or_default()))
    }

    /// Answered by the registered context source the request names
    /// (PF-009); a source that is not registered answers nothing.
    fn ai_context(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        self.sharing_allowed()?;
        self.capabilities.fetch_context(self, request)
    }

    fn context_sources(&self) -> Vec<ide_ai::host::ContextSourceInfo> {
        self.capabilities.registry.context_sources()
    }

    fn ai_tools(&self) -> Vec<ide_ai::tools::ToolDef> {
        self.capabilities.registry.tools()
    }
}

/// Most predicted annotations shared.
const MAX_PREDICTED: usize = 40;

/// Identifies one paused state: suspend generation, thread and frame.
pub(crate) fn debugger_revision(suspend: u64, thread: Option<i64>, frame: Option<i64>) -> u64 {
    fingerprint(&format!("{suspend}:{thread:?}:{frame:?}"))
}

fn predicted_end(end: &ide_languages::predict::PredictEnd) -> String {
    use ide_languages::predict::PredictEnd;
    match end {
        PredictEnd::Returns { line, value } => format!(
            "returns{} at line {line}",
            value
                .as_deref()
                .map(|v| format!(" {v}"))
                .unwrap_or_default()
        ),
        PredictEnd::Fails { line, message } => format!("fails at line {line}: {message}"),
        PredictEnd::Unknown { line, reason } => format!("unknown after line {line}: {reason}"),
        PredictEnd::EndOfCode { line } => format!("reaches the end of the code at line {line}"),
        PredictEnd::Limit(reason) => format!("stopped at a limit: {reason}"),
    }
}

fn predicted_item(kind: &ide_languages::predict::PredictKind) -> String {
    use ide_languages::predict::PredictKind;
    match kind {
        PredictKind::Assigned { name, value } => format!("{name} = {value}"),
        PredictKind::Condition(value) => format!("condition is {value}"),
        PredictKind::Unreachable { last_line } => format!("skipped through line {last_line}"),
        PredictKind::Returns(value) => format!(
            "returns{}",
            value
                .as_deref()
                .map(|v| format!(" {v}"))
                .unwrap_or_default()
        ),
        PredictKind::Failure(message) => format!("fails: {message}"),
        PredictKind::Unknown(reason) => format!("unknown: {reason}"),
    }
}

fn line_number(zero_based: usize) -> u32 {
    u32::try_from(zero_based + 1).unwrap_or(u32::MAX)
}

/// Lines `first..=last` (1-based) of `text`.
/// Lines `first..=last` (1-based) of a document, copied from the rope
/// range only rather than the whole text.
fn rope_lines(text: &ide_text::Document, first: u32, last: u32) -> String {
    let lines = text.len_lines();
    let index = |line: u32| usize::try_from(line.saturating_sub(1)).unwrap_or(usize::MAX);
    let first = index(first).min(lines);
    let end = index(last).saturating_add(1).min(lines);
    if first >= end {
        return String::new();
    }
    let start = text.line_to_char(first);
    let stop = if end < lines {
        text.line_to_char(end)
    } else {
        text.len_chars()
    };
    text.slice_to_string(start..stop)
}

fn lines_of(text: &str, first: u32, last: u32) -> String {
    let skip = usize::try_from(first.saturating_sub(1)).unwrap_or(usize::MAX);
    let take = usize::try_from(last.saturating_sub(first) + 1).unwrap_or(usize::MAX);
    text.split_inclusive('\n').skip(skip).take(take).collect()
}

/// Size of a context request whose answer is a whole file: the file's
/// size, from its metadata (bounded by what one call returns).
impl Ide {
    pub(crate) fn file_estimate(&self, request: &ContextRequest) -> Option<u64> {
        let ContextRequest::File { path } = request else {
            return None;
        };
        std::fs::metadata(path)
            .ok()
            .map(|m| m.len().min(MAX_FILE_BYTES))
    }

    /// Requests answered from an open document: at most its length.
    pub(crate) fn document_estimate(&self, request: &ContextRequest) -> Option<u64> {
        let document = match request {
            ContextRequest::Selection { document }
            | ContextRequest::Document { document, .. }
            | ContextRequest::SymbolAt { document, .. }
            | ContextRequest::Caret { document, .. } => *document,
            _ => return None,
        };
        self.document(DocumentId(document))
            .map(|d| d.text.len_bytes() as u64)
    }

    /// Sources whose size is only known by reading them.
    pub(crate) fn no_estimate(&self, _: &ContextRequest) -> Option<u64> {
        None
    }
}

/// A request routed to a source that does not answer it.
pub(crate) fn wrong_source() -> HostError {
    HostError::Unavailable("this context source does not answer that request".into())
}

impl Ide {
    /// Context source `sorite.context.selection`.
    pub(crate) fn selection_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Selection { document } = request else {
            return Err(wrong_source());
        };
        let id = DocumentId(*document);
        let doc = self
            .document(id)
            .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
        self.share_path(&doc.path)?;
        let text = self
            .selected_text(id)
            .ok_or_else(|| HostError::Unavailable("select some text first".into()))?;
        let range = doc.selection.range();
        let first = doc.text.char_to_line(range.start);
        let last = doc
            .text
            .char_to_line(range.end.saturating_sub(1).max(range.start));
        Ok(ContextItem {
            file_name: Some(doc.file_name()),
            path: Some(doc.path.clone()),
            language: self.language_status(id).language,
            text,
            revision: doc.revision().0,
            lines: Some((line_number(first), line_number(last))),
        })
    }

    /// Context source `sorite.context.document`.
    pub(crate) fn document_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Document {
            document,
            around_line,
        } = request
        else {
            return Err(wrong_source());
        };
        let id = DocumentId(*document);
        let doc = self
            .document(id)
            .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
        self.share_path(&doc.path)?;
        let total = u32::try_from(doc.text.len_lines())
            .unwrap_or(u32::MAX)
            .max(1);
        let center = around_line
            .unwrap_or_else(|| line_number(doc.text.char_to_line(doc.selection.range().start)));
        let first = center.saturating_sub(DOCUMENT_WINDOW_LINES).max(1);
        let last = center.saturating_add(DOCUMENT_WINDOW_LINES).min(total);
        Ok(ContextItem {
            file_name: Some(doc.file_name()),
            path: Some(doc.path.clone()),
            language: self.language_status(id).language,
            text: rope_lines(&doc.text, first, last),
            revision: doc.revision().0,
            lines: Some((first, last)),
        })
    }

    /// Context source `sorite.context.symbol`.
    pub(crate) fn symbol_source(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        let ContextRequest::SymbolAt { document, line } = request else {
            return Err(wrong_source());
        };
        let id = DocumentId(*document);
        let doc = self
            .document(id)
            .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
        self.share_path(&doc.path)?;
        let status = self.language_status(id);
        // The language's grammar, whether or not the background
        // highlighter has parsed the document yet.
        let grammar = status
            .grammar
            .or_else(|| self.languages().detect(&doc.path).grammar)
            .ok_or_else(|| HostError::Unavailable("this language has no syntax tree".into()))?;
        // Parsing runs on the caller's thread: only documents small
        // enough to parse quickly are parsed (and copied); larger
        // ones get the lines around the caret, from the rope.
        if doc.text.len_bytes() > SYMBOL_PARSE_BYTES {
            let total = u32::try_from(doc.text.len_lines().max(1)).unwrap_or(u32::MAX);
            let line = (*line).clamp(1, total);
            let (first, last) = (
                line.saturating_sub(TOP_LEVEL_LINES).max(1),
                line.saturating_add(TOP_LEVEL_LINES).min(total),
            );
            return Ok(ContextItem {
                file_name: Some(doc.file_name()),
                path: Some(doc.path.clone()),
                language: status.language,
                text: rope_lines(&doc.text, first, last),
                revision: doc.revision().0,
                lines: Some((first, last)),
            });
        }
        let text = doc.text.text();
        // Top-level code (a script, C# top-level statements) has no
        // enclosing definition: the lines around it stand in.
        let (first, last) =
            ide_languages::syntax::enclosing_definition(grammar, &text, *line, SYNTAX_LIMIT_BYTES)
                .unwrap_or_else(|| {
                    let total = u32::try_from(text.lines().count().max(1)).unwrap_or(u32::MAX);
                    let line = (*line).clamp(1, total);
                    (
                        line.saturating_sub(TOP_LEVEL_LINES).max(1),
                        line.saturating_add(TOP_LEVEL_LINES).min(total),
                    )
                });
        Ok(ContextItem {
            file_name: Some(doc.file_name()),
            path: Some(doc.path.clone()),
            language: status.language,
            text: lines_of(&text, first, last),
            revision: doc.revision().0,
            lines: Some((first, last)),
        })
    }

    /// Context source `sorite.context.caret`.
    pub(crate) fn caret_source(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        let ContextRequest::Caret { document, offset } = request else {
            return Err(wrong_source());
        };
        let id = DocumentId(*document);
        let doc = self
            .document(id)
            .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
        self.share_path(&doc.path)?;
        if *offset > doc.text.len_chars() {
            return Err(HostError::Unavailable("the caret moved".into()));
        }
        let line = doc.text.char_to_line(*offset);
        let first = line.saturating_sub(INLINE_LINES_BEFORE);
        let last = (line + INLINE_LINES_AFTER).min(doc.text.len_lines().saturating_sub(1));
        let start = doc.text.line_to_char(first);
        let end = if last + 1 < doc.text.len_lines() {
            doc.text.line_to_char(last + 1)
        } else {
            doc.text.len_chars()
        };
        let mut text = doc.text.slice_to_string(start..*offset);
        text.push_str(ide_ai::inline::CURSOR_MARKER);
        text.push_str(&doc.text.slice_to_string(*offset..end));
        Ok(ContextItem {
            file_name: Some(doc.file_name()),
            path: Some(doc.path.clone()),
            language: self.language_status(id).language,
            text,
            revision: doc.revision().0,
            lines: Some((line_number(first), line_number(last))),
        })
    }

    /// Context source `sorite.context.file`.
    pub(crate) fn file_source(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        let ContextRequest::File { path } = request else {
            return Err(wrong_source());
        };
        self.file_context(path)
    }

    /// Context source `sorite.context.diagnostics`.
    pub(crate) fn diagnostics_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Diagnostics { document } = request else {
            return Err(wrong_source());
        };
        self.diagnostics_context(*document)
    }

    /// Context source `sorite.context.search`.
    pub(crate) fn search_source(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        let ContextRequest::SearchResults = request else {
            return Err(wrong_source());
        };
        self.search_context()
    }

    /// Context source `sorite.context.debugger`.
    pub(crate) fn debugger_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::DebugSnapshot = request else {
            return Err(wrong_source());
        };
        self.debugger_context()
    }

    /// Context source `sorite.context.task_result`.
    pub(crate) fn task_result_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::TaskResult { run } = request else {
            return Err(wrong_source());
        };
        let snapshot = self
            .task_result_snapshot(crate::tasks::RunId(*run))
            .ok_or_else(|| HostError::Unavailable("that task run is gone".into()))?;
        if !self.roots().iter().any(|w| w.root() == snapshot.workspace) {
            return Err(HostError::Unavailable(
                "the task ran in another folder".into(),
            ));
        }
        if let Some(cwd) = &snapshot.cwd {
            self.share_path(cwd)?;
        }
        Ok(ContextItem {
            file_name: Some(format!("task: {}", snapshot.task)),
            path: None,
            language: "task-result".into(),
            text: snapshot.to_text(),
            revision: *run,
            lines: None,
        })
    }

    /// Context source `sorite.context.projects`.
    pub(crate) fn projects_source(
        &self,
        request: &ContextRequest,
    ) -> Result<ContextItem, HostError> {
        let ContextRequest::Projects = request else {
            return Err(wrong_source());
        };
        let model = self.project_model();
        if model.freshness != crate::project_model::Freshness::Ready {
            return Err(HostError::Unavailable(
                "projects have not been discovered yet".into(),
            ));
        }
        Ok(ContextItem {
            file_name: Some("projects".into()),
            path: None,
            language: "project-graph".into(),
            text: self.project_graph_text(&model, None, &[], true),
            revision: self.permission_epoch(),
            lines: None,
        })
    }

    /// Whether content at `path` may be shared: inside the open folder and
    /// the nearest sharing decision for it (a restricted nested folder
    /// included) allows it.
    ///
    /// This is the one outbound path policy: chat, inline, attached files,
    /// diagnostics, search results, task results and agent tools all ask
    /// it. Built-in ignored and secret-file names are refused, and so is
    /// anything the user's `[ai] exclude` patterns match, whichever way the
    /// path is spelled (both rules compare names case-insensitively).
    pub(crate) fn share_path(&self, path: &Path) -> Result<(), HostError> {
        // Decided by the root that owns the path only: another root's
        // decision never shares it.
        if self.roots().is_empty() {
            return Err(HostError::NoWorkspace);
        }
        self.authorize_in(Permission::ExternalSharing, path)
            .map_err(HostError::Denied)?;
        self.scope_check_for(Permission::ExternalSharing, path)
            .ok_or(HostError::NoWorkspace)?
            .allows_path(path)
            .map_err(HostError::Denied)?;
        // Also where an open folder holds one of the personal folders.
        self.not_personal(path)?;
        let Some(relative) = self.relative_in_root(path) else {
            return Ok(());
        };
        if let Some(reason) = self.ai_exclusion(&relative) {
            return Err(HostError::Unavailable(reason));
        }
        // The shared ignore rules (every version control provider's): an
        // ignored file is not shared unless `[ai] include_ignored` names
        // it. Checked after the rules above, so the grant can never let
        // through what they refuse.
        if self.exclusions().status(path, path.is_dir()).ignored() {
            let granted = self
                .settings()
                .ai
                .as_ref()
                .is_some_and(|ai| excluded_by(&ai.include_ignored, &relative).is_some());
            if !granted {
                return Err(HostError::Unavailable(
                    "ignored by version control (allow it with `[ai] include_ignored`)".into(),
                ));
            }
        }
        Ok(())
    }

    /// Why a workspace-relative path is excluded from AI by name: the
    /// built-in rules, then the user's `[ai] exclude` patterns.
    pub(crate) fn ai_exclusion(&self, relative: &str) -> Option<String> {
        if let Some(reason) = ignored_reason(relative) {
            return Some(reason.into());
        }
        let patterns = self
            .settings()
            .ai
            .as_ref()
            .map_or(&[][..], |ai| ai.exclude.as_slice());
        excluded_by(patterns, relative)
            .map(|pattern| format!("excluded from AI by the `{pattern}` setting"))
    }

    /// The path inside the root that owns it, with `/` separators.
    pub(crate) fn relative_in_root(&self, path: &Path) -> Option<String> {
        let root = self.owner_root(path)?.root();
        let relative = path.strip_prefix(root).ok()?;
        Some(
            relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
        )
    }

    /// Display form of a path inside the workspace: relative to its root,
    /// after the root's label when several roots are open.
    pub(crate) fn relative_display(&self, path: &Path) -> Option<String> {
        let relative = self.relative_in_root(path)?;
        if self.roots().len() > 1 {
            let label = self.owner_root(path)?.label();
            Some(if relative.is_empty() {
                label.to_owned()
            } else {
                format!("{label}/{relative}")
            })
        } else {
            Some(relative)
        }
    }

    /// An attached file, read through the workspace-anchored reader: the
    /// path is resolved lexically inside the workspace, no component may
    /// be a link, only regular files are read and at most
    /// `MAX_FILE_BYTES` bytes. Ignored and secret files are refused before
    /// anything is opened. An open document at that path is shared as
    /// edited, with its revision.
    pub(crate) fn file_context(&self, path: &Path) -> Result<ContextItem, HostError> {
        // The root that owns the path (lexically; the reader never follows
        // links out of it). A relative path is inside the primary root, or
        // inside the root whose label it starts with when several are open.
        if self.roots().is_empty() {
            return Err(HostError::NoWorkspace);
        }
        let (root, path) = if path.is_absolute() {
            let (root, path) = self
                .owner_root_respelled(path)
                .map(|(w, path)| (w.root().to_path_buf(), path))
                .ok_or_else(|| HostError::Unavailable("outside the workspace".into()))?;
            (root, path)
        } else {
            let labelled = path
                .components()
                .next()
                .and_then(|c| c.as_os_str().to_str())
                .filter(|_| self.roots().len() > 1)
                .and_then(|label| self.root_by_label(label));
            match labelled {
                Some(w) => (
                    w.root().to_path_buf(),
                    path.components().skip(1).collect::<std::path::PathBuf>(),
                ),
                None => (self.roots()[0].root().to_path_buf(), path.to_path_buf()),
            }
        };
        let path = path.as_path();
        let files = crate::workspace_fs::WorkspaceFs::open(&root)
            .map_err(|e| HostError::Unavailable(format!("the folder cannot be read: {e}")))?;
        let rel = files
            .relative(path)
            .map_err(|_| HostError::Unavailable("outside the workspace".into()))?;
        let shown = rel.display();
        if let Some(reason) = self.ai_exclusion(&shown) {
            return Err(HostError::Unavailable(reason));
        }
        let inside = files.join(&rel);
        self.share_path(&inside)?;
        let unavailable = |e: crate::workspace_fs::AccessError| match e {
            crate::workspace_fs::AccessError::Link => HostError::Unavailable(
                "a link, which is never followed (it could lead outside the workspace)".into(),
            ),
            crate::workspace_fs::AccessError::NotFound => {
                HostError::Unavailable("the file does not exist".into())
            }
            crate::workspace_fs::AccessError::TooLarge { .. } => {
                HostError::Unavailable(format!("larger than {} KiB", MAX_FILE_BYTES / 1024))
            }
            other => HostError::Unavailable(format!("cannot read the file: {other}")),
        };
        // An open document is shared as edited, but only under the exact
        // path it was opened with (documents hold canonical paths), and
        // only while that path is still reachable without links: a buffer
        // is never shared under an alias, nor once its file became a link.
        // One only an analysis lease holds has no edits: it is read as the
        // closed file it is, so a lease that starts or ends between a read
        // and a proposal changes no revision (P4-034B).
        if let Some(doc) = self.editor_documents().find(|d| d.path == inside) {
            files.check_file(&rel).map_err(unavailable)?;
            // The same bound as a file read from disk, checked before the
            // buffer is copied.
            if doc.text.len_bytes() as u64 > MAX_FILE_BYTES {
                return Err(HostError::Unavailable(format!(
                    "larger than {} KiB",
                    MAX_FILE_BYTES / 1024
                )));
            }
            return Ok(ContextItem {
                file_name: Some(doc.file_name()),
                path: Some(inside),
                language: self.language_status(doc.id).language,
                text: doc.text.text(),
                revision: doc.revision().0,
                lines: None,
            });
        }
        let limit = usize::try_from(MAX_FILE_BYTES).unwrap_or(usize::MAX);
        let bytes = files.read(&rel, limit, &|| false).map_err(unavailable)?;
        let text = String::from_utf8(bytes)
            .map_err(|_| HostError::Unavailable("not a text file".into()))?;
        Ok(ContextItem {
            file_name: rel.file_name().map(|n| n.to_string_lossy().into_owned()),
            path: Some(inside.clone()),
            language: self.languages().detect(&inside).id.as_str().to_owned(),
            revision: fingerprint(&text),
            text,
            lines: None,
        })
    }

    fn diagnostics_context(&self, document: Option<u64>) -> Result<ContextItem, HostError> {
        use std::fmt::Write as _;
        let target = document.map(DocumentId);
        if let Some(id) = target
            && self.document(id).is_none()
        {
            return Err(HostError::Unavailable("the document is closed".into()));
        }
        let mut text = String::new();
        let mut listed = 0usize;
        let mut skipped = 0usize;
        for file in self.problems() {
            if target.is_some() && file.open != target {
                continue;
            }
            let Some(shown) = self.relative_display(&file.path) else {
                continue;
            };
            if ignored_reason(&shown).is_some() || self.share_path(&file.path).is_err() {
                continue;
            }
            for problem in &file.problems {
                if listed >= MAX_LISTED {
                    skipped += 1;
                    continue;
                }
                listed += 1;
                let _ = writeln!(
                    text,
                    "{shown}:{}:{} {:?}: {}{}",
                    problem.position.line + 1,
                    problem.position.character + 1,
                    problem.severity,
                    problem.message,
                    problem
                        .source
                        .as_deref()
                        .map(|s| format!(" ({s})"))
                        .unwrap_or_default()
                );
            }
        }
        if listed == 0 {
            return Err(HostError::Unavailable(NO_PROBLEMS.into()));
        }
        if skipped > 0 {
            let _ = writeln!(text, "({skipped} more problems not listed)");
        }
        let name = match target.and_then(|id| self.document(id)) {
            Some(doc) => format!("problems in {}", doc.file_name()),
            None => "problems".into(),
        };
        Ok(ContextItem {
            file_name: Some(name),
            path: None,
            language: "diagnostics".into(),
            revision: fingerprint(&text),
            text,
            lines: None,
        })
    }

    fn search_context(&self) -> Result<ContextItem, HostError> {
        use std::fmt::Write as _;
        let crate::search::SearchState::Done(results) = self.search_state() else {
            return Err(HostError::Unavailable(
                "there are no Find in Files results".into(),
            ));
        };
        let mut text = String::new();
        let mut listed = 0usize;
        for hit in &results.hits {
            let Some(shown) = self.relative_display(&hit.path) else {
                continue;
            };
            if ignored_reason(&shown).is_some()
                || listed >= MAX_LISTED
                || self.share_path(&hit.path).is_err()
            {
                continue;
            }
            listed += 1;
            let _ = writeln!(text, "{shown}:{}: {}", hit.line + 1, hit.preview.trim());
        }
        if listed == 0 {
            return Err(HostError::Unavailable(
                "the search found nothing to share".into(),
            ));
        }
        if results.hits.len() > listed {
            let _ = writeln!(
                text,
                "({} more matches not listed)",
                results.hits.len() - listed
            );
        }
        Ok(ContextItem {
            file_name: Some("search results".into()),
            path: None,
            language: "search-results".into(),
            revision: fingerprint(&text),
            text,
            lines: None,
        })
    }

    /// The paused debugger's frames and the values read without running
    /// debuggee code. The service only asks after the user allowed
    /// sharing debugger state.
    fn debugger_context(&self) -> Result<ContextItem, HostError> {
        use std::fmt::Write as _;
        let (snapshot, _) = self
            .debug_snapshot()
            .ok_or_else(|| HostError::Unavailable("the debugger is not paused".into()))?;
        let mut text = String::new();
        let _ = writeln!(
            text,
            "Observed (reported by the debug adapter while paused; suspend {}):",
            snapshot.suspend
        );
        let _ = writeln!(
            text,
            "Stopped: {}{}",
            snapshot.stop.reason,
            snapshot
                .stop
                .description
                .as_deref()
                .map(|d| format!(" ({d})"))
                .unwrap_or_default()
        );
        for frame in snapshot.frames.iter().take(MAX_LISTED) {
            let place = match frame.path.as_deref() {
                Some(path) => self
                    .relative_display(path)
                    .unwrap_or_else(|| "(outside the workspace)".into()),
                None => frame
                    .source_name
                    .clone()
                    .unwrap_or_else(|| "(no source)".into()),
            };
            let selected = if Some(frame.id) == snapshot.selected_frame {
                " <- selected"
            } else {
                ""
            };
            let _ = writeln!(text, "  at {} {place}:{}{selected}", frame.name, frame.line);
        }
        let mut hidden = 0;
        for value in &snapshot.values {
            if !value.safe_inspection {
                hidden += 1;
                continue;
            }
            let _ = writeln!(
                text,
                "  {}{} = {}",
                value.name,
                value
                    .type_name
                    .as_deref()
                    .map(|t| format!(": {t}"))
                    .unwrap_or_default(),
                value.value
            );
        }
        if hidden > 0 {
            let _ = writeln!(
                text,
                "  ({hidden} values that may run code are not included)"
            );
        }
        match self.prediction() {
            crate::prediction::PredictionView::Ready { path, result } => {
                let shown = self
                    .relative_display(path)
                    .unwrap_or_else(|| "(outside the workspace)".into());
                let _ = writeln!(
                    text,
                    "\nPredicted (computed by Sorite from the source and the observed values; \
                     deterministic, not observed):"
                );
                let _ = writeln!(text, "  in {shown}: {}", predicted_end(&result.end));
                for item in result.items.iter().take(MAX_PREDICTED) {
                    let _ = writeln!(text, "  line {}: {}", item.line, predicted_item(&item.kind));
                }
                for assumption in &result.assumptions {
                    let _ = writeln!(text, "  assumes: {assumption}");
                }
            }
            crate::prediction::PredictionView::Unavailable(reason) => {
                let _ = writeln!(text, "\nNo prediction: {reason}");
            }
            _ => {}
        }
        Ok(ContextItem {
            file_name: Some("debugger".into()),
            path: None,
            language: "debug-snapshot".into(),
            text,
            // A resume, a new stop or another selected frame changes it, so
            // what was shared is detectably out of date.
            revision: debugger_revision(snapshot.suspend, snapshot.thread, snapshot.selected_frame),
            lines: None,
        })
    }

    /// Plain-text project graph for a model prompt. Paths are relative to
    /// the workspace root.
    /// The projects an agent asked about, in the form it asked for.
    pub(crate) fn projects_for_tools(
        &self,
        asked: &ide_ai::tools::ProjectsInput,
    ) -> Result<ProjectsAnswer, HostError> {
        let model = self.project_model();
        if model.freshness != crate::project_model::Freshness::Ready {
            return Err(HostError::Unavailable(
                "projects have not been discovered yet".into(),
            ));
        }
        if asked.summary {
            return Ok(ProjectsAnswer::Summary(self.project_summary_text(&model)));
        }
        let Some(wanted) = &asked.project else {
            return Ok(ProjectsAnswer::All(self.project_graph_text(
                &model,
                None,
                &[],
                false,
            )));
        };
        // Only among those that may be shared: a refusal says nothing about
        // the others. The innermost project that holds the path.
        let path = wanted.replace('\\', "/");
        let path = path.trim_start_matches("./").trim_end_matches('/');
        let shared = || {
            let projects = model.projects.iter().enumerate();
            projects.filter(|(_, e)| self.share_path(&e.descriptor.root).is_ok())
        };
        let found = shared()
            .find(|(_, e)| e.descriptor.id == *wanted)
            .or_else(|| {
                shared()
                    .filter_map(|(i, e)| {
                        let root = self.relative_display(&e.descriptor.root)?;
                        let holds = root.is_empty()
                            || path == root
                            || path
                                .strip_prefix(&root)
                                .is_some_and(|rest| rest.starts_with('/'));
                        holds.then_some((root.len(), i, e))
                    })
                    .max_by_key(|(len, i, _)| (*len, std::cmp::Reverse(*i)))
                    .map(|(_, i, e)| (i, e))
            });
        let Some((index, entry)) = found else {
            return Err(HostError::Unavailable(format!(
                "no project `{wanted}`; `summary` lists them"
            )));
        };
        let part = if entry.descriptor.id == *wanted {
            Vec::new()
        } else {
            self.part_at(entry, path)
        };
        let mut text = String::new();
        if !part.is_empty() {
            use std::fmt::Write as _;
            let _ = writeln!(
                text,
                "Only {} of this project, for `{path}`. Ask with the project's id for all of it.",
                part.join(", ")
            );
        }
        text.push_str(&self.project_graph_text(&model, Some(index), &part, false));
        Ok(ProjectsAnswer::One {
            id: entry.descriptor.id.clone(),
            part,
            text,
        })
    }

    /// The packages of a project of several (a Cargo workspace) that `path`
    /// is about, from their source folders. Empty when it is about all.
    fn part_at(&self, entry: &crate::project_model::ModelProject, path: &str) -> Vec<String> {
        let path = std::path::Path::new(path);
        let (mut names, mut all) = (Vec::<String>::new(), Vec::<&String>::new());
        for set in &entry.source_sets {
            let (Some(name), Some(at)) = (&set.target, self.relative_display(&set.path)) else {
                continue;
            };
            if !all.contains(&name) {
                all.push(name);
            }
            let at = std::path::Path::new(&at);
            // Beside `src` lie the package's own files.
            let beside = at.parent().filter(|p| {
                set.path.parent() != Some(&entry.descriptor.root) && path.starts_with(p)
            });
            if (at.starts_with(path) || path.starts_with(at) || beside.is_some())
                && !names.contains(name)
            {
                names.push(name.clone());
            }
        }
        if names.len() == all.len() {
            names.clear();
        }
        names
    }

    /// One line for each project that may be shared.
    pub(crate) fn project_summary_text(
        &self,
        model: &crate::project_model::ProjectModel,
    ) -> String {
        use std::fmt::Write as _;
        let tasks = self.task_configs();
        let mut out = String::new();
        for entry in &model.projects {
            let project = &entry.descriptor;
            if self.share_path(&project.root).is_err() {
                continue;
            }
            let at = self
                .relative_display(&project.root)
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| ".".into());
            let own = tasks
                .iter()
                .filter(|t| t.project.as_deref() == Some(project.id.as_str()))
                .count();
            let _ = writeln!(
                out,
                "{} ({}) at {at}: {} targets, {own} tasks",
                project.id,
                project.language,
                project.targets.len()
            );
        }
        if out.is_empty() {
            out.push_str("No projects were discovered.\n");
        }
        if model.truncated {
            out.push_str("(the workspace listing was truncated)\n");
        }
        let languages = model
            .projects
            .iter()
            .map(|p| p.descriptor.language.to_string());
        let servers = self.servers_text(&languages.collect());
        if !servers.is_empty() {
            let _ = writeln!(out, "Language servers: {servers}");
        }
        out
    }

    /// Every project that may be shared, or only the one at `only`.
    fn project_graph_text(
        &self,
        model: &crate::project_model::ProjectModel,
        only: Option<usize>,
        // Names of packages; empty for all.
        part: &[String],
        // The tasks an agent may run too, which its tool lists itself.
        runnable: bool,
    ) -> String {
        use std::fmt::Write as _;
        let relative = |path: &std::path::Path| -> String {
            self.relative_display(path)
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| ".".into())
        };
        // A chosen toolchain may live outside the workspace (a home folder,
        // a system path); only paths inside it are shared.
        let scoped = |path: &std::path::Path| -> String {
            self.relative_display(path)
                .unwrap_or_else(|| "(a path outside the workspace)".into())
        };
        let mut out = String::new();
        let _ = writeln!(out, "Project model generation {}", model.generation);
        for (index, entry) in model.projects.iter().enumerate() {
            if only.is_some_and(|only| only != index) {
                continue;
            }
            let project = &entry.descriptor;
            // Projects in folders where sharing is off are left out.
            if self.share_path(&project.root).is_err() {
                continue;
            }
            let _ = writeln!(
                out,
                "Project {} ({}) at {} [{} facts]",
                project.id,
                project.language,
                relative(&project.root),
                project.model.origin.label()
            );
            if let Some(g) = entry.group {
                let group = &model.groups[g];
                let _ = writeln!(out, "  in {} {}", group.kind.key(), group.name);
            }
            if !entry.default_layout {
                for set in &entry.source_sets {
                    if in_part(part, set.target.as_deref()) && self.share_path(&set.path).is_ok() {
                        let _ =
                            writeln!(out, "  {} source: {}", set.kind.key(), relative(&set.path));
                    }
                }
            }
            for edge in model.edges.iter().filter(|e| e.from == index) {
                let other = &model.projects[edge.to].descriptor;
                if self.share_path(&other.root).is_ok() {
                    let what = match edge.kind {
                        crate::project_model::EdgeKind::Reference(_) => "references",
                        crate::project_model::EdgeKind::SharedSource => "shares sources with",
                    };
                    let _ = writeln!(out, "  {what} {}", other.id);
                }
            }
            for target in &project.targets {
                if !in_part(part, Some(&target.name)) && !in_part(part, target.package.as_deref()) {
                    continue;
                }
                let package = target
                    .package
                    .as_deref()
                    .map(|p| format!(" in {p}"))
                    .unwrap_or_default();
                let _ = writeln!(out, "  target {:?} {}{package}", target.kind, target.name);
                if !target.frameworks.is_empty() {
                    let _ = writeln!(out, "    frameworks: {}", target.frameworks.join(", "));
                }
                if !target.references.is_empty() {
                    let _ = writeln!(out, "    references: {}", target.references.join(", "));
                }
                for note in &target.unresolved {
                    let _ = writeln!(out, "    unresolved: {note}");
                }
            }
            if let Some(status) = self.toolchain_status(&project.id) {
                let _ = writeln!(
                    out,
                    "  toolchain: {}",
                    match status {
                        Ok(ide_languages::provider::ToolchainStatus::Found {
                            name,
                            version,
                            ..
                        }) => {
                            format!("{name} {}", version.unwrap_or_default())
                        }
                        Ok(ide_languages::provider::ToolchainStatus::Missing {
                            name,
                            guidance,
                        }) => {
                            // Guidance may name the chosen path; it is shared
                            // only in its workspace-relative form.
                            match &project.toolchain {
                                Some(chosen) => format!(
                                    "{name} missing: {}",
                                    guidance
                                        .replace(&chosen.display().to_string(), &scoped(chosen))
                                ),
                                None => format!("{name} missing: {guidance}"),
                            }
                        }
                        Err(err) => format!("unknown ({err})"),
                    }
                );
            }
            if let Some(chosen) = &project.toolchain {
                let _ = writeln!(out, "  selected toolchain: {}", scoped(chosen));
            }
            for task in self
                .task_configs()
                .iter()
                .filter(|t| t.project.as_deref() == Some(project.id.as_str()))
                .filter(|t| runnable || !crate::ai_tools::runnable(t.action))
                .filter(|t| task_in_part(part, t))
            {
                let _ = writeln!(
                    out,
                    "  task {} ({:?}): {}",
                    task.id, task.action, task.label
                );
            }
        }
        if model.truncated {
            out.push_str("(the workspace listing was truncated)\n");
        }
        if out.is_empty() {
            out.push_str("No projects were discovered.\n");
        }
        out
    }
}

/// What [`Ide::projects_for_tools`] found.
pub(crate) enum ProjectsAnswer {
    All(String),
    Summary(String),
    One {
        id: String,
        /// The packages it was narrowed to; empty for all.
        part: Vec<String>,
        text: String,
    },
}

fn in_part(part: &[String], name: Option<&str>) -> bool {
    part.is_empty() || name.is_some_and(|name| part.iter().any(|p| p == name))
}

/// A task of a package of the part, or of one of its targets
/// (`package/target`). Tasks without a target are the project's.
pub(crate) fn task_in_part(part: &[String], task: &crate::task_requests::TaskConfig) -> bool {
    task.target.as_deref().is_none_or(|t| {
        in_part(part, Some(t.split('/').next().unwrap_or(t))) || in_part(part, Some(t))
    })
}

impl DocumentId {
    /// The id as the AI host interface carries it.
    pub fn as_u64(self) -> u64 {
        self.0
    }
}
