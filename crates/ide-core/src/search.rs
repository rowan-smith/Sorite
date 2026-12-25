//! Find and replace in a document, workspace text search and the file list
//! behind quick open.
//!
//! Workspace search walks the folders on the background pool with the
//! shared ignore service ([`crate::exclusions`]), never follows links,
//! skips binary and oversized files, stops at fixed limits and can be
//! cancelled. Documents with unsaved changes are searched as edited, not as
//! saved. Hits stream to [`Ide::search_partial`] while the walk runs.
//! Nothing is indexed; each search reads the files again (a persistent
//! index is not justified yet: see the search page in the docs).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regex::{Regex, RegexBuilder};

use super::transaction::{ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange};
use super::{Ide, IdeEvent, PendingJob};
use crate::background::{Busy, Job};
use crate::documents::DocumentId;
use crate::workspace_fs::{
    AccessError, EntryKind, RelPath, Visit, WalkBudget, WalkStop, WorkspaceFs,
};

/// What to look for.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchQuery {
    pub pattern: String,
    pub regex: bool,
    pub case_sensitive: bool,
    pub whole_word: bool,
    /// Which files a workspace search visits.
    pub scope: SearchScope,
}

/// Files to include or exclude by glob, and whether ignored files count.
///
/// A pattern without `/` matches a file or folder name anywhere
/// (`*.rs`, `target`); one with `/` matches the path from its root
/// (`src/**/*.rs`), or with several roots from the root's label
/// (`app/src/**`). `*` stops at `/`; `**` crosses folders.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchScope {
    /// When not empty, only files matching one of these.
    pub include: Vec<String>,
    /// Files and folders matching one of these are skipped.
    pub exclude: Vec<String>,
    /// Search files that Git ignores too (indexing exclusions such as
    /// `node_modules` still apply).
    pub include_ignored: bool,
}

/// Patterns per list, and bytes per pattern.
pub const MAX_SCOPE_PATTERNS: usize = 64;
pub const MAX_SCOPE_PATTERN_BYTES: usize = 1024;

/// A compiled [`SearchScope`].
#[derive(Debug, Clone, Default)]
pub(crate) struct ScopeFilter {
    include: Option<globset::GlobSet>,
    exclude: Option<globset::GlobSet>,
}

impl ScopeFilter {
    pub(crate) fn compile(scope: &SearchScope) -> Result<Self, String> {
        let set = |patterns: &[String], what: &str| -> Result<Option<globset::GlobSet>, String> {
            let patterns: Vec<&str> = patterns
                .iter()
                .map(|p| p.trim())
                .filter(|p| !p.is_empty())
                .collect();
            if patterns.is_empty() {
                return Ok(None);
            }
            if patterns.len() > MAX_SCOPE_PATTERNS {
                return Err(format!("at most {MAX_SCOPE_PATTERNS} {what} patterns"));
            }
            let mut builder = globset::GlobSetBuilder::new();
            for pattern in patterns {
                if pattern.len() > MAX_SCOPE_PATTERN_BYTES {
                    return Err(format!("{what} pattern too long"));
                }
                let pattern = pattern.trim_start_matches("./").trim_start_matches('/');
                let forms = if pattern.contains('/') {
                    vec![pattern.to_owned(), format!("{pattern}/**")]
                } else {
                    vec![format!("**/{pattern}"), format!("**/{pattern}/**")]
                };
                for form in forms {
                    let glob = globset::GlobBuilder::new(&form)
                        .literal_separator(true)
                        .build()
                        .map_err(|e| format!("{what} pattern `{pattern}`: {}", e.kind()))?;
                    builder.add(glob);
                }
            }
            builder.build().map(Some).map_err(|e| e.to_string())
        };
        Ok(Self {
            include: set(&scope.include, "include")?,
            exclude: set(&scope.exclude, "exclude")?,
        })
    }

    /// Whether a folder may hold files to search (`relative` from its
    /// root; `labelled` with the root's label in front).
    fn enters(&self, relative: &str, labelled: Option<&str>) -> bool {
        let hit = |set: &globset::GlobSet| {
            set.is_match(relative) || labelled.is_some_and(|l| set.is_match(l))
        };
        !self.exclude.as_ref().is_some_and(hit)
    }

    fn accepts(&self, relative: &str, labelled: Option<&str>) -> bool {
        let hit = |set: &globset::GlobSet| {
            set.is_match(relative) || labelled.is_some_and(|l| set.is_match(l))
        };
        !self.exclude.as_ref().is_some_and(hit) && self.include.as_ref().is_none_or(hit)
    }
}

/// Hits found so far by the running search, for streaming display.
pub(crate) struct SearchProgress {
    hits: Mutex<Vec<SearchHit>>,
    files: AtomicUsize,
    last_wake: Mutex<Option<Instant>>,
    waker: Arc<dyn Fn() + Send + Sync>,
}

impl std::fmt::Debug for SearchProgress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchProgress")
            .field("files", &self.files)
            .finish_non_exhaustive()
    }
}

/// The owner is woken at most this often for new partial hits.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

impl SearchProgress {
    fn new(waker: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            hits: Mutex::new(Vec::new()),
            files: AtomicUsize::new(0),
            last_wake: Mutex::new(None),
            waker,
        }
    }

    fn publish(&self, hits: &[SearchHit], files: usize) {
        self.files.store(files, Ordering::Relaxed);
        if !hits.is_empty() {
            self.hits
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend_from_slice(hits);
        }
        let mut last = self.last_wake.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_none_or(|t| t.elapsed() >= PROGRESS_INTERVAL) {
            *last = Some(Instant::now());
            drop(last);
            (self.waker)();
        }
    }

    fn len(&self) -> usize {
        self.hits.lock().unwrap_or_else(|e| e.into_inner()).len()
    }
}

impl SearchQuery {
    pub fn literal(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            ..Self::default()
        }
    }

    /// The compiled pattern. Patterns are size-limited so a hostile or
    /// mistyped expression cannot exhaust memory.
    pub fn compile(&self) -> Result<Regex, String> {
        if self.pattern.is_empty() {
            return Err("nothing to search for".into());
        }
        let body = if self.regex {
            self.pattern.clone()
        } else {
            regex::escape(&self.pattern)
        };
        let body = if self.whole_word {
            format!(r"\b(?:{body})\b")
        } else {
            body
        };
        RegexBuilder::new(&body)
            .case_insensitive(!self.case_sensitive)
            .multi_line(true)
            .size_limit(1 << 20)
            .dfa_size_limit(1 << 20)
            .build()
            .map_err(|e| e.to_string())
    }
}

/// `[search]` settings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SearchSettings {
    /// Keep a trigram index of file text so Find in Files reads only the
    /// files that can match. Off by default: the index takes disk space
    /// about the size of the source (P4-005 measurements).
    pub text_index: bool,
    /// Keep an index of what source files declare, read from their syntax,
    /// so symbol search answers before any language server runs (P4-006).
    /// On by default.
    pub symbol_index: bool,
}

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            text_index: false,
            symbol_index: true,
        }
    }
}

/// Bounds of a workspace search. Functional limits, not performance goals.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchLimits {
    pub max_files: usize,
    pub max_file_bytes: u64,
    pub max_matches: usize,
    pub max_depth: usize,
    /// Bytes read from disk by one search, all files together.
    pub max_total_bytes: u64,
}

impl Default for SearchLimits {
    fn default() -> Self {
        Self {
            max_files: 50_000,
            max_file_bytes: 2 * 1024 * 1024,
            max_matches: 5_000,
            max_depth: 32,
            max_total_bytes: 512 * 1024 * 1024,
        }
    }
}

/// Matches in one document are capped at this many.
pub const MAX_DOCUMENT_MATCHES: usize = 10_000;

/// One match in a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub path: PathBuf,
    /// Zero-based line.
    pub line: usize,
    /// Char range within the line.
    pub columns: Range<usize>,
    /// The line, trimmed to a bounded length for display.
    pub preview: String,
    /// The lines before and after, trimmed to [`MAX_CONTEXT_CHARS`]
    /// (P4-018); `None` at the start or end of the file.
    pub before: Option<String>,
    pub after: Option<String>,
}

