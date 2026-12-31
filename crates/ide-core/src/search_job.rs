//! A workspace search as a value (P4-040, ADR 0054): what to look for,
//! where, within which limits, and the job that reads the files on a
//! worker. It holds no state of a session, so whoever needs the words of a
//! folder (symbol references, the index, a stored session) names these
//! types without reaching into the search subsystem ([`crate::search`]).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use regex::{Regex, RegexBuilder};

use crate::workspace_fs::{
    AccessError, EntryKind, RelPath, Visit, WalkBudget, WalkStop, WorkspaceFs,
};

/// Entries of a reported folder a refresh looks at.
pub(crate) const MAX_REFRESH_FOLDER_ENTRIES: usize = 1024;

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
    pub(crate) hits: Mutex<Vec<SearchHit>>,
    pub(crate) files: AtomicUsize,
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
    pub(crate) fn new(waker: Arc<dyn Fn() + Send + Sync>) -> Self {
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

    pub(crate) fn len(&self) -> usize {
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
    /// files that can match. On by default (the owner, 2026-12-31); it
    /// takes 1.1 to 1.6 times the size of a larger project's source.
    pub text_index: bool,
    /// Workspaces without it, by the key their extension preferences use.
    /// Kept here, never read from workspace files. At most
    /// [`crate::config::MAX_WORKSPACE_PREFERENCES`].
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub text_index_off: BTreeSet<String>,
    /// Keep an index of what source files declare, read from their syntax,
    /// so symbol search answers before any language server runs (P4-006).
    /// On by default.
    pub symbol_index: bool,
    /// The defaults this table was written under ([`DEFAULTS`]). Sorite
    /// writes every value, so without it a `false` from the time when the
    /// text index was off for everyone would look like a choice.
    pub defaults: u32,
}

/// 1: the text index was off for everyone; 2: it is on.
pub const DEFAULTS: u32 = 2;

impl Default for SearchSettings {
    fn default() -> Self {
        Self {
            text_index: true,
            text_index_off: BTreeSet::new(),
            symbol_index: true,
            defaults: DEFAULTS,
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
    pub(crate) roots: Vec<PathBuf>,
    /// `None` lists file paths only (quick open).
    pub(crate) regex: Option<Regex>,
    /// The shared ignore service and this walk's policy.
    pub(crate) exclusions: crate::exclusions::Exclusions,
    pub(crate) consumer: crate::exclusions::Consumer,
    /// Root labels, in the order of `roots` (for labelled scope patterns).
    pub(crate) labels: Vec<String>,
    pub(crate) scope: ScopeFilter,
    /// Documents with unsaved changes: searched as edited.
    pub(crate) open: HashMap<PathBuf, ide_text::Rope>,
    /// Open documents the walk reached.
    pub(crate) visited: Mutex<HashSet<PathBuf>>,
    pub(crate) progress: Option<Arc<SearchProgress>>,
    pub(crate) limits: SearchLimits,
    pub(crate) cancel: Arc<AtomicBool>,
    /// The text index to skip files with, when it is open and the pattern
    /// requires trigrams; read on the search thread.
    pub(crate) index: Option<crate::indexing::text::TextQuery>,
    /// For a file listing: the index store whose folder listings answer
    /// instead of a walk, when they are complete.
    pub(crate) listing: Option<Arc<ide_index_store::IndexStore>>,
    /// Which files the search covers (P4-018).
    pub(crate) plan: Box<crate::search_targets::WalkPlan>,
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

/// `/`-separated relative path.
pub(crate) fn slash(path: &Path) -> String {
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
