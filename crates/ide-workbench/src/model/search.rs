//! Find in Files (NF-015, a port of the WebView's SearchView.tsx): the
//! fields, the scope, the results grouped by file with their counts, the
//! rows the tool window draws (only the visible ones are built), keyboard
//! selection, and replace through a reviewed proposal.
//!
//! The core searches in the background over the workspace's files, open
//! documents as edited, with the shared ignore rules and its limits; this
//! model only asks, reads [`Ide::search_state`] / [`Ide::search_partial`]
//! and says what is shown. Results are not copied: rows index into the
//! core's hits. Nothing here runs while the view is hidden: the host calls
//! [`Search::view`] only when it draws the tool window.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ide_core::Ide;

use super::resources::Resources;
use ide_core::documents::DocumentId;
use ide_core::search::{
    ReplaceOptions, SearchFreshness, SearchHit, SearchLimits, SearchQuery, SearchScope, SearchState,
};
use ide_core::search_targets::SearchTarget;
use ide_core::targets::TargetState;
use ide_core::transaction::{ChangeTarget, EditProposal};
use ide_core::workspace_session::{SearchHistoryEntry, SearchSet};

/// Comma- or newline-separated glob patterns, trimmed, empty ones dropped
/// (`parseGlobs`).
pub fn parse_globs(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The scope sent with a search (`scopeOf`): empty when nothing is set.
pub fn scope_of(include: &str, exclude: &str, include_ignored: bool) -> SearchScope {
    SearchScope {
        include: parse_globs(include),
        exclude: parse_globs(exclude),
        include_ignored,
    }
}

/// What the person typed and chose.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Fields {
    pub pattern: String,
    pub replacement: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex: bool,
    /// Files to include and exclude (comma-separated globs).
    pub include: String,
    pub exclude: String,
    pub include_ignored: bool,
    /// The scope fields are shown.
    pub show_scope: bool,
    /// The replace field is shown.
    pub show_replace: bool,
    /// Which files the search covers (P4-018).
    pub scope: ScopeChoice,
    /// Replacements take the case of the text they replace.
    pub preserve_case: bool,
}

/// The scopes the person can pick (P4-018); resolved against the active
/// editor when the search starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScopeChoice {
    #[default]
    Workspace,
    Project,
    ProjectWithDependencies,
    CurrentFile,
    Selection,
    OpenEditors,
    ChangedFiles,
    DependencySources,
}

impl ScopeChoice {
    pub const ALL: [ScopeChoice; 8] = [
        ScopeChoice::Workspace,
        ScopeChoice::Project,
        ScopeChoice::ProjectWithDependencies,
        ScopeChoice::CurrentFile,
        ScopeChoice::Selection,
        ScopeChoice::OpenEditors,
        ScopeChoice::ChangedFiles,
        ScopeChoice::DependencySources,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ScopeChoice::Workspace => "Workspace",
            ScopeChoice::Project => "Project",
            ScopeChoice::ProjectWithDependencies => "Project and dependencies",
            ScopeChoice::CurrentFile => "Current file",
            ScopeChoice::Selection => "Selection",
            ScopeChoice::OpenEditors => "Open editors",
            ScopeChoice::ChangedFiles => "Changed files",
            ScopeChoice::DependencySources => "Dependency sources",
        }
    }

    /// The core target, from the active editor's file and selection
    /// (zero-based line and column in characters).
    pub fn target(self, ide: &Ide, active: &ActiveEditor) -> Result<SearchTarget, String> {
        let file = || {
            active
                .file
                .clone()
                .ok_or_else(|| "Open a file first".to_owned())
        };
        let project = || -> Result<String, String> {
            let path = file().map_err(|_| "Open a file of the project first".to_owned())?;
            ide.project_context_for(&path)
                .map(|p| p.id.clone())
                .ok_or_else(|| "The current file belongs to no project".to_owned())
        };
        Ok(match self {
            ScopeChoice::Workspace => SearchTarget::Workspace,
            ScopeChoice::Project => SearchTarget::Project { id: project()? },
            ScopeChoice::ProjectWithDependencies => {
                SearchTarget::ProjectWithDependencies { id: project()? }
            }
            ScopeChoice::CurrentFile => SearchTarget::File { path: file()? },
            ScopeChoice::Selection => {
                let path = file()?;
                let (start, end) = active
                    .selection
                    .filter(|(a, b)| a != b)
                    .ok_or("Select some text first")?;
                SearchTarget::Selection { path, start, end }
            }
            ScopeChoice::OpenEditors => SearchTarget::OpenEditors,
            ScopeChoice::ChangedFiles => SearchTarget::ChangedFiles,
            ScopeChoice::DependencySources => SearchTarget::DependencySources { id: project()? },
        })
    }
}