/// Characters kept of a context line.
pub const MAX_CONTEXT_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SearchResults {
    pub hits: Vec<SearchHit>,
    pub files_searched: usize,
    /// Files the text index showed cannot match, so they were not read
    /// (counted in `files_searched`).
    pub files_skipped: usize,
    /// Whether the text index was consulted.
    pub index_used: bool,
    /// Why the search stopped early, if it did.
    pub truncated: Option<String>,
    pub cancelled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SearchState {
    #[default]
    Idle,
    Running,
    Done(SearchResults),
    Failed(String),
}

#[derive(Debug)]
pub struct SearchJob {
    /// Every root; each file is visited once, through the root that owns
    /// it (nested roots are skipped while walking their parent).
    roots: Vec<PathBuf>,
    /// `None` lists file paths only (quick open).
    regex: Option<Regex>,
    /// The shared ignore service and this walk's policy.
    exclusions: crate::exclusions::Exclusions,
    consumer: crate::exclusions::Consumer,
    /// Root labels, in the order of `roots` (for labelled scope patterns).
    labels: Vec<String>,
    scope: ScopeFilter,
    /// Documents with unsaved changes: searched as edited.
    open: HashMap<PathBuf, ide_text::Rope>,
    /// Open documents the walk reached.
    visited: Mutex<HashSet<PathBuf>>,
    progress: Option<Arc<SearchProgress>>,
    limits: SearchLimits,
    cancel: Arc<AtomicBool>,
    /// The text index to skip files with, when it is open and the pattern
    /// requires trigrams; read on the search thread.
    index: Option<crate::indexing::text::TextQuery>,
    /// For a file listing: the index store whose folder listings answer
    /// instead of a walk, when they are complete.
    listing: Option<Arc<ide_index_store::IndexStore>>,
    /// Which files the search covers (P4-018).
    plan: Box<crate::search_targets::WalkPlan>,
}

#[derive(Debug)]
pub enum SearchOutput {
    Text(SearchResults),
    /// Files, why the list stopped early, and whether it came from the
    /// index.
    Files(Vec<PathBuf>, Option<String>, bool),
}

impl SearchJob {
    pub(crate) fn run(&self) -> SearchOutput {
        if self.regex.is_none()
            && let Some(store) = &self.listing
        {
            let visits = |path: &Path, dir: bool| {
                self.exclusions.visits(self.consumer, path, dir)
                    && self
                        .owner_of(path)
                        .is_some_and(|(i, root)| self.in_scope(i, root, path, dir))
            };
            let cancelled = || self.cancel.load(Ordering::Relaxed);
            if let Some((files, truncated)) = crate::indexing::listing::indexed_files(
                store,
                &self.roots,
                &visits,
                self.limits.max_files,
                &cancelled,
            ) {
                return SearchOutput::Files(files, truncated, true);
            }
        }
        if let Some(paths) = &self.plan.refresh {
            // A folder the watcher reported (files created or removed in
            // it) is read again file by file, without descending.
            let mut files = Vec::new();
            for path in paths {
                match std::fs::symlink_metadata(path) {
                    Ok(meta) if meta.is_dir() => {
                        if let Ok(entries) = std::fs::read_dir(path) {
                            let mut children: Vec<PathBuf> = entries
                                .take(MAX_REFRESH_FOLDER_ENTRIES)
                                .filter_map(Result::ok)
                                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                                .map(|e| e.path())
                                .collect();
                            children.sort();
                            files.extend(children);
                        }
                    }
                    _ => files.push(path.clone()),
                }
            }
            return SearchOutput::Text(self.search_files(&files, true));
        }
        let mut output = self.walk();
        if let SearchOutput::Text(results) = &mut output {
            if !results.cancelled && !self.plan.files.is_empty() {
                let named = self.search_files(&self.plan.files, false);
                let left = self.limits.max_matches.saturating_sub(results.hits.len());
                let full = named.hits.len() > left;
                results.hits.extend(named.hits.into_iter().take(left));
                results.files_searched += named.files_searched;
                results.cancelled |= named.cancelled;
                if full && results.truncated.is_none() {
                    results.truncated =
                        Some(format!("stopped after {} matches", self.limits.max_matches));
                }
                if results.truncated.is_none() {
                    results.truncated = named.truncated;
                }
            }
            self.search_unvisited_documents(results);
        }
        output
    }

    /// Documents with unsaved changes that the walk did not reach (a new
    /// file not saved yet): searched if their root and scope allow.
    fn search_unvisited_documents(&self, results: &mut SearchResults) {
        let Some(regex) = &self.regex else {
            return;
        };
        let visited = self.visited.lock().unwrap_or_else(|e| e.into_inner());
        let mut pending: Vec<_> = self
            .open
            .iter()
            .filter(|(path, _)| !visited.contains(*path))
            .collect();
        pending.sort_by(|a, b| a.0.cmp(b.0));
        drop(visited);
        for (path, rope) in pending {
            if results.cancelled || results.hits.len() >= self.limits.max_matches {
                return;
            }
            let Some((index, root)) = self.owner_of(path) else {
                continue;
            };
            if !self.exclusions.visits(self.consumer, path, false)
                || !self.in_scope(index, root, path, false)
                || !self.plan.walks(path)
            {
                continue;
            }
            let before = results.hits.len();
            let text = rope.to_string();
            self.search_text(path, &text, regex, results);
            results.files_searched += 1;
            if let Some(progress) = &self.progress {
                progress.publish(&results.hits[before..], results.files_searched);
            }
        }
    }

    /// The root (index and path) that owns `path`: the deepest one.
    fn owner_of(&self, path: &Path) -> Option<(usize, &PathBuf)> {
        self.roots
            .iter()
            .enumerate()
            .filter(|(_, r)| path.starts_with(r))
            .max_by_key(|(_, r)| r.components().count())
    }

    /// Whether the scope admits a path of root `index`.
    fn in_scope(&self, index: usize, root: &Path, path: &Path, dir: bool) -> bool {
        let relative = slash(path.strip_prefix(root).unwrap_or(path));
        let labelled = (self.labels.len() > 1)
            .then(|| self.labels.get(index).map(|l| format!("{l}/{relative}")))
            .flatten();
        if dir {
            self.scope.enters(&relative, labelled.as_deref())
        } else {
            self.scope.accepts(&relative, labelled.as_deref())
        }
    }

    fn walk(&self) -> SearchOutput {
        let mut results = SearchResults::default();
        let mut files = Vec::new();
        let cancelled = || self.cancel.load(Ordering::Relaxed);
        let budget = WalkBudget {
            // Entries of any kind, so a folder with millions of entries and
            // few files still stops.
            max_entries: self.limits.max_files.saturating_mul(4),
            max_depth: self.limits.max_depth,
            max_dir_entries: self.limits.max_files,
        };
        let mut seen_files = 0usize;
        let mut bytes_read = 0u64;
        let mut limit_reason = None;
        let prefilter = self.index.as_ref().and_then(|q| {
            crate::indexing::text::TextPrefilter::build(&q.store, &q.roots, &q.trigrams)
        });
        results.index_used = prefilter.is_some();
        for unit in self.plan.units(&self.roots) {
            let (index, root) = (unit.root_index, &unit.root);
            // Roots inside the walked folder are walked as themselves.
            let nested: Vec<&PathBuf> = match index {
                Some(_) => self
                    .roots
                    .iter()
                    .filter(|r| *r != root && r.starts_with(&unit.start))
                    .collect(),
                None => Vec::new(),
            };
            let reader = match WorkspaceFs::open(root) {
                Ok(reader) => reader,
                Err(err) => {
                    results.truncated = Some(format!("the folder cannot be read: {err}"));
                    continue;
                }
            };
            let start = match reader.relative(&unit.start) {
                Ok(start) => start,
                Err(err) => {
                    results.truncated = Some(format!("the folder cannot be read: {err}"));
                    continue;
                }
            };
            let stop = reader.walk(&start, &budget, &cancelled, &mut |rel, kind| {
                let name = rel
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default();
                let path = reader.join(rel);
                let Some(index) = index else {
                    // A dependency folder (read-only, outside the
                    // ignore rules): only version-control metadata is
                    // skipped, and the person's include and exclude
                    // patterns apply from the folder.
                    let relative = slash(path.strip_prefix(root).unwrap_or(&path));
                    if kind == EntryKind::Dir {
                        return if matches!(name.as_ref(), ".git" | ".hg" | ".svn")
                            || !self.scope.enters(&relative, None)
                        {
                            Visit::Skip
                        } else {
                            Visit::Continue
                        };
                    }
                    if !self.scope.accepts(&relative, None) {
                        return Visit::Continue;
                    }
                    seen_files += 1;
                    if seen_files > self.limits.max_files {
                        limit_reason =
                            Some(format!("stopped after {} files", self.limits.max_files));
                        return Visit::Stop;
                    }
                    let Some(regex) = &self.regex else {
                        files.push(path);
                        return Visit::Continue;
                    };
                    if bytes_read >= self.limits.max_total_bytes {
                        limit_reason = Some(format!(
                            "stopped after reading {} MiB",
                            self.limits.max_total_bytes / (1024 * 1024)
                        ));
                        return Visit::Stop;
                    }
                    let left = self.limits.max_total_bytes - bytes_read;
                    let before = results.hits.len();
                    let full =
                        self.search_file(&reader, rel, regex, left, &mut bytes_read, &mut results);
                    if let Some(progress) = &self.progress {
                        progress.publish(&results.hits[before..], seen_files);
                    }
                    if full {
                        if !results.cancelled {
                            limit_reason =
                                Some(format!("stopped after {} matches", self.limits.max_matches));
                        }
                        return Visit::Stop;
                    }
                    return Visit::Continue;
                };
                if kind == EntryKind::Dir {
                    return if self.exclusions.is_excluded_name(name.as_ref())
                        || (!nested.is_empty() && nested.contains(&&path))
                        || !self.exclusions.visits(self.consumer, &path, true)
                        || !self.in_scope(index, root, &path, true)
                    {
                        Visit::Skip
                    } else {
                        Visit::Continue
                    };
                }
                if !self.exclusions.visits(self.consumer, &path, false)
                    || !self.in_scope(index, root, &path, false)
                {
                    return Visit::Continue;
                }
                seen_files += 1;
                if seen_files > self.limits.max_files {
                    limit_reason = Some(format!("stopped after {} files", self.limits.max_files));
                    return Visit::Stop;
                }
                match &self.regex {
                    None => files.push(reader.join(rel)),
                    Some(regex) => {
                        if let Some(rope) = self.open.get(&path) {
                            // Searched as edited.
                            self.visited
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .insert(path.clone());
                            let before = results.hits.len();
                            let full =
                                self.search_text(&path, &rope.to_string(), regex, &mut results);
                            if let Some(progress) = &self.progress {
                                progress.publish(&results.hits[before..], seen_files);
                            }
                            if full {
                                if !results.cancelled {
                                    limit_reason = Some(format!(
                                        "stopped after {} matches",
                                        self.limits.max_matches
                                    ));
                                }
                                return Visit::Stop;
                            }
                            return Visit::Continue;
                        }
                        // Only files read from disk: an edited buffer
                        // was searched above. A name that is not UTF-8
                        // is always read (index keys are UTF-8).
                        if let Some(filter) = &prefilter
                            && path.to_str().is_some()
                            && filter.skips(root, &rel.display(), &path)
                        {
                            results.files_skipped += 1;
                            return Visit::Continue;
                        }
                        if bytes_read >= self.limits.max_total_bytes {
                            limit_reason = Some(format!(
                                "stopped after reading {} MiB",
                                self.limits.max_total_bytes / (1024 * 1024)
                            ));
                            return Visit::Stop;
                        }
                        let left = self.limits.max_total_bytes - bytes_read;
                        let before = results.hits.len();
                        let full = self.search_file(
                            &reader,
                            rel,
                            regex,
                            left,
                            &mut bytes_read,
                            &mut results,
                        );
                        if let Some(progress) = &self.progress {
                            progress.publish(&results.hits[before..], seen_files);
                        }
                        if full {
                            if !results.cancelled {
                                limit_reason = Some(format!(
                                    "stopped after {} matches",
                                    self.limits.max_matches
                                ));
                            }
                            return Visit::Stop;
                        }
                    }
                }
                Visit::Continue
            });
            match stop {
                Ok(Some(WalkStop::Cancelled)) => results.cancelled = true,
                Ok(Some(WalkStop::Depth)) => {
                    results.truncated = Some("folders nested too deeply were skipped".into());
                }
                Ok(Some(WalkStop::Entries | WalkStop::DirEntries)) => {
                    results.truncated = Some("stopped after visiting too many entries".into());
                }
                Ok(Some(WalkStop::Visitor) | None) => {}
                Err(err) => results.truncated = Some(format!("the folder cannot be read: {err}")),
            }
            if results.cancelled || limit_reason.is_some() {
                break;
            }
        }
        if limit_reason.is_some() {
            results.truncated = limit_reason;
        }
        results.files_searched = seen_files.min(self.limits.max_files);
        self.output(files, results)
    }

    fn output(&self, mut files: Vec<PathBuf>, results: SearchResults) -> SearchOutput {
        match self.regex {
            None => {
                // Files named by the plan are listed as named.
                files.extend(self.plan.files.iter().cloned());
                SearchOutput::Files(files, results.truncated, false)
            }
            Some(_) => SearchOutput::Text(results),
        }
    }

    /// Search one file; `true` when the match limit is reached or the
    /// search was cancelled.
    fn search_file(
        &self,
        reader: &WorkspaceFs,
        rel: &RelPath,
        regex: &Regex,
        left: u64,
        bytes_read: &mut u64,
        results: &mut SearchResults,
    ) -> bool {
        let cancelled = || self.cancel.load(Ordering::Relaxed);
        let limit = usize::try_from(self.limits.max_file_bytes.min(left)).unwrap_or(usize::MAX);
        let bytes = match reader.read(rel, limit, &cancelled) {
            Ok(bytes) => {
                *bytes_read += bytes.len() as u64;
                bytes
            }
            Err(AccessError::Cancelled) => {
                results.cancelled = true;
                return true;
            }
            Err(_) => return false,
        };
        // Binary files (NUL in the first 8 KiB) and non-UTF-8 are skipped.
        if bytes.iter().take(8192).any(|b| *b == 0) {
            return false;
        }
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return false;
        };
        self.search_text(&reader.join(rel), text, regex, results)
    }

    /// Search text (of a file or an edited document); `true` when the
    /// match limit is reached or the search was cancelled.
    fn search_text(
        &self,
        path: &Path,
        text: &str,
        regex: &Regex,
        results: &mut SearchResults,
    ) -> bool {
        let cancelled = || self.cancel.load(Ordering::Relaxed);
        if text.len() as u64 > self.limits.max_file_bytes {
            return false;
        }
        let context = |line: Option<&str>| {
            line.map(|l| l.chars().take(MAX_CONTEXT_CHARS).collect::<String>())
        };
        let selection = self.plan.selection_of(path);
        let mut previous: Option<&str> = None;
        let mut lines = text.lines().enumerate().peekable();
        while let Some((line_no, line)) = lines.next() {
            // Checked on every line, matching or not.
            if line_no % 256 == 0 && cancelled() {
                results.cancelled = true;
                return true;
            }
            for m in regex.find_iter(line) {
                if cancelled() {
                    results.cancelled = true;
                    return true;
                }
                let start = line[..m.start()].chars().count();
                let len = m.as_str().chars().count();
                if let Some((from, to)) = selection
                    && ((line_no, start) < from || (line_no, start + len) > to)
                {
                    continue;
                }
                results.hits.push(SearchHit {
                    path: path.to_path_buf(),
                    line: line_no,
                    columns: start..start + len,
                    preview: line.chars().take(400).collect(),
                    before: context(previous),
                    after: context(lines.peek().map(|(_, l)| *l)),
                });
                if results.hits.len() >= self.limits.max_matches {
                    return true;
                }
            }
            previous = Some(line);
        }
        false
    }

    /// Search files named by the plan (open editors, changed files, one
    /// file, or the files a refresh re-reads). A refresh admits only the
    /// files the original search covered.
    fn search_files(&self, paths: &[PathBuf], refresh: bool) -> SearchResults {
        let mut results = SearchResults::default();
        let Some(regex) = &self.regex else {
            return results;
        };
        let cancelled = || self.cancel.load(Ordering::Relaxed);
        let mut readers: HashMap<PathBuf, Option<WorkspaceFs>> = HashMap::new();
        let mut bytes_read = 0u64;
        for path in paths.iter().take(self.limits.max_files) {
            if cancelled() {
                results.cancelled = true;
                break;
            }
            if refresh && !self.admits(path) {
                continue;
            }
            self.visited
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(path.clone());
            let before = results.hits.len();
            let full = if let Some(rope) = self.open.get(path) {
                results.files_searched += 1;
                self.search_text(path, &rope.to_string(), regex, &mut results)
            } else {
                // Read through the root that owns the file, or (a
                // dependency's file) through its own folder; links are
                // never followed either way.
                let base = match self.owner_of(path) {
                    Some((_, root)) => root.clone(),
                    None => match path.parent() {
                        Some(parent) => parent.to_path_buf(),
                        None => continue,
                    },
                };
                let reader = readers
                    .entry(base.clone())
                    .or_insert_with(|| {
                        crate::workspace::canonicalize(&base)
                            .ok()
                            .and_then(|b| WorkspaceFs::open(&b).ok())
                    })
                    .as_ref();
                let Some(reader) = reader else {
                    continue;
                };
                let Ok(rel) = reader.relative(path) else {
                    continue;
                };
                if bytes_read >= self.limits.max_total_bytes {
                    results.truncated = Some(format!(
                        "stopped after reading {} MiB",
                        self.limits.max_total_bytes / (1024 * 1024)
                    ));
                    break;
                }
                let left = self.limits.max_total_bytes - bytes_read;
                results.files_searched += 1;
                // Report hits under the path as named.
                let mut found = SearchResults::default();
                let full = self.search_file(reader, &rel, regex, left, &mut bytes_read, &mut found);
                for mut hit in found.hits {
                    hit.path = path.clone();
                    results.hits.push(hit);
                }
                results.cancelled |= found.cancelled;
                full
            };
            let full = full || results.hits.len() >= self.limits.max_matches;
            results.hits.truncate(self.limits.max_matches);
            if let Some(progress) = &self.progress {
                progress.publish(&results.hits[before..], results.files_searched);
            }
            if full {
                if !results.cancelled {
                    results.truncated =
                        Some(format!("stopped after {} matches", self.limits.max_matches));
                }
                break;
            }
        }
        results
    }

    /// Whether the search covers `path`: its plan, the ignore rules and
    /// the person's include and exclude patterns.
    fn admits(&self, path: &Path) -> bool {
        if self.plan.files.iter().any(|f| f == path) {
            return true;
        }
        if self.plan.in_dependencies(path) {
            return true;
        }
        let Some((index, root)) = self.owner_of(path) else {
            return false;
        };
        self.plan.walks(path)
            && self.exclusions.visits(self.consumer, path, false)
            && self.in_scope(index, root, path, false)
    }
}

