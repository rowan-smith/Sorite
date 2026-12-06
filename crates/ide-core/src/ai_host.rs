//! The editor core as host of the AI subsystem.
//!
//! `ide-ai` defines what it may ask ([`AiHost`]); the core answers from its
//! canonical state. The AI side receives plain data, never a file or
//! process handle, and every answer reflects the workspace trust and
//! sharing permission at the moment it is asked.

use std::path::{Path, PathBuf};

use ide_ai::context::{fingerprint, ignored_reason};
use ide_ai::host::{AiHost, ContextItem, ContextRequest, HostError};
use ide_ai::permission::WorkspaceScope;

use crate::Ide;
use crate::documents::DocumentId;
use crate::trust::Permission;

/// Bounds on what one context call returns.
const MAX_FILE_BYTES: u64 = 256 * 1024;
const DOCUMENT_WINDOW_LINES: u32 = 40;
const MAX_LISTED: usize = 200;
/// Lines either side of top-level code shared in place of a definition.
const TOP_LEVEL_LINES: u32 = 10;
const SYNTAX_LIMIT_BYTES: usize = 1024 * 1024;
/// The window shared for an inline suggestion.
const INLINE_LINES_BEFORE: usize = 40;
const INLINE_LINES_AFTER: usize = 10;

impl AiHost for Ide {
    fn ai_scope(&self) -> Option<WorkspaceScope> {
        self.workspace().map(|w| WorkspaceScope {
            root: w.root().to_path_buf(),
            epoch: self.permission_epoch(),
        })
    }

    fn sharing_allowed(&self) -> Result<(), HostError> {
        if self.workspace().is_none() {
            return Err(HostError::NoWorkspace);
        }
        self.authorize(Permission::ExternalSharing)
            .map(|_| ())
            .map_err(HostError::Denied)
    }