/// The active editor, for scopes that depend on it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveEditor {
    pub file: Option<PathBuf>,
    /// Zero-based (line, column) of the selection's start and end.
    pub selection: Option<((usize, usize), (usize, usize))>,
}

impl ActiveEditor {
    /// The active document's file and selection.
    pub fn of(ide: &Ide, doc: Option<DocumentId>) -> Self {
        let Some(doc) = doc.and_then(|d| ide.document(d)) else {
            return Self::default();
        };
        let range = doc.selection.range();
        let at = |c: usize| {
            let p = doc.text.char_to_position(c);
            (p.line, p.column)
        };
        Self {
            file: Some(doc.path.clone()),
            selection: (!range.is_empty()).then(|| (at(range.start), at(range.end))),
        }
    }
}

impl Fields {
    pub fn query(&self) -> SearchQuery {
        SearchQuery {
            pattern: self.pattern.clone(),
            regex: self.regex,
            case_sensitive: self.case_sensitive,
            whole_word: self.whole_word,
            scope: scope_of(&self.include, &self.exclude, self.include_ignored),
        }
    }
}

/// An option toggle of the search field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    MatchCase,
    WholeWord,
    Regex,
    IncludeIgnored,
}

/// One file's hits: indices into the core's hit list, in its order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileGroup {
    pub path: PathBuf,
    /// The path as shown: relative to its root, after the root's label
    /// when several roots are open.
    pub shown: String,
    pub hits: Vec<usize>,
}

/// Hits grouped by file, in the order the core found them (`groupHits`).
pub fn group_hits(hits: &[SearchHit], mut shown: impl FnMut(&Path) -> String) -> Vec<FileGroup> {
    let mut groups: Vec<FileGroup> = Vec::new();
    let mut at: std::collections::HashMap<&Path, usize> = std::collections::HashMap::new();
    for (i, hit) in hits.iter().enumerate() {
        match at.get(hit.path.as_path()) {
            Some(&g) => groups[g].hits.push(i),
            None => {
                at.insert(hit.path.as_path(), groups.len());
                groups.push(FileGroup {
                    path: hit.path.clone(),
                    shown: shown(&hit.path),
                    hits: vec![i],
                });
            }
        }
    }
    groups
}

/// A row of the result tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    /// A file header: group index, expanded.
    File { group: usize, expanded: bool },
    /// A hit: group index and index into the hit list.
    Hit { group: usize, hit: usize },
}

/// Where the search stands, as the tool window says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// Nothing asked yet.
    Idle,
    /// Results stream in.
    Running {
        matches: usize,
        files: usize,
    },
    Done {
        matches: usize,
        files: usize,
        /// Why the core stopped early.
        truncated: Option<String>,
    },
    Failed(String),
}

impl Status {
    /// The status line under the field (the WebView's wording).
    pub fn text(&self) -> String {
        let matches = |n: usize| if n == 1 { "match" } else { "matches" };
        match self {
            Status::Idle => String::new(),
            Status::Running { matches: n, files } => {
                format!("Searching… {n} {} in {files} files so far", matches(*n))
            }
            Status::Done {
                matches: n,
                files,
                truncated,
            } => {
                let mut s = format!("{n} {} in {files} files searched", matches(*n));
                if let Some(why) = truncated {
                    s.push_str(&format!(" ({why})"));
                }
                s
            }
            Status::Failed(message) => message.clone(),
        }
    }
}