/// Quick-open score: every query char appears in order; consecutive and
/// file-name matches score higher. `None` if it does not match.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i64> {
    let query: Vec<char> = query
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if query.is_empty() {
        return Some(0);
    }
    let lower: Vec<char> = candidate.to_lowercase().chars().collect();
    let name_start = candidate
        .rfind(['/', '\\'])
        .map_or(0, |i| candidate[..=i].chars().count());
    let mut score = 0i64;
    let mut qi = 0;
    let mut previous: Option<usize> = None;
    for (i, c) in lower.iter().enumerate() {
        if qi < query.len() && *c == query[qi] {
            score += 1;
            if previous == Some(i.wrapping_sub(1)) {
                score += 5;
            }
            if i >= name_start {
                score += 3;
            }
            if i == name_start {
                score += 8;
            }
            previous = Some(i);
            qi += 1;
        }
    }
    (qi == query.len()).then(|| score * 1000 - lower.len() as i64)
}

impl Ide {
    /// Char ranges of matches in a document, at most
    /// [`MAX_DOCUMENT_MATCHES`].
    pub fn find_in_document(
        &self,
        id: DocumentId,
        query: &SearchQuery,
    ) -> Result<Vec<Range<usize>>, String> {
        let doc = self.document(id).ok_or("the document is closed")?;
        let regex = query.compile()?;
        let text = doc.text.text();
        Ok(regex
            .find_iter(&text)
            .filter(|m| !m.as_str().is_empty())
            .take(MAX_DOCUMENT_MATCHES)
            .map(|m| doc.text.byte_to_char(m.start())..doc.text.byte_to_char(m.end()))
            .collect())
    }