    fn ai_context(&self, request: &ContextRequest) -> Result<ContextItem, HostError> {
        self.sharing_allowed()?;
        match request {
            ContextRequest::Selection { document } => {
                let id = DocumentId(*document);
                let doc = self
                    .document(id)
                    .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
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
            ContextRequest::Document {
                document,
                around_line,
            } => {
                let id = DocumentId(*document);
                let doc = self
                    .document(id)
                    .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
                let total = u32::try_from(doc.text.len_lines())
                    .unwrap_or(u32::MAX)
                    .max(1);
                let center = around_line.unwrap_or_else(|| {
                    line_number(doc.text.char_to_line(doc.selection.range().start))
                });
                let first = center.saturating_sub(DOCUMENT_WINDOW_LINES).max(1);
                let last = center.saturating_add(DOCUMENT_WINDOW_LINES).min(total);
                Ok(ContextItem {
                    file_name: Some(doc.file_name()),
                    path: Some(doc.path.clone()),
                    language: self.language_status(id).language,
                    text: lines_of(&doc.text.text(), first, last),
                    revision: doc.revision().0,
                    lines: Some((first, last)),
                })
            }
            ContextRequest::SymbolAt { document, line } => {
                let id = DocumentId(*document);
                let doc = self
                    .document(id)
                    .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
                let status = self.language_status(id);
                // The language's grammar, whether or not the background
                // highlighter has parsed the document yet.
                let grammar = status
                    .grammar
                    .or_else(|| self.languages().detect(&doc.path).grammar)
                    .ok_or_else(|| {
                        HostError::Unavailable("this language has no syntax tree".into())
                    })?;
                let text = doc.text.text();
                // Top-level code (a script, C# top-level statements) has no
                // enclosing definition: the lines around it stand in.
                let (first, last) = ide_languages::syntax::enclosing_definition(
                    grammar,
                    &text,
                    *line,
                    SYNTAX_LIMIT_BYTES,
                )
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
            ContextRequest::Caret { document, offset } => {
                let id = DocumentId(*document);
                let doc = self
                    .document(id)
                    .ok_or_else(|| HostError::Unavailable("the document is closed".into()))?;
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
            ContextRequest::File { path } => self.file_context(path),
            ContextRequest::Diagnostics { document } => self.diagnostics_context(*document),
            ContextRequest::SearchResults => self.search_context(),
            ContextRequest::DebugSnapshot => self.debugger_context(),
            ContextRequest::GitChanges => Err(HostError::Unavailable(
                "this version has no version-control integration".into(),
            )),
            ContextRequest::TaskResult { run } => {
                let snapshot = self
                    .task_result_snapshot(crate::tasks::RunId(*run))
                    .ok_or_else(|| HostError::Unavailable("that task run is gone".into()))?;
                if self
                    .workspace()
                    .is_none_or(|w| w.root() != snapshot.workspace)
                {
                    return Err(HostError::Unavailable(
                        "the task ran in another folder".into(),
                    ));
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
            ContextRequest::Projects => {
                let crate::ProjectsState::Ready(report) = self.projects() else {
                    return Err(HostError::Unavailable(
                        "projects have not been discovered yet".into(),
                    ));
                };
                Ok(ContextItem {
                    file_name: Some("projects".into()),
                    path: None,
                    language: "project-graph".into(),
                    text: self.project_graph_text(report),
                    revision: self.permission_epoch(),
                    lines: None,
                })
            }
        }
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
fn lines_of(text: &str, first: u32, last: u32) -> String {
    let skip = usize::try_from(first.saturating_sub(1)).unwrap_or(usize::MAX);
    let take = usize::try_from(last.saturating_sub(first) + 1).unwrap_or(usize::MAX);
    text.split_inclusive('\n').skip(skip).take(take).collect()
}

impl Ide {
    fn workspace_root(&self) -> Result<PathBuf, HostError> {
        self.workspace()
            .map(|w| w.root().to_path_buf())
            .ok_or(HostError::NoWorkspace)
    }

    /// Workspace-relative display form of a path, if inside the folder.
    fn relative_display(&self, path: &Path) -> Option<String> {
        let root = self.workspace()?.root();
        let relative = path.strip_prefix(root).ok()?;
        Some(
            relative
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/"),
        )
    }

    /// An attached file: resolved to its canonical path, which must stay
    /// inside the canonical workspace root (a link that leads outside is
    /// refused); ignored and secret files are refused before reading.
    fn file_context(&self, path: &Path) -> Result<ContextItem, HostError> {
        let root = self.workspace_root()?;
        let canonical_root = std::fs::canonicalize(&root)
            .map_err(|e| HostError::Unavailable(format!("the folder cannot be read: {e}")))?;
        let requested = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join(path)
        };
        let canonical = std::fs::canonicalize(&requested)
            .map_err(|_| HostError::Unavailable("the file does not exist".into()))?;
        let relative = canonical.strip_prefix(&canonical_root).map_err(|_| {
            HostError::Unavailable("outside the workspace (or a link that leads outside it)".into())
        })?;
        let shown = relative
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        // Both the name asked for and the file it resolves to are checked.
        let asked = requested
            .strip_prefix(&root)
            .ok()
            .map(|p| p.to_string_lossy().replace('\\', "/"));
        if let Some(reason) =
            ignored_reason(&shown).or_else(|| asked.as_deref().and_then(ignored_reason))
        {
            return Err(HostError::Unavailable(reason.into()));
        }
        let inside = root.join(relative);
        // An open document is shared as edited, with its revision.
        if let Some(doc) = self
            .documents()
            .find(|d| std::fs::canonicalize(&d.path).ok().as_deref() == Some(canonical.as_path()))
        {
            return Ok(ContextItem {
                file_name: Some(doc.file_name()),
                path: Some(inside),
                language: self.language_status(doc.id).language,
                text: doc.text.text(),
                revision: doc.revision().0,
                lines: None,
            });
        }
        let metadata = std::fs::metadata(&canonical)
            .map_err(|e| HostError::Unavailable(format!("cannot read the file: {e}")))?;
        if !metadata.is_file() {
            return Err(HostError::Unavailable("not a file".into()));
        }
        if metadata.len() > MAX_FILE_BYTES {
            return Err(HostError::Unavailable(format!(
                "larger than {} KiB",
                MAX_FILE_BYTES / 1024
            )));
        }
        let bytes = std::fs::read(&canonical)
            .map_err(|e| HostError::Unavailable(format!("cannot read the file: {e}")))?;
        let text = String::from_utf8(bytes)
            .map_err(|_| HostError::Unavailable("not a text file".into()))?;
        Ok(ContextItem {
            file_name: canonical
                .file_name()
                .map(|n| n.to_string_lossy().into_owned()),
            path: Some(inside),
            language: self.languages().detect(&canonical).id.as_str().to_owned(),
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
            if ignored_reason(&shown).is_some() {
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
            return Err(HostError::Unavailable(
                "there are no problems to share".into(),
            ));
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
            if ignored_reason(&shown).is_some() || listed >= MAX_LISTED {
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
                    "\nPredicted (computed by Axiom from the source and the observed values; \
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
    fn project_graph_text(&self, report: &ide_languages::provider::DiscoveryReport) -> String {
        use std::fmt::Write as _;
        let root = self.workspace().map(|w| w.root().to_path_buf());
        let relative = |path: &std::path::Path| -> String {
            root.as_deref()
                .and_then(|r| path.strip_prefix(r).ok())
                .map(|p| p.display().to_string())
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| ".".into())
        };
        // A chosen toolchain may live outside the workspace (a home folder,
        // a system path); only paths inside it are shared.
        let scoped = |path: &std::path::Path| -> String {
            root.as_deref()
                .and_then(|r| path.strip_prefix(r).ok())
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "(a path outside the workspace)".into())
        };
        let mut out = String::new();
        for project in &report.projects {
            let _ = writeln!(
                out,
                "Project {} ({}) at {}",
                project.id,
                project.language,
                relative(&project.root)
            );
            for target in &project.targets {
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
            {
                let _ = writeln!(
                    out,
                    "  task {} ({:?}): {}",
                    task.id, task.action, task.label
                );
            }
        }
        if report.truncated {
            out.push_str("(the workspace listing was truncated)\n");
        }
        if out.is_empty() {
            out.push_str("No projects were discovered.\n");
        }
        out
    }
}

impl DocumentId {
    /// The id as the AI host interface carries it.
    pub fn as_u64(self) -> u64 {
        self.0
    }
}