/// What the text index did for a finished search: how many files it
/// ruled out, whether it was still building (files it had not covered
/// were read, so results are complete either way), or why it was not
/// used. Nothing when the index is off.
pub fn index_note(ide: &Ide, r: &ide_core::search::SearchResults) -> Option<String> {
    if !ide.text_index_enabled() {
        return None;
    }
    if !r.index_used {
        return Some(
            "Searched every file: the text index needs three letters every match contains, or is not open yet."
                .into(),
        );
    }
    let files = |n: usize| if n == 1 { "file" } else { "files" };
    let mut s = format!(
        "The text index ruled out {} {}.",
        r.files_skipped,
        files(r.files_skipped)
    );
    if ide.indexing_status().is_some_and(|s| s.busy()) {
        s.push_str(" The index is still building: files it has not reached were read.");
    }
    Some(s)
}

/// What one frame of the tool window shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchView {
    pub status: Status,
    pub groups: Vec<FileGroup>,
    /// Every row (headers and visible hits); the host draws a window of it.
    pub rows: Vec<Row>,
    /// An open document changed after the search: results may be stale.
    pub stale: bool,
    /// Whether the text index helped, said under the status (`None` when
    /// the index is off and the search is done or not run).
    pub index_note: Option<String>,
    /// Labels of roots whose machine is disconnected: their files may be
    /// missing from the results.
    pub disconnected: Vec<String>,
}

/// A request to open a hit: the file, a zero-based line and a column in
/// characters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Open {
    pub path: PathBuf,
    pub line: usize,
    pub column: usize,
}

/// Find in Files' state (fields, collapsed files, selection).
#[derive(Debug, Default)]
pub struct Search {
    pub fields: Fields,
    /// Collapsed file groups.
    collapsed: HashSet<PathBuf>,
    /// The selected row, kept by what it shows so streaming does not move
    /// it: a file, or a file and the hit's line and column.
    selected: Option<(PathBuf, Option<(usize, usize)>)>,
    /// The query of the results shown (for replace).
    asked: Option<SearchQuery>,
    /// Hits left out of a replace, by path, line and first column.
    excluded: HashSet<(PathBuf, usize, usize)>,
    /// The workspace's search history and saved sets, read when the
    /// window first needs them and again after they change.
    pub memory: Option<(Vec<SearchHistoryEntry>, Vec<SearchSet>)>,
    /// The name typed for saving the include and exclude fields.
    pub set_name: String,
    /// The Structural mode (P4-019).
    pub structural: super::structural::Structural,
    /// Builds of the view (a hidden view builds none).
    pub builds: u64,
    /// Focus the field on the next frame.
    pub focus: bool,
}

impl Search {
    /// Search for the fields' pattern (cancels a running search).
    pub fn run(&mut self, ide: &mut Ide) -> Result<(), String> {
        self.run_in(ide, &ActiveEditor::default())
    }

    /// Search the chosen scope, resolved against the active editor.
    pub fn run_in(&mut self, ide: &mut Ide, active: &ActiveEditor) -> Result<(), String> {
        let query = self.fields.query();
        if query.pattern.is_empty() {
            return Ok(());
        }
        let target = self.fields.scope.target(ide, active)?;
        ide.search_in(&query, &target, SearchLimits::default())?;
        self.memory = None;
        self.asked = Some(query);
        self.excluded.clear();
        self.collapsed.clear();
        self.selected = None;
        Ok(())
    }

    /// Re-read files changed since the results (the view asks while it is
    /// shown).
    pub fn refresh(&mut self, ide: &mut Ide) -> Result<(), String> {
        ide.refresh_search()
    }

    /// The workspace's search history and saved sets (read once, until
    /// [`Search::forget_memory`]).
    pub fn memory(&mut self, ide: &mut Ide) -> &(Vec<SearchHistoryEntry>, Vec<SearchSet>) {
        self.memory
            .get_or_insert_with(|| (ide.search_history(), ide.search_sets()))
    }

    /// Read the history and sets again next time (they changed).
    pub fn forget_memory(&mut self) {
        self.memory = None;
    }