    /// Select the next match after the selection, wrapping around.
    pub fn find_next(
        &mut self,
        id: DocumentId,
        query: &SearchQuery,
        backwards: bool,
    ) -> Result<bool, String> {
        let matches = self.find_in_document(id, query)?;
        let doc = self.document(id).ok_or("the document is closed")?;
        let selection = doc.selection;
        let next = if backwards {
            matches
                .iter()
                .rev()
                .find(|r| r.end <= selection.start())
                .or_else(|| matches.last())
        } else {
            matches
                .iter()
                .find(|r| r.start >= selection.end() && *r != &selection.range())
                .or_else(|| matches.first())
        };
        match next.cloned() {
            Some(range) => {
                self.set_selection(id, ide_text::Selection::new(range.start, range.end));
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Replace the selected match (if the selection is a match) and select
    /// the next one. Returns whether something was replaced.
    pub fn replace_next(
        &mut self,
        id: DocumentId,
        query: &SearchQuery,
        replacement: &str,
    ) -> Result<bool, String> {
        let matches = self.find_in_document(id, query)?;
        let doc = self.document(id).ok_or("the document is closed")?;
        let selected = doc.selection.range();
        let replaced = if matches.contains(&selected) {
            let new_text = expand(
                query,
                &doc.text.slice_to_string(selected.clone()),
                replacement,
            )?;
            self.replace_ranges(id, vec![(selected, new_text)], "Replace")?;
            true
        } else {
            false
        };
        self.find_next(id, query, false)?;
        Ok(replaced)
    }

    /// Replace `range` if it is one of the current matches, as one undoable
    /// step, without touching the selection (editors that keep their own
    /// selection, such as the WebView, move to the next match themselves).
    /// Returns whether something was replaced.
    pub fn replace_match(
        &mut self,
        id: DocumentId,
        query: &SearchQuery,
        range: Range<usize>,
        replacement: &str,
    ) -> Result<bool, String> {
        let matches = self.find_in_document(id, query)?;
        if !matches.contains(&range) {
            return Ok(false);
        }
        let doc = self.document(id).ok_or("the document is closed")?;
        let new_text = expand(query, &doc.text.slice_to_string(range.clone()), replacement)?;
        self.replace_ranges(id, vec![(range, new_text)], "Replace")?;
        Ok(true)
    }

    /// Replace every match as one undoable step. Returns the count.
    pub fn replace_all(
        &mut self,
        id: DocumentId,
        query: &SearchQuery,
        replacement: &str,
    ) -> Result<usize, String> {
        let matches = self.find_in_document(id, query)?;
        let doc = self.document(id).ok_or("the document is closed")?;
        let edits = matches
            .iter()
            .map(|r| {
                let found = doc.text.slice_to_string(r.clone());
                expand(query, &found, replacement).map(|t| (r.clone(), t))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let count = edits.len();
        if count > 0 {
            self.replace_ranges(id, edits, "Replace all")?;
        }
        Ok(count)
    }

    pub(crate) fn replace_ranges(
        &mut self,
        id: DocumentId,
        edits: Vec<(Range<usize>, String)>,
        title: &str,
    ) -> Result<(), String> {
        let doc = self.document(id).ok_or("the document is closed")?;
        let proposal = EditProposal {
            kind: Default::default(),
            title: title.to_owned(),
            source: ProposalSource::User,
            explanation: String::new(),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target: ChangeTarget::Document {
                    id,
                    revision: doc.revision(),
                },
                edits: edits
                    .into_iter()
                    .map(|(r, t)| TextChange::chars(r, t))
                    .collect(),
            }],
        };
        self.apply_proposal(&proposal, &|_, _| true)
            .map(|_| ())
            .map_err(|c| {
                c.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            })
    }

    /// A reviewable proposal replacing every hit of the last search. Each
    /// edit carries the matched text, so a file that changed since the
    /// search is refused rather than edited blindly.
    pub fn proposal_from_search(
        &self,
        query: &SearchQuery,
        replacement: &str,
    ) -> Result<EditProposal, String> {
        self.proposal_from_search_with(query, replacement, &ReplaceOptions::default())
    }

    /// [`Ide::proposal_from_search`] with options: hits left out, and case
    /// preservation (P4-018). Applied, the proposal is one workspace
    /// transaction and one undo step.
    pub fn proposal_from_search_with(
        &self,
        query: &SearchQuery,
        replacement: &str,
        options: &ReplaceOptions,
    ) -> Result<EditProposal, String> {
        let SearchState::Done(results) = &self.search.state else {
            return Err("search first".into());
        };
        let mut changes: Vec<FileChange> = Vec::new();
        for hit in &results.hits {
            if options
                .excluded
                .contains(&(hit.path.clone(), hit.line, hit.columns.start))
            {
                continue;
            }
            if self.source_origin(&hit.path).read_only() {
                continue; // a dependency cache is never edited
            }
            let found: String = hit
                .preview
                .chars()
                .skip(hit.columns.start)
                .take(hit.columns.len())
                .collect();
            if found.chars().count() != hit.columns.len() {
                continue; // beyond the stored preview; not replaceable here
            }
            let mut new_text = expand(query, &found, replacement)?;
            if options.preserve_case {
                new_text = preserve_case(&found, &new_text);
            }
            let edit = TextChange {
                range: super::transaction::ChangeRange::LineColumns {
                    line: hit.line,
                    columns: hit.columns.clone(),
                },
                new_text,
                expected: Some(found),
            };
            let target = match self.documents.values().find(|d| d.path == hit.path) {
                Some(doc) => ChangeTarget::Document {
                    id: doc.id,
                    revision: doc.revision(),
                },
                None => ChangeTarget::File {
                    path: hit.path.clone(),
                    version: None,
                },
            };
            match changes.iter_mut().find(|c| c.target == target) {
                Some(change) => change.edits.push(edit),
                None => changes.push(FileChange {
                    target,
                    edits: vec![edit],
                }),
            }
        }
        Ok(EditProposal {
            kind: crate::transaction::ChangeKind::Textual,
            title: format!("Replace \"{}\" with \"{replacement}\"", query.pattern),
            source: ProposalSource::User,
            explanation: format!(
                "{} matches in {} files",
                changes.iter().map(|c| c.edits.len()).sum::<usize>(),
                changes.len()
            ),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes,
        })
    }

    /// Search the open folder in the background; cancels a running search.
    /// Results arrive as [`IdeEvent::Changed`] and [`Ide::search_state`].
    pub fn search_workspace(
        &mut self,
        query: &SearchQuery,
        limits: SearchLimits,
    ) -> Result<(), String> {
        self.search_in(
            query,
            &crate::search_targets::SearchTarget::Workspace,
            limits,
        )
    }

    /// Search `target` (P4-018): the one entry point behind every scope.
    /// A project scope walks only the project's folders. The query is
    /// remembered in the workspace's private search history.
    pub fn search_in(
        &mut self,
        query: &SearchQuery,
        target: &crate::search_targets::SearchTarget,
        limits: SearchLimits,
    ) -> Result<(), String> {
        let regex = query.compile()?;
        let mut user_scope = query.scope.clone();
        let plan = self.search_plan(target, &mut user_scope)?;
        let scope = ScopeFilter::compile(&user_scope)?;
        let index = self.text_query(query);
        let at = std::time::SystemTime::now();
        self.start_walk(Some(regex), &user_scope, scope, limits, index, plan)
            .map_err(|e| e.to_string())?;
        self.search.asked = Some(Asked {
            query: query.clone(),
            target: target.clone(),
            limits,
            revisions: self.document_revisions(),
            at,
        });
        self.search.changed.clear();
        self.search.overflow = false;
        self.search.refreshing = None;
        self.remember_search(query, target);
        Ok(())
    }

    /// The target of the shown (or running) results.
    pub fn search_target(&self) -> Option<&crate::search_targets::SearchTarget> {
        self.search.asked.as_ref().map(|a| &a.target)
    }

    fn document_revisions(&self) -> HashMap<PathBuf, ide_text::Revision> {
        self.documents
            .values()
            .map(|d| (d.path.clone(), d.revision()))
            .collect()
    }

    /// Files the watcher reported changed: kept for a refresh while
    /// results are shown (bookkeeping only; nothing is read).
    ///
    /// `rechecked` are paths polling reads again without knowing that they
    /// changed: they count when modified after the search was asked.
    pub(crate) fn search_paths_changed(
        &mut self,
        paths: &[PathBuf],
        rechecked: &BTreeSet<PathBuf>,
        rescan: bool,
    ) {
        if self.search.asked.is_none() || self.search.overflow {
            return;
        }
        if rescan {
            self.search.overflow = true;
            self.mark(crate::invalidations::Invalidation::Search);
            return;
        }
        let asked_at = self.search.asked.as_ref().map(|a| a.at);
        let unchanged = |path: &PathBuf| {
            rechecked.contains(path)
                && std::fs::metadata(path)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| asked_at.is_some_and(|at| t < at))
        };
        let before = self.search.changed.len();
        for path in paths {
            if unchanged(path) {
                continue;
            }
            self.search.changed.insert(path.clone());
            if self.search.changed.len() > MAX_REFRESH_FILES {
                self.search.changed.clear();
                self.search.overflow = true;
                break;
            }
        }
        if self.search.overflow || self.search.changed.len() != before {
            self.mark(crate::invalidations::Invalidation::Search);
        }
    }

    /// Files changed or edited since the results: reported, then
    /// [`Ide::refresh_search`] re-reads only them.
    fn search_stale_paths(&self) -> Option<Vec<PathBuf>> {
        let asked = self.search.asked.as_ref()?;
        if self.search.overflow {
            return None;
        }
        let mut paths: HashSet<PathBuf> = self.search.changed.clone();
        for doc in self.documents.values() {
            match asked.revisions.get(&doc.path) {
                Some(rev) if *rev == doc.revision() => {}
                // Opened since: only its unsaved edits are new.
                None if !doc.is_dirty() => {}
                _ => {
                    paths.insert(doc.path.clone());
                }
            }
        }
        let mut paths: Vec<PathBuf> = paths.into_iter().collect();
        paths.sort();
        Some(paths)
    }

    /// Whether the shown results still match the files.
    pub fn search_freshness(&self) -> SearchFreshness {
        if !matches!(self.search.state, SearchState::Done(_)) || self.search.asked.is_none() {
            return SearchFreshness::Current;
        }
        match self.search_stale_paths() {
            None => SearchFreshness::TooMany,
            Some(p) if p.len() > MAX_REFRESH_FILES => SearchFreshness::TooMany,
            Some(p) if p.is_empty() => SearchFreshness::Current,
            Some(p) => SearchFreshness::Changed(p.len()),
        }
    }

    /// Whether a refresh is reading changed files.
    pub fn search_refreshing(&self) -> bool {
        self.search.refreshing.is_some()
    }

    /// Bring the shown results up to date: re-read the files that changed
    /// in the background and replace their hits, or search again when
    /// too many changed. Asked by the Search view while it is shown, so
    /// nothing runs while it is hidden.
    pub fn refresh_search(&mut self) -> Result<(), String> {
        if self.search.refreshing.is_some() || !matches!(self.search.state, SearchState::Done(_)) {
            return Ok(());
        }
        let Some(asked) = self.search.asked.clone() else {
            return Ok(());
        };
        let paths = match self.search_stale_paths() {
            Some(p) if p.len() <= MAX_REFRESH_FILES => p,
            _ => return self.search_in(&asked.query, &asked.target, asked.limits),
        };
        if paths.is_empty() {
            return Ok(());
        }
        let regex = asked.query.compile()?;
        let mut user_scope = asked.query.scope.clone();
        let mut plan = self.search_plan(&asked.target, &mut user_scope)?;
        plan.refresh = Some(paths.clone());
        let scope = ScopeFilter::compile(&user_scope)?;
        let open = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.rope().clone()))
            .collect();
        let job = self.search_job(
            Some(regex),
            &user_scope,
            scope,
            open,
            None,
            asked.limits,
            Arc::new(AtomicBool::new(false)),
            None,
            None,
            plan,
        );
        let id = self
            .background
            .submit(Job::Search(job))
            .map_err(|e| e.to_string())?;
        self.jobs.insert(
            id,
            PendingJob::Search {
                epoch: self.workspace_epoch,
                generation: Some(self.search.generation),
                refresh: true,
            },
        );
        for path in &paths {
            self.search.changed.remove(path);
        }
        self.search.refreshing = Some((paths, self.document_revisions()));
        self.mark(crate::invalidations::Invalidation::Search);
        Ok(())
    }

