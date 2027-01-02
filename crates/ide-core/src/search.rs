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
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use regex::Regex;

use super::transaction::{ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange};
use super::{Ide, IdeEvent, PendingJob};
use crate::background::{Busy, Job};
use crate::documents::DocumentId;
pub use crate::search_job::*;
use crate::subsystem::{Cx, Subsystem};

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
        self.search.within = self.roots.iter().map(|r| r.root().to_path_buf()).collect();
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
        self.search.stop();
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
        self.search.files.as_deref().map_or(&[], Vec::as_slice)
    }

    /// [`Ide::listed_files`] for a job.
    pub(crate) fn listed_files_shared(&self) -> Arc<Vec<PathBuf>> {
        self.search.files.clone().unwrap_or_default()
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

    /// Turn the text index on or off for every workspace
    /// (`search.text_index`) and save it. Off stops the work and removes
    /// this workspace's text index.
    pub fn set_text_index(&mut self, on: bool) -> Result<(), String> {
        let mut next = self.settings.clone();
        next.search.text_index = on;
        self.store_text_index_choice(next, on)
    }

    /// Turn the text index off, or on again, for the open workspace. It
    /// stays off while it is off for every workspace.
    pub fn set_text_index_here(&mut self, on: bool) -> Result<(), String> {
        let key = self.extension_workspace_key();
        if key.is_empty() {
            return Err("Open a folder first: the choice is kept for each workspace.".into());
        }
        let mut next = self.settings.clone();
        let off = &mut next.search.text_index_off;
        if on {
            off.remove(&key);
        } else if !off.contains(&key) && off.len() >= crate::config::MAX_WORKSPACE_PREFERENCES {
            return Err(format!(
                "The choice is kept for at most {} workspaces.",
                crate::config::MAX_WORKSPACE_PREFERENCES
            ));
        } else {
            off.insert(key);
        }
        self.store_text_index_choice(next, on)
    }

    fn store_text_index_choice(
        &mut self,
        next: crate::config::Settings,
        on: bool,
    ) -> Result<(), String> {
        next.save(&self.config_paths().settings())
            .map_err(|e| e.to_string())?;
        self.settings = next;
        self.text_index_choice_changed(on);
        self.mark(crate::invalidations::Invalidation::Settings {
            keys: vec!["search.text_index".into()],
        });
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
        self.listing_of(plan, query, limits, cancel)
    }

    /// The same for the whole folder of a project, also what lies beside
    /// its source folders (the stories beside `src`).
    pub(crate) fn plan_whole_project_job(
        &mut self,
        id: &str,
        limits: SearchLimits,
        cancel: Arc<AtomicBool>,
    ) -> Result<SearchJob, String> {
        let mut query = SearchScope::default();
        let plan = self.whole_project_plan(id, &mut query)?;
        self.listing_of(plan, query, limits, cancel)
    }

    fn listing_of(
        &mut self,
        plan: crate::search_targets::WalkPlan,
        query: SearchScope,
        limits: SearchLimits,
        cancel: Arc<AtomicBool>,
    ) -> Result<SearchJob, String> {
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

    /// Find in Files for `query` in the whole workspace, or in `paths` of
    /// it, to run on a worker (TODO Explorer, P4E-035): its index, ignore
    /// rules and unsaved documents, without touching its own results.
    pub(crate) fn files_search_job(
        &mut self,
        query: &SearchQuery,
        limits: SearchLimits,
        cancel: &Arc<AtomicBool>,
        paths: Option<Vec<PathBuf>>,
    ) -> Result<SearchJob, String> {
        let mut scope = query.scope.clone();
        let mut plan =
            self.search_plan(&crate::search_targets::SearchTarget::Workspace, &mut scope)?;
        // The index may not have seen a file that just changed.
        let index = paths.is_none().then(|| self.text_query(query)).flatten();
        plan.refresh = paths;
        let filter = ScopeFilter::compile(&scope)?;
        let open = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.rope().clone()))
            .collect();
        Ok(self.search_job(
            Some(query.compile()?),
            &scope,
            filter,
            open,
            None,
            limits,
            Arc::clone(cancel),
            index,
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
                self.search.files = Some(Arc::new(files));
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
    files: Option<Arc<Vec<PathBuf>>>,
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
    /// The folders open when it was asked.
    within: Vec<PathBuf>,
    /// Files the watcher reported changed since the results (bounded by
    /// [`MAX_REFRESH_FILES`]; beyond it `overflow`).
    changed: HashSet<PathBuf>,
    /// Too many files changed to refresh one by one: search again.
    overflow: bool,
    /// The files a running refresh reads, and the document revisions it
    /// saw.
    refreshing: Option<(Vec<PathBuf>, HashMap<PathBuf, ide_text::Revision>)>,
}

impl Subsystem for SearchStateHolder {
    /// Results belong to the folders they were found in: they go with any
    /// of them, and another folder never shows them.
    fn roots_changed(&mut self, cx: &mut Cx<'_>) {
        let open = cx.root_paths();
        if self.within.iter().all(|r| open.contains(r)) {
            return;
        }
        self.stop();
        self.within.clear();
        self.state = SearchState::Idle;
        self.asked = None;
        self.refreshing = None;
        self.changed.clear();
        self.overflow = false;
        cx.mark(crate::invalidations::Invalidation::Search);
    }

    fn shutdown(&mut self) {
        self.stop();
    }
}

impl SearchStateHolder {
    /// Ask the running search or refresh to stop.
    fn stop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.progress = None;
    }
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