    /// Fill the fields from a history entry (the scope stays as chosen
    /// when the entry's target was the workspace or another file's).
    pub fn use_history(&mut self, entry: &SearchHistoryEntry) {
        let f = &mut self.fields;
        f.pattern = entry.pattern.clone();
        f.regex = entry.regex;
        f.case_sensitive = entry.case_sensitive;
        f.whole_word = entry.whole_word;
        f.include = entry.include.join(", ");
        f.exclude = entry.exclude.join(", ");
        f.include_ignored = entry.include_ignored;
        f.show_scope |= !entry.include.is_empty() || !entry.exclude.is_empty();
        f.scope = match &entry.target {
            SearchTarget::Workspace => ScopeChoice::Workspace,
            SearchTarget::Project { .. } => ScopeChoice::Project,
            SearchTarget::ProjectWithDependencies { .. } => ScopeChoice::ProjectWithDependencies,
            SearchTarget::File { .. } => ScopeChoice::CurrentFile,
            SearchTarget::Selection { .. } => ScopeChoice::Selection,
            SearchTarget::OpenEditors => ScopeChoice::OpenEditors,
            SearchTarget::ChangedFiles => ScopeChoice::ChangedFiles,
            SearchTarget::DependencySources { .. } => ScopeChoice::DependencySources,
        };
    }

    /// Fill the include and exclude fields from a saved set.
    pub fn use_set(&mut self, set: &SearchSet) {
        self.fields.include = set.include.join(", ");
        self.fields.exclude = set.exclude.join(", ");
        self.fields.show_scope = true;
    }

    /// Save the include and exclude fields under `name`.
    pub fn save_set(&self, ide: &mut Ide, name: &str) -> Result<(), String> {
        ide.save_search_set(SearchSet {
            name: name.to_owned(),
            include: parse_globs(&self.fields.include),
            exclude: parse_globs(&self.fields.exclude),
        })
    }

    /// Whether a hit takes part in a replace.
    pub fn is_included(&self, hit: &SearchHit) -> bool {
        !self
            .excluded
            .contains(&(hit.path.clone(), hit.line, hit.columns.start))
    }

    /// Leave a hit out of a replace, or take it back in.
    pub fn toggle_hit(&mut self, hit: &SearchHit) {
        let key = (hit.path.clone(), hit.line, hit.columns.start);
        if !self.excluded.remove(&key) {
            self.excluded.insert(key);
        }
    }

    /// Hits left out of a replace.
    pub fn excluded_count(&self) -> usize {
        self.excluded.len()
    }

    /// Search for `pattern` (Search Everywhere's hand-over, or the
    /// selection when Find in Files opens).
    pub fn search_for(&mut self, ide: &mut Ide, pattern: &str) -> Result<(), String> {
        self.fields.pattern = pattern.to_owned();
        self.focus = true;
        self.run(ide)
    }

    pub fn cancel(&mut self, ide: &mut Ide) {
        ide.cancel_search();
    }

    /// Flip an option; with results shown, search again (as the WebView).
    pub fn toggle(&mut self, ide: &mut Ide, toggle: Toggle) -> Result<(), String> {
        let f = &mut self.fields;
        let flag = match toggle {
            Toggle::MatchCase => &mut f.case_sensitive,
            Toggle::WholeWord => &mut f.whole_word,
            Toggle::Regex => &mut f.regex,
            Toggle::IncludeIgnored => &mut f.include_ignored,
        };
        *flag = !*flag;
        if !matches!(ide.search_state(), SearchState::Idle) && !self.fields.pattern.is_empty() {
            self.run(ide)?;
        }
        Ok(())
    }