    pub(super) fn finish_search_refresh(
        &mut self,
        epoch: u64,
        generation: Option<u64>,
        output: SearchOutput,
        events: &mut Vec<IdeEvent>,
    ) {
        if epoch != self.workspace_epoch || generation != Some(self.search.generation) {
            return;
        }
        let Some((paths, revisions)) = self.search.refreshing.take() else {
            return;
        };
        let SearchOutput::Text(fresh) = output else {
            return;
        };
        let SearchState::Done(results) = &mut self.search.state else {
            return;
        };
        let limit = self
            .search
            .asked
            .as_ref()
            .map_or(SearchLimits::default().max_matches, |a| {
                a.limits.max_matches
            });
        splice_hits(&mut results.hits, &paths, fresh.hits, limit);
        if let Some(asked) = &mut self.search.asked {
            for path in &paths {
                match revisions.get(path) {
                    Some(rev) => {
                        asked.revisions.insert(path.clone(), *rev);
                    }
                    None => {
                        asked.revisions.remove(path);
                    }
                }
            }
        }
        self.mark(crate::invalidations::Invalidation::Search);
        events.push(IdeEvent::Changed);
    }

    /// Stop the running search; its partial results are dropped.
    pub fn cancel_search(&mut self) {
        self.mark(crate::invalidations::Invalidation::Search);
        if let Some(cancel) = self.search.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.search.progress = None;
        if self.search.state == SearchState::Running {
            self.search.state = SearchState::Idle;
        }
    }