    /// The hits the core has now: final results, or those found so far.
    pub fn hits(ide: &Ide) -> std::borrow::Cow<'_, [SearchHit]> {
        match ide.search_state() {
            SearchState::Done(r) => std::borrow::Cow::Borrowed(&r.hits),
            SearchState::Running => std::borrow::Cow::Owned(
                ide.search_partial()
                    .map(|(hits, _)| hits)
                    .unwrap_or_default(),
            ),
            _ => std::borrow::Cow::Borrowed(&[]),
        }
    }

    /// What the tool window shows now, for `hits` (from [`Search::hits`]).
    pub fn view(&mut self, ide: &Ide, hits: &[SearchHit]) -> SearchView {
        self.builds += 1;
        let status = match ide.search_state() {
            SearchState::Idle => Status::Idle,
            SearchState::Running => {
                let (matches, files) = ide.search_partial_count().unwrap_or((0, 0));
                Status::Running { matches, files }
            }
            SearchState::Done(r) => Status::Done {
                matches: r.hits.len(),
                files: r.files_searched,
                truncated: r.truncated.clone(),
            },
            SearchState::Failed(m) => Status::Failed(m.clone()),
        };
        let mut resources = Resources::default();
        resources.set_roots(Resources::local_roots(ide));
        let groups = group_hits(hits, |p| shown_path(&mut resources, ide, p));
        let rows = self.rows(&groups, hits);
        let freshness = ide.search_freshness();
        let stale = matches!(status, Status::Done { .. }) && freshness != SearchFreshness::Current;
        let disconnected = ide
            .roots()
            .iter()
            .filter(|r| {
                ide.target_status(&ide.target_of(r.root()))
                    .is_some_and(|s| s.state == TargetState::Disconnected)
            })
            .map(|r| r.label().to_owned())
            .collect();
        let index_note = match ide.search_state() {
            SearchState::Done(r) => index_note(ide, r),
            _ => None,
        };
        SearchView {
            status,
            groups,
            rows,
            stale,
            index_note,
            disconnected,
        }
    }

    fn rows(&self, groups: &[FileGroup], _hits: &[SearchHit]) -> Vec<Row> {
        let mut rows = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            let expanded = !self.collapsed.contains(&group.path);
            rows.push(Row::File { group: g, expanded });
            if expanded {
                rows.extend(group.hits.iter().map(|&hit| Row::Hit { group: g, hit }));
            }
        }
        rows
    }

    /// Expand or collapse a file's hits.
    pub fn toggle_file(&mut self, path: &Path) {
        if !self.collapsed.remove(path) {
            self.collapsed.insert(path.to_path_buf());
        }
    }

    pub fn is_selected(&self, row: Row, view: &SearchView, hits: &[SearchHit]) -> bool {
        self.selected.is_some() && self.selected == row_key(row, view, hits)
    }

    /// Select a row (a click).
    pub fn select(&mut self, row: Row, view: &SearchView, hits: &[SearchHit]) {
        self.selected = row_key(row, view, hits);
    }

    /// The selected row's index in `view.rows`.
    pub fn selected_index(&self, view: &SearchView, hits: &[SearchHit]) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        view.rows
            .iter()
            .position(|&r| row_key(r, view, hits).as_ref() == Some(selected))
    }

    /// Move the selection by `delta` rows (Up/Down), clamped.
    pub fn move_selection(&mut self, delta: isize, view: &SearchView, hits: &[SearchHit]) {
        if view.rows.is_empty() {
            return;
        }
        let next = match self.selected_index(view, hits) {
            Some(i) => i.saturating_add_signed(delta).min(view.rows.len() - 1),
            None if delta < 0 => view.rows.len() - 1,
            None => 0,
        };
        self.selected = row_key(view.rows[next], view, hits);
    }

    /// Left collapses the selected file (or goes to a hit's file), Right
    /// expands it.
    pub fn expand_selected(&mut self, expand: bool, view: &SearchView, hits: &[SearchHit]) {
        let Some(i) = self.selected_index(view, hits) else {
            return;
        };
        match view.rows[i] {
            Row::File { group, expanded } => {
                if expanded != expand {
                    self.toggle_file(&view.groups[group].path.clone());
                }
            }
            Row::Hit { group, .. } if !expand => {
                self.selected = Some((view.groups[group].path.clone(), None));
            }
            Row::Hit { .. } => {}
        }
    }

    /// Enter on a row: a hit opens; a file expands or collapses.
    pub fn activate(&mut self, row: Row, view: &SearchView, hits: &[SearchHit]) -> Option<Open> {
        self.selected = row_key(row, view, hits);
        match row {
            Row::File { group, .. } => {
                self.toggle_file(&view.groups[group].path.clone());
                None
            }
            Row::Hit { hit, .. } => {
                let h = hits.get(hit)?;
                Some(Open {
                    path: h.path.clone(),
                    line: h.line,
                    column: h.columns.start,
                })
            }
        }
    }

    /// The selected row, if any.
    pub fn selected_row(&self, view: &SearchView, hits: &[SearchHit]) -> Option<Row> {
        self.selected_index(view, hits).map(|i| view.rows[i])
    }

    /// A reviewable proposal replacing every hit with the replacement
    /// (`only`: the hits in that file).
    pub fn replace(&self, ide: &Ide, only: Option<&Path>) -> Result<EditProposal, String> {
        let query = self.asked.as_ref().ok_or("search first")?;
        let options = ReplaceOptions {
            preserve_case: self.fields.preserve_case,
            excluded: self.excluded.clone(),
        };
        let mut proposal =
            ide.proposal_from_search_with(query, &self.fields.replacement, &options)?;
        if let Some(path) = only {
            proposal.changes.retain(|c| match &c.target {
                ChangeTarget::Document { id, .. } => {
                    ide.document(*id).is_some_and(|d| d.path == path)
                }
                ChangeTarget::File { path: p, .. } => p == path,
                _ => false,
            });
            let edits: usize = proposal.changes.iter().map(|c| c.edits.len()).sum();
            proposal.explanation = format!(
                "{edits} {} in {}",
                if edits == 1 { "match" } else { "matches" },
                path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into()
                )
            );
        }
        if proposal.changes.is_empty() {
            return Err("Nothing to replace".into());
        }
        Ok(proposal)
    }
}