    pub fn search_state(&self) -> &SearchState {
        &self.search.state
    }

    /// While a search runs: the hits found so far and the files searched.
    pub fn search_partial(&self) -> Option<(Vec<SearchHit>, usize)> {
        if self.search.state != SearchState::Running {
            return None;
        }
        let progress = self.search.progress.as_ref()?;
        let hits = progress
            .hits
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        Some((hits, progress.files.load(Ordering::Relaxed)))
    }

    /// While a search runs: how many hits and files so far (cheap).
    pub fn search_partial_count(&self) -> Option<(usize, usize)> {
        if self.search.state != SearchState::Running {
            return None;
        }
        let progress = self.search.progress.as_ref()?;
        Some((progress.len(), progress.files.load(Ordering::Relaxed)))
    }

    /// New partial hits since the last call (from [`Ide::poll`]).
    pub(super) fn search_progressed(&mut self) -> bool {
        let Some(progress) = &self.search.progress else {
            return false;
        };
        if self.search.state != SearchState::Running {
            return false;
        }
        let len = progress.len();
        let changed = len != self.search.progress_seen;
        self.search.progress_seen = len;
        if changed {
            self.mark(crate::invalidations::Invalidation::Search);
        }
        changed
    }

    /// Start listing the folder's files for quick open (cached until the
    /// folder changes).
    pub fn request_file_list(&mut self) -> Result<(), Busy> {
        if (self.search.files.is_some() && !self.search.files_stale) || self.search.listing {
            return Ok(());
        }
        self.search.listing = true;
        let result = self.start_walk(
            None,
            &SearchScope::default(),
            ScopeFilter::default(),
            SearchLimits::default(),
            None,
            Default::default(),
        );
        if result.is_err() {
            self.search.listing = false;
        }
        result
    }

    /// Whether the quick-open file list has arrived (else
    /// [`Ide::quick_open`] is empty).
    pub fn file_list_ready(&self) -> bool {
        self.search.files.is_some()
    }

    /// The listed files of the open folders (exclusions honoured); empty
    /// until [`Ide::request_file_list`] has brought them.
    pub(crate) fn listed_files(&self) -> &[PathBuf] {
        self.search.files.as_deref().unwrap_or_default()
    }

    /// Files matching a quick-open query, best first. Empty until the list
    /// requested with [`Ide::request_file_list`] has arrived.
    pub fn quick_open(&self, query: &str, limit: usize) -> Vec<PathBuf> {
        let Some(files) = &self.search.files else {
            return Vec::new();
        };
        // Shown (and scored) as the path inside its root, prefixed with the
        // root's label when several roots are open. Scored with '/' between
        // components on every platform, and a '\\' typed on Windows counts
        // as '/', so "src/util.rs" finds `src\\util.rs` there too.
        let multi = self.roots().len() > 1;
        let query = if cfg!(windows) {
            query.replace('\\', "/")
        } else {
            query.to_owned()
        };
        let mut scored: Vec<(i64, &PathBuf)> = files
            .iter()
            .filter_map(|p| {
                let shown = match self.owner_root(p) {
                    Some(r) => {
                        let rel = slash(p.strip_prefix(r.root()).unwrap_or(p));
                        if multi {
                            format!("{}/{rel}", r.label())
                        } else {
                            rel
                        }
                    }
                    None => p.to_string_lossy().into_owned(),
                };
                fuzzy_score(&query, &shown).map(|s| (s, p))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
        scored
            .into_iter()
            .take(limit)
            .map(|(_, p)| p.clone())
            .collect()
    }

    /// Turn the text search index on or off (`search.text_index`) and
    /// save it.
    pub fn set_text_index(&mut self, on: bool) -> Result<(), String> {
        let mut next = self.settings.clone();
        next.search.text_index = on;
        next.save(&self.config_paths().settings())
            .map_err(|e| e.to_string())?;
        self.settings = next;
        self.text_index_sync(on);
        Ok(())
    }

    /// Turn the symbol index on or off (`search.symbol_index`) and save
    /// it.
    pub fn set_symbol_index(&mut self, on: bool) -> Result<(), String> {
        let mut next = self.settings.clone();
        next.search.symbol_index = on;
        next.save(&self.config_paths().settings())
            .map_err(|e| e.to_string())?;
        self.settings = next;
        self.symbol_index_sync(on);
        Ok(())
    }

    /// Whether the quick-open list came from the index (else a walk).
    pub fn file_list_from_index(&self) -> bool {
        self.search.files_from_index
    }

    /// Whether the folder changed since the quick-open list was made (it
    /// is still served; [`Ide::request_file_list`] lists again).
    pub fn file_list_stale(&self) -> bool {
        self.search.files_stale
    }

    /// Forget cached files (a different set of folders).
    pub(super) fn invalidate_file_list(&mut self) {
        self.mark(crate::invalidations::Invalidation::Search);
        self.search.files = None;
        self.search.files_stale = false;
        self.search.relist = false;
        self.search.listing = false;
    }

    /// Files were created, renamed or deleted: keep serving the current
    /// list, marked stale, until a new listing replaces it.
    pub(super) fn refresh_file_list(&mut self) {
        if self.search.listing {
            self.search.relist = true;
        } else if self.search.files.is_some() && !self.search.files_stale {
            self.search.files_stale = true;
            self.mark(crate::invalidations::Invalidation::Search);
        }
    }

    /// Put the caret at a one-based line (and column), clamped to the
    /// document, on a character boundary.
    pub fn go_to_line(&mut self, id: DocumentId, line: usize, column: Option<usize>) {
        let Some(doc) = self.document(id) else {
            return;
        };
        let last = doc.text.len_lines().saturating_sub(1);
        let line = line.saturating_sub(1).min(last);
        let column = column.unwrap_or(1).saturating_sub(1);
        let offset = doc
            .text
            .position_to_char(ide_text::TextPosition::new(line, column));
        let offset = doc.text.snap_to_grapheme(offset);
        self.set_selection(id, ide_text::Selection::caret(offset));
    }

    #[allow(clippy::too_many_arguments)]
    fn search_job(
        &self,
        regex: Option<Regex>,
        query: &SearchScope,
        scope: ScopeFilter,
        open: HashMap<PathBuf, ide_text::Rope>,
        progress: Option<Arc<SearchProgress>>,
        limits: SearchLimits,
        cancel: Arc<AtomicBool>,
        index: Option<crate::indexing::text::TextQuery>,
        listing: Option<Arc<ide_index_store::IndexStore>>,
        plan: crate::search_targets::WalkPlan,
    ) -> SearchJob {
        SearchJob {
            roots: self
                .roots()
                .iter()
                .map(|r| r.root().to_path_buf())
                .collect(),
            regex,
            exclusions: self.exclusions.clone(),
            consumer: crate::exclusions::Consumer::Search {
                include_ignored: query.include_ignored,
            },
            labels: self.roots().iter().map(|r| r.label().to_owned()).collect(),
            scope,
            open,
            visited: Mutex::new(HashSet::new()),
            progress,
            limits,
            cancel,
            index,
            listing,
            plan: Box::new(plan),
        }
    }

    /// A listing of every searched file (the ignore rules of Find in Files)
    /// to run on a worker, without touching Find in Files' own state
    /// (P4-017). Run it with [`SearchJob::run`]; it answers
    /// [`SearchOutput::Files`].
    pub(crate) fn file_listing_job(
        &self,
        limits: SearchLimits,
        cancel: Arc<AtomicBool>,
    ) -> Result<SearchJob, String> {
        let query = SearchScope::default();
        let scope = ScopeFilter::compile(&query)?;
        Ok(self.search_job(
            None,
            &query,
            scope,
            HashMap::new(),
            None,
            limits,
            cancel,
            None,
            None,
            Default::default(),
        ))
    }

    /// A listing of the files of `target` (the plans and ignore rules of
    /// Find in Files) to run on a worker (structural search, P4-019).
    pub(crate) fn plan_listing_job(
        &mut self,
        target: &crate::search_targets::SearchTarget,
        limits: SearchLimits,
        cancel: Arc<AtomicBool>,
    ) -> Result<SearchJob, String> {
        let mut query = SearchScope::default();
        let plan = self.search_plan(target, &mut query)?;
        let scope = ScopeFilter::compile(&query)?;
        Ok(self.search_job(
            None,
            &query,
            scope,
            HashMap::new(),
            None,
            limits,
            cancel,
            None,
            None,
            plan,
        ))
    }

    /// A whole-word, case-sensitive search for `name` to run on a worker
    /// (textual reference candidates, P4-006): the same matcher, ignore
    /// rules, unsaved buffers and text index as Find in Files, without
    /// touching Find in Files' own state.
    pub(crate) fn word_search_job(
        &self,
        name: &str,
        limits: SearchLimits,
        cancel: Arc<AtomicBool>,
    ) -> Result<SearchJob, String> {
        let query = SearchQuery {
            pattern: name.to_owned(),
            regex: false,
            case_sensitive: true,
            whole_word: true,
            scope: SearchScope::default(),
        };
        let regex = query.compile()?;
        let scope = ScopeFilter::compile(&query.scope)?;
        let index = self.text_query(&query);
        let open = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.rope().clone()))
            .collect();
        Ok(self.search_job(
            Some(regex),
            &query.scope,
            scope,
            open,
            None,
            limits,
            cancel,
            index,
            None,
            Default::default(),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn start_walk(
        &mut self,
        regex: Option<Regex>,
        query: &SearchScope,
        scope: ScopeFilter,
        limits: SearchLimits,
        index: Option<crate::indexing::text::TextQuery>,
        plan: crate::search_targets::WalkPlan,
    ) -> Result<(), Busy> {
        let listing = if regex.is_none() {
            self.index_listing_store()
        } else {
            None
        };
        if self.roots().is_empty() {
            return Ok(());
        }
        let text = regex.is_some();
        let cancel = Arc::new(AtomicBool::new(false));
        let progress = text.then(|| Arc::new(SearchProgress::new(Arc::clone(&self.waker))));
        // Rope snapshots share structure with the live documents.
        let open = if text {
            self.documents
                .values()
                .filter(|d| d.is_dirty())
                .map(|d| (d.path.clone(), d.text.rope().clone()))
                .collect()
        } else {
            HashMap::new()
        };
        let job = self.search_job(
            regex,
            query,
            scope,
            open,
            progress.clone(),
            limits,
            Arc::clone(&cancel),
            index,
            listing,
            plan,
        );
        let id = self.background.submit(Job::Search(job))?;
        let generation = text.then(|| {
            self.cancel_search();
            self.search.cancel = Some(cancel);
            self.search.progress = progress;
            self.search.progress_seen = 0;
            self.search.state = SearchState::Running;
            self.mark(crate::invalidations::Invalidation::Search);
            self.search.generation += 1;
            self.search.generation
        });
        self.jobs.insert(
            id,
            PendingJob::Search {
                epoch: self.workspace_epoch,
                generation,
                refresh: false,
            },
        );
        Ok(())
    }

    pub(super) fn finish_search(
        &mut self,
        epoch: u64,
        generation: Option<u64>,
        output: SearchOutput,
        events: &mut Vec<IdeEvent>,
    ) {
        if epoch != self.workspace_epoch {
            return;
        }
        if generation.is_some_and(|g| g != self.search.generation) {
            return; // a newer search replaced this one
        }
        match output {
            SearchOutput::Files(files, _, from_index) => {
                self.mark(crate::invalidations::Invalidation::Search);
                self.search.listing = false;
                self.search.files = Some(files);
                self.search.files_from_index = from_index;
                self.search.files_stale = std::mem::take(&mut self.search.relist);
            }
            SearchOutput::Text(results) => {
                if results.cancelled || self.search.state != SearchState::Running {
                    return;
                }
                self.search.cancel = None;
                self.search.progress = None;
                self.search.state = SearchState::Done(results);
                self.mark(crate::invalidations::Invalidation::Search);
            }
        }
        events.push(IdeEvent::Changed);
    }
}

/// Replace the hits of `paths` with `fresh` (their new hits): each file's
/// hits take the place of its old ones, or go at the end for a file that
/// had none. At most `limit` hits are kept.
fn splice_hits(hits: &mut Vec<SearchHit>, paths: &[PathBuf], fresh: Vec<SearchHit>, limit: usize) {
    let refreshed: HashSet<&PathBuf> = paths.iter().collect();
    let mut by_path: HashMap<PathBuf, Vec<SearchHit>> = HashMap::new();
    for hit in fresh {
        by_path.entry(hit.path.clone()).or_default().push(hit);
    }
    let covered = |path: &PathBuf| {
        refreshed.contains(path)
            || path
                .parent()
                .is_some_and(|p| refreshed.contains(&p.to_path_buf()))
    };
    let mut out = Vec::with_capacity(hits.len());
    for hit in hits.drain(..) {
        if covered(&hit.path) {
            if let Some(new) = by_path.remove(&hit.path) {
                out.extend(new);
            }
        } else {
            out.push(hit);
        }
    }
    let mut rest: Vec<(PathBuf, Vec<SearchHit>)> = by_path.into_iter().collect();
    rest.sort_by(|a, b| a.0.cmp(&b.0));
    for (_, new) in rest {
        out.extend(new);
    }
    out.truncate(limit);
    *hits = out;
}

/// `replacement` in the case of `found`: all upper, all lower, or a
/// capital first letter; anything else (mixed case) is left as typed.
pub fn preserve_case(found: &str, replacement: &str) -> String {
    let letters: Vec<char> = found.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return replacement.to_owned();
    }
    let upper = letters.iter().all(|c| c.is_uppercase());
    let lower = letters.iter().all(|c| c.is_lowercase());
    if upper && letters.len() > 1 {
        return replacement.to_uppercase();
    }
    if lower {
        return replacement.to_lowercase();
    }
    let first_upper = letters[0].is_uppercase();
    let rest_lower = letters[1..].iter().all(|c| c.is_lowercase());
    if first_upper && (rest_lower || upper) {
        let mut chars = replacement.chars();
        return match chars.next() {
            Some(c) => c.to_uppercase().chain(chars).collect(),
            None => String::new(),
        };
    }
    replacement.to_owned()
}

/// The replacement text for one match: `$1`-style groups in regex mode.
fn expand(query: &SearchQuery, found: &str, replacement: &str) -> Result<String, String> {
    if !query.regex {
        return Ok(replacement.to_owned());
    }
    let regex = query.compile()?;
    Ok(regex.replace(found, replacement).into_owned())
}

#[derive(Debug, Default)]
pub(crate) struct SearchStateHolder {
    state: SearchState,
    cancel: Option<Arc<AtomicBool>>,
    files: Option<Vec<PathBuf>>,
    /// The folder changed since `files` was listed: still served (quick
    /// open stays usable) while a new listing runs.
    files_stale: bool,
    /// A change arrived while a listing was running: the result it brings
    /// may predate the change.
    relist: bool,
    listing: bool,
    /// Whether `files` came from the index's listings.
    files_from_index: bool,
    generation: u64,
    progress: Option<Arc<SearchProgress>>,
    progress_seen: usize,
    /// What the shown results answer (P4-018), for refreshes and replace.
    asked: Option<Asked>,
    /// Files the watcher reported changed since the results (bounded by
    /// [`MAX_REFRESH_FILES`]; beyond it `overflow`).
    changed: HashSet<PathBuf>,
    /// Too many files changed to refresh one by one: search again.
    overflow: bool,
    /// The files a running refresh reads, and the document revisions it
    /// saw.
    refreshing: Option<(Vec<PathBuf>, HashMap<PathBuf, ide_text::Revision>)>,
}

/// The search the shown results answer.
#[derive(Debug, Clone)]
struct Asked {
    query: SearchQuery,
    target: crate::search_targets::SearchTarget,
    limits: SearchLimits,
    /// Open documents' revisions when the results were last brought up to
    /// date.
    revisions: HashMap<PathBuf, ide_text::Revision>,
    /// Before its files were read.
    at: std::time::SystemTime,
}

/// Changed files a refresh reads one by one; more searches again.
pub const MAX_REFRESH_FILES: usize = 256;
/// Entries of a reported folder a refresh looks at.
const MAX_REFRESH_FOLDER_ENTRIES: usize = 1024;

/// How current the shown results are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchFreshness {
    /// No results, or nothing changed since.
    Current,
    /// This many files changed or were edited since: a refresh re-reads
    /// only them.
    Changed(usize),
    /// So many files changed that a refresh searches again.
    TooMany,
}

/// Replace options (P4-018).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReplaceOptions {
    /// Give each replacement the case of the text it replaces (all upper,
    /// all lower, or a capital first letter).
    pub preserve_case: bool,
    /// Hits left out, by path, line and first column.
    pub excluded: HashSet<(PathBuf, usize, usize)>,
}