/// What a row is kept by: its file, and for a hit its line and column.
pub fn row_key(
    row: Row,
    view: &SearchView,
    hits: &[SearchHit],
) -> Option<(PathBuf, Option<(usize, usize)>)> {
    match row {
        Row::File { group, .. } => Some((view.groups.get(group)?.path.clone(), None)),
        Row::Hit { hit, .. } => {
            let h = hits.get(hit)?;
            Some((h.path.clone(), Some((h.line, h.columns.start))))
        }
    }
}

/// A path as lists show it: relative to its root, after the root's
/// label when several are open ([`Resources::label`]).
pub fn shown_path(resources: &mut Resources, ide: &Ide, path: &Path) -> String {
    match resources.from_local(ide, path) {
        Some(id) => resources.label(&id),
        None => path.display().to_string(),
    }
}

/// A hit's preview split around the match, for highlighting: before,
/// matched and after (char columns, clamped to the preview).
pub fn split_preview(hit: &SearchHit) -> (&str, &str, &str) {
    let byte = |c: usize| {
        hit.preview
            .char_indices()
            .nth(c)
            .map_or(hit.preview.len(), |(b, _)| b)
    };
    let start = byte(hit.columns.start);
    let end = byte(hit.columns.end).max(start);
    (
        &hit.preview[..start],
        &hit.preview[start..end],
        &hit.preview[end..],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(path: &str, line: usize, columns: std::ops::Range<usize>, preview: &str) -> SearchHit {
        SearchHit {
            path: PathBuf::from(path),
            line,
            columns,
            preview: preview.into(),
            before: None,
            after: None,
        }
    }

    #[test]
    fn globs_split_on_commas_and_newlines() {
        assert_eq!(
            parse_globs(" *.rs, src/**\n\n tests ,"),
            ["*.rs", "src/**", "tests"]
        );
        assert!(parse_globs(" , \n").is_empty());
        let scope = scope_of("", "", false);
        assert_eq!(scope, SearchScope::default());
        let scope = scope_of("*.rs", "target", true);
        assert_eq!(scope.include, ["*.rs"]);
        assert_eq!(scope.exclude, ["target"]);
        assert!(scope.include_ignored);
    }

    #[test]
    fn hits_group_by_file_in_the_order_found() {
        let hits = [
            hit("/w/b.rs", 1, 0..1, "x"),
            hit("/w/a.rs", 0, 0..1, "x"),
            hit("/w/b.rs", 3, 0..1, "x"),
        ];
        let groups = group_hits(&hits, |p| p.display().to_string());
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].shown, "/w/b.rs");
        assert_eq!(groups[0].hits, [0, 2]);
        assert_eq!(groups[1].hits, [1]);
    }

    #[test]
    fn previews_split_around_the_match_by_characters() {
        let h = hit("/a", 0, 2..4, "héllo wörld");
        assert_eq!(split_preview(&h), ("hé", "ll", "o wörld"));
        let h = hit("/a", 0, 9..40, "short");
        assert_eq!(split_preview(&h), ("short", "", ""));
    }

    #[test]
    fn status_lines_use_the_webview_wording() {
        assert_eq!(
            Status::Running {
                matches: 1,
                files: 3
            }
            .text(),
            "Searching… 1 match in 3 files so far"
        );
        assert_eq!(
            Status::Done {
                matches: 5000,
                files: 20,
                truncated: Some("match limit reached".into())
            }
            .text(),
            "5000 matches in 20 files searched (match limit reached)"
        );
        assert_eq!(Status::Idle.text(), "");
    }
}