/// `/`-separated relative path.
fn slash(path: &Path) -> String {
    let parts: Vec<_> = path.iter().map(|c| c.to_string_lossy()).collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literal_whole_word_and_case_options() {
        let q = SearchQuery {
            pattern: "a.b".into(),
            ..SearchQuery::default()
        };
        assert!(q.compile().unwrap().is_match("A.B"));
        assert!(!q.compile().unwrap().is_match("axb"), "literal dot");
        let q = SearchQuery {
            pattern: "id".into(),
            whole_word: true,
            case_sensitive: true,
            ..SearchQuery::default()
        };
        let r = q.compile().unwrap();
        assert!(r.is_match("an id here"));
        assert!(!r.is_match("idea"));
        assert!(!r.is_match("ID"));
        assert!(SearchQuery::literal("").compile().is_err());
        let bad = SearchQuery {
            pattern: "(".into(),
            regex: true,
            ..SearchQuery::default()
        };
        assert!(bad.compile().is_err());
    }

    #[test]
    fn fuzzy_prefers_file_names_and_runs() {
        let a = fuzzy_score("main", "src/main.rs").unwrap();
        let b = fuzzy_score("main", "src/domain/lib.rs");
        assert!(b.is_none_or(|b| a > b));
        assert!(fuzzy_score("xyz", "src/main.rs").is_none());
        assert!(fuzzy_score("smr", "src/main.rs").is_some());
    }

    #[test]
    fn hits_stream_to_the_progress_and_wake_the_owner() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::workspace::canonicalize(dir.path()).unwrap();
        for n in 0..20 {
            std::fs::write(root.join(format!("f{n}.txt")), "needle\nneedle\n").unwrap();
        }
        let wakes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&wakes);
        let progress = Arc::new(SearchProgress::new(Arc::new(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        })));
        let job = SearchJob {
            roots: vec![root.clone()],
            regex: Some(SearchQuery::literal("needle").compile().unwrap()),
            exclusions: crate::exclusions::Exclusions::with_git(
                [],
                crate::exclusions::GlobalExcludes::None,
            ),
            consumer: crate::exclusions::Consumer::Search {
                include_ignored: false,
            },
            labels: vec!["r".into()],
            scope: ScopeFilter::default(),
            open: HashMap::new(),
            visited: Mutex::new(HashSet::new()),
            progress: Some(Arc::clone(&progress)),
            limits: SearchLimits::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            index: None,
            listing: None,
            plan: Default::default(),
        };
        let SearchOutput::Text(results) = job.run() else {
            panic!("text search")
        };
        assert_eq!(results.hits.len(), 40);
        // Everything found was published as it was found, and the owner
        // was woken (rate-limited, so at least once and at most per file).
        assert_eq!(progress.len(), 40);
        let woken = wakes.load(Ordering::Relaxed);
        assert!((1..=20).contains(&woken), "{woken}");
    }

    #[test]
    fn scope_patterns_follow_their_rules() {
        let scope = |include: &[&str], exclude: &[&str]| {
            ScopeFilter::compile(&SearchScope {
                include: include.iter().map(|s| (*s).to_owned()).collect(),
                exclude: exclude.iter().map(|s| (*s).to_owned()).collect(),
                include_ignored: false,
            })
            .unwrap()
        };
        let names = scope(&["*.rs"], &["target"]);
        assert!(names.accepts("src/a.rs", None));
        assert!(names.accepts("a.rs", None));
        assert!(!names.accepts("a.md", None));
        assert!(!names.enters("target", None));
        assert!(!names.enters("x/target", None));
        assert!(!names.accepts("x/target/a.rs", None));
        let anchored = scope(&["src/*.rs"], &[]);
        assert!(anchored.accepts("src/a.rs", None));
        assert!(!anchored.accepts("src/deep/a.rs", None), "* stops at /");
        assert!(!anchored.accepts("lib/src/a.rs", None));
        let labelled = scope(&["app/src/**"], &[]);
        assert!(labelled.accepts("src/a.rs", Some("app/src/a.rs")));
        assert!(!labelled.accepts("src/a.rs", Some("lib/src/a.rs")));
        let too_many = SearchScope {
            include: vec!["*.rs".into(); MAX_SCOPE_PATTERNS + 1],
            ..SearchScope::default()
        };
        assert!(ScopeFilter::compile(&too_many).is_err());
        let long = SearchScope {
            exclude: vec!["a".repeat(MAX_SCOPE_PATTERN_BYTES + 1)],
            ..SearchScope::default()
        };
        assert!(ScopeFilter::compile(&long).is_err());
    }
}
