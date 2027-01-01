//! The words left for later in the folder's comments (P4E-035): `TODO`,
//! `FIXME` and the person's own, as a list beside the marks in the editor.
//!
//! What counts as a marker is decided by the provider that draws them in the
//! editor, so that the list and the editor agree. Which files hold one of
//! the words is asked of Find in Files: its text index, ignore rules, limits
//! and unsaved documents. Nothing is read before the list is shown, and
//! afterwards only what changed is read again.
//!
//! The view and its command are there while TODO Highlights is on.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant, SystemTime};

use ide_contracts::Origin;
use ide_contracts::decorations::{
    Comments, ComputedKind, Line, MAX_PER_LINE, ScanContext, ScanProvider, SettingValue, Urgency,
};
use ide_languages::LanguageRegistry;

use crate::Ide;
use crate::commands::{CommandDescriptor, CommandSource};
use crate::documents::DocumentId;
use crate::invalidations::Invalidation;
use crate::presentation::{Dock, Presentation, ViewContent, ViewDescriptor};
use crate::search::{MAX_REFRESH_FILES, SearchLimits, SearchOutput};
use crate::search_job::{SearchQuery, SearchScope};
use crate::transaction::{
    ChangeKind, ChangeRange, ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange,
};

/// The extension whose words these are, and the provider it binds.
pub const EXTENSION: &str = "sorite.todo-highlights";
const PROVIDER: &str = "sorite.todo-highlights/markers";
/// The view and the command that shows it.
pub const VIEW: &str = "sorite.todo-highlights.explorer";
pub const SHOW: &str = "sorite.todo-highlights.showExplorer";
const COMMAND_OWNER: &str = "sorite-todo";

/// Said of a marker that is not known to stand in a comment.
pub const A_GUESS: &str =
    "Found by its letters: Sorite does not know whether this is a comment here.";

/// The settings that name words, and the others that decide.
const WORDS: [&str; 3] = ["urgent", "words", "notes"];
const CHOICES: [&str; 2] = ["anywhere", "anycase"];

/// Markers listed over all files.
pub const MAX_MARKERS: usize = 5_000;
/// Places where a word stands that are looked at.
const MAX_PLACES: usize = 20_000;
/// Characters kept of what a marker says.
pub const MAX_TEXT: usize = 200;
/// The longest comment that can be removed from the list.
const MAX_REMOVED: usize = 2_000;
/// Changed files are read again no sooner than this after the last time, so
/// that typing does not start a reading for each letter.
const PAUSE: Duration = Duration::from_millis(600);
/// The same where so much changed that every file is read.
const LONG_PAUSE: Duration = Duration::from_secs(5);

/// One word left for later.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Marker {
    pub path: PathBuf,
    /// Zero-based.
    pub line: usize,
    pub column: usize,
    /// The word as chars of its file.
    pub chars: Range<usize>,
    pub word: String,
    /// The name in brackets after it.
    pub owner: Option<String>,
    /// What the comment says after it, on the same line.
    pub text: String,
    pub urgency: Urgency,
    /// It stands in a comment; else it was found by its letters alone.
    pub sure: bool,
    /// What removing its comment takes away: from where, and the text.
    /// `None` where the comment is not one of its own on this line.
    removal: Option<(usize, String)>,
}

impl Marker {
    /// Whether its comment can be removed from the list.
    pub fn is_removable(&self) -> bool {
        self.removal.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum MarkersState {
    /// Not asked for yet.
    #[default]
    Idle,
    Running,
    Done,
    Failed(String),
}

/// The list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Markers {
    pub state: MarkersState,
    /// By file and line.
    pub markers: Vec<Marker>,
    pub files_searched: usize,
    /// Files that hold a word and could not be read to their end.
    pub files_skipped: usize,
    /// Why the list stops early, if it does.
    pub truncated: Option<String>,
    /// Files that changed are being read again.
    pub refreshing: bool,
    /// Moves with every change of the list.
    pub generation: u64,
}

/// A change to one marker, proposed for review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkerChange {
    /// Another word in its place.
    Word(String),
    /// Its comment goes.
    Remove,
}

type Settings = Vec<(&'static str, Option<SettingValue>)>;
type Revisions = HashMap<PathBuf, ide_text::Revision>;

#[derive(Debug)]
struct Answer {
    markers: Vec<Marker>,
    files_searched: usize,
    skipped: HashSet<PathBuf>,
    truncated: Option<String>,
}

#[derive(Debug)]
struct Running {
    rx: Receiver<Answer>,
    cancel: Arc<AtomicBool>,
    /// The files read again; `None` while all are read.
    paths: Option<Vec<PathBuf>>,
    revisions: Revisions,
    at: SystemTime,
}

#[derive(Debug, Default)]
pub(crate) struct MarkerState {
    list: Markers,
    skipped: HashSet<PathBuf>,
    running: Option<Running>,
    /// What the list rests on.
    settings: Settings,
    folders: Vec<PathBuf>,
    revisions: Revisions,
    at: Option<SystemTime>,
    /// Files reported changed since; `overflow`: too many to tell.
    changed: HashSet<PathBuf>,
    overflow: bool,
    last: Option<Instant>,
}

impl MarkerState {
    fn stop(&mut self) {
        if let Some(running) = self.running.take() {
            running.cancel.store(true, Ordering::Relaxed);
        }
        self.list.refreshing = false;
    }
}

fn view() -> Presentation {
    Presentation::View(ViewDescriptor {
        id: VIEW.into(),
        title: "TODO Explorer".into(),
        icon: Some("list".into()),
        default_dock: Dock::Bottom,
        when: vec![crate::presentation::ViewCondition::Workspace],
        content: ViewContent::BuiltIn,
        refresh_on: Vec::new(),
        badge: None,
        origin: Origin::BuiltIn,
    })
}

/// The words that settings name, as the provider reads them: letters,
/// digits, `_` and `-`.
fn words_in(list: &str) -> impl Iterator<Item = &str> {
    list.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|w| !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || "_-".contains(c)))
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// A pattern of Find in Files for the files that may hold one of `words`.
fn pattern(words: &[String]) -> String {
    let one = |w: &String| {
        let edge = |c: Option<char>| if c.is_some_and(is_word) { r"\b" } else { "" };
        let (first, last) = (edge(w.chars().next()), edge(w.chars().next_back()));
        format!("{first}{}{last}", regex::escape(w))
    };
    words.iter().map(one).collect::<Vec<_>>().join("|")
}

impl Ide {
    /// Register the view and its command while the extension is on, and
    /// forget the list when it goes.
    pub(crate) fn markers_sync(&mut self) {
        let want = self
            .extensions
            .records()
            .iter()
            .any(|r| r.id == EXTENSION && r.is_enabled());
        if want == self.markers_offered() {
            return;
        }
        if want {
            let show = CommandDescriptor::frontend(
                COMMAND_OWNER,
                SHOW,
                "Show TODO Explorer",
                "View",
                &[crate::commands::CommandContext::Workspace],
            );
            for err in self.register_commands([show]) {
                debug_assert!(false, "TODO Explorer command: {err}");
            }
            if let Err(err) = self.register_presentation(view()) {
                debug_assert!(false, "TODO Explorer view: {err}");
            }
        } else {
            self.unregister_first_party_presentation(VIEW);
            self.unregister_command(SHOW, &CommandSource::Frontend(COMMAND_OWNER.into()));
            self.semantic.markers.stop();
            self.semantic.markers = MarkerState::default();
        }
    }

    fn markers_offered(&self) -> bool {
        self.presentation().view(VIEW).is_some()
    }

    pub fn markers(&self) -> &Markers {
        &self.semantic.markers.list
    }

    /// The words a marker can be, most urgent first.
    pub fn marker_words(&self) -> Vec<String> {
        words_of(&self.marker_settings())
    }

    fn marker_folders(&self) -> Vec<PathBuf> {
        let folders = self.roots().iter();
        folders.map(|r| r.root().to_path_buf()).collect()
    }

    fn marker_settings(&self) -> Settings {
        WORDS
            .iter()
            .chain(&CHOICES)
            .map(|key| (*key, self.decoration_setting(EXTENSION, key, "")))
            .collect()
    }

    /// Keep the list current; its view asks while it is shown. Reads every
    /// file the first time and when the words or the folders changed, then
    /// only files that changed. Returns when to ask again, if the last
    /// reading was too recent.
    pub fn follow_markers(&mut self) -> Option<Duration> {
        if !self.markers_offered() || self.roots().is_empty() {
            return None;
        }
        let settings = self.marker_settings();
        let state = &self.semantic.markers;
        if state.list.state == MarkersState::Idle
            || state.settings != settings
            || state.folders != self.marker_folders()
        {
            self.read_markers(settings, None);
            return None;
        }
        if state.running.is_some() || state.list.state != MarkersState::Done {
            return None;
        }
        let paths = self.stale_marker_paths();
        if paths.as_ref().is_some_and(Vec::is_empty) {
            return None;
        }
        let paths = paths.filter(|p| p.len() <= MAX_REFRESH_FILES);
        let pause = if paths.is_some() { PAUSE } else { LONG_PAUSE };
        let since = state.last.map_or(pause, |t| t.elapsed());
        if since < pause {
            return Some(pause.saturating_sub(since));
        }
        self.read_markers(settings, paths);
        None
    }

    /// The window has the focus again. Folders nobody looks at are not
    /// watched, so a list that is shown is read once more, in the pace of
    /// [`Ide::follow_markers`].
    pub(crate) fn markers_focus(&mut self) {
        if self.semantic.markers.list.state != MarkersState::Idle {
            self.semantic.markers.overflow = true;
            self.mark(Invalidation::Search);
        }
    }

    /// Read every file again.
    pub fn refresh_markers(&mut self) {
        if self.markers_offered() && !self.roots().is_empty() {
            self.read_markers(self.marker_settings(), None);
        }
    }

    /// Files that differ from what the list rests on. `None`: too many.
    fn stale_marker_paths(&self) -> Option<Vec<PathBuf>> {
        let state = &self.semantic.markers;
        if state.overflow {
            return None;
        }
        let mut paths = state.changed.clone();
        for doc in self.documents.values() {
            let same = match state.revisions.get(&doc.path) {
                Some(revision) => *revision == doc.revision(),
                None => !doc.is_dirty(),
            };
            if !same {
                paths.insert(doc.path.clone());
            }
        }
        // Closed without saving: the file counts again.
        for path in state.revisions.keys() {
            if !self.documents.values().any(|d| d.path == *path) {
                paths.insert(path.clone());
            }
        }
        let mut paths: Vec<PathBuf> = paths.into_iter().collect();
        paths.sort();
        Some(paths)
    }

    /// Read the files at `paths`, or all.
    fn read_markers(&mut self, settings: Settings, paths: Option<Vec<PathBuf>>) {
        self.semantic.markers.stop();
        let started = self.start_marker_read(&settings, paths.clone());
        let folders = self.marker_folders();
        let revisions = self
            .documents
            .values()
            .map(|d| (d.path.clone(), d.revision()))
            .collect();
        let state = &mut self.semantic.markers;
        // A list of the same words and folders stays until the new one is
        // there.
        let keep = state.list.state == MarkersState::Done
            && state.folders == folders
            && state.settings == settings;
        state.folders = folders;
        state.settings = settings;
        state.overflow = false;
        match &paths {
            Some(paths) => state.changed.retain(|p| !paths.contains(p)),
            None => {
                state.changed.clear();
                if !keep {
                    state.list.markers.clear();
                    state.skipped.clear();
                    state.list.truncated = None;
                    state.list.state = MarkersState::Running;
                }
            }
        }
        match started {
            Ok((rx, cancel)) => {
                state.list.refreshing = paths.is_some() || keep;
                state.running = Some(Running {
                    rx,
                    cancel,
                    paths,
                    revisions,
                    at: SystemTime::now(),
                });
            }
            Err(why) => state.list.state = MarkersState::Failed(why),
        }
        state.list.generation += 1;
        self.mark(Invalidation::Search);
    }

    fn start_marker_read(
        &mut self,
        settings: &Settings,
        paths: Option<Vec<PathBuf>>,
    ) -> Result<(Receiver<Answer>, Arc<AtomicBool>), String> {
        let provider = self
            .decorations
            .bound(PROVIDER)
            .ok_or("TODO Highlights is not active")?;
        let cancel = Arc::new(AtomicBool::new(false));
        let words = words_of(settings);
        let any_case = matches!(
            settings.iter().find(|(k, _)| *k == "anycase"),
            Some((_, Some(SettingValue::Bool(true))))
        );
        let job = if words.is_empty() {
            None
        } else {
            let query = SearchQuery {
                pattern: pattern(&words),
                regex: true,
                case_sensitive: !any_case,
                whole_word: false,
                scope: SearchScope::default(),
            };
            let limits = SearchLimits {
                max_matches: MAX_PLACES,
                ..SearchLimits::default()
            };
            Some(self.files_search_job(&query, limits, &cancel, paths)?)
        };
        let open: HashMap<PathBuf, ide_text::Rope> = self
            .documents
            .values()
            .filter(|d| d.is_dirty())
            .map(|d| (d.path.clone(), d.text.rope().clone()))
            .collect();
        let read = Read {
            provider,
            settings: settings.clone(),
            languages: self.languages().clone(),
            open,
            stop: Arc::clone(&cancel),
        };
        let waker = Arc::clone(&self.waker);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("markers".into())
            .spawn(move || {
                let _ = tx.send(read.run(job));
                waker();
            })
            .map_err(|e| format!("could not start reading: {e}"))?;
        Ok((rx, cancel))
    }

    /// Collect a finished reading (from [`Ide::poll`]).
    pub(crate) fn markers_tick(&mut self) {
        let Some(running) = &self.semantic.markers.running else {
            return;
        };
        let answer = match running.rx.try_recv() {
            Ok(answer) => Some(answer),
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => None,
        };
        let state = &mut self.semantic.markers;
        let Some(running) = state.running.take() else {
            return;
        };
        state.list.refreshing = false;
        state.list.generation += 1;
        state.last = Some(Instant::now());
        if let Some(answer) = answer {
            state.at = Some(running.at);
            match &running.paths {
                None => {
                    state.list.truncated = None;
                    state.list.markers = answer.markers;
                    state.list.files_searched = answer.files_searched;
                    state.skipped = answer.skipped;
                    state.revisions = running.revisions;
                }
                Some(paths) => {
                    let read: HashSet<&PathBuf> = paths.iter().collect();
                    state.list.markers.retain(|m| !read.contains(&m.path));
                    state.list.markers.extend(answer.markers);
                    state.list.markers.sort_by(by_place);
                    state.list.markers.truncate(MAX_MARKERS);
                    state.skipped.retain(|p| !read.contains(p));
                    state.skipped.extend(answer.skipped);
                    for path in paths {
                        match running.revisions.get(path) {
                            Some(r) => state.revisions.insert(path.clone(), *r),
                            None => state.revisions.remove(path),
                        };
                    }
                }
            }
            if answer.truncated.is_some() {
                state.list.truncated = answer.truncated;
            }
            state.list.files_skipped = state.skipped.len();
            state.list.state = MarkersState::Done;
        } else {
            state.list.state = MarkersState::Failed("reading the files failed".into());
        }
        self.mark(Invalidation::Search);
    }

    /// Files the watcher reported: noted while there is a list, as
    /// [`Ide::search_paths_changed`] does; nothing is read.
    pub(crate) fn markers_paths_changed(
        &mut self,
        paths: &[PathBuf],
        rechecked: &BTreeSet<PathBuf>,
        rescan: bool,
    ) {
        let state = &mut self.semantic.markers;
        if state.list.state == MarkersState::Idle || state.overflow {
            return;
        }
        let read_at = state.running.as_ref().map(|r| r.at).or(state.at);
        let unchanged = |path: &PathBuf| {
            rechecked.contains(path)
                && std::fs::metadata(path)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| read_at.is_some_and(|at| t < at))
        };
        let before = state.changed.len();
        state
            .changed
            .extend(paths.iter().filter(|p| !unchanged(p)).cloned());
        if rescan || state.changed.len() > MAX_REFRESH_FILES {
            state.changed.clear();
            state.overflow = true;
        }
        if state.overflow || state.changed.len() != before {
            self.mark(Invalidation::Search);
        }
    }

    /// The change to `marker`, for review. What stands there must still be
    /// what the list shows.
    pub fn marker_proposal(
        &self,
        marker: &Marker,
        change: &MarkerChange,
    ) -> Result<EditProposal, String> {
        if self.source_origin(&marker.path).read_only() {
            return Err("This file is read-only".into());
        }
        let (range, expected, new_text, title) = match change {
            MarkerChange::Word(word) => {
                if words_in(word).next() != Some(word.as_str()) {
                    return Err(format!("`{word}` is not a word"));
                }
                (
                    marker.chars.clone(),
                    marker.word.clone(),
                    word.clone(),
                    format!("Change {} to {word}", marker.word),
                )
            }
            MarkerChange::Remove => {
                let (from, text) = marker.removal.clone().ok_or(
                    "This comment shares its line or continues on others: change it in the editor",
                )?;
                let to = from + text.chars().count();
                let title = format!("Remove {} Comment", marker.word);
                (from..to, text, String::new(), title)
            }
        };
        let target = match self.documents.values().find(|d| d.path == marker.path) {
            Some(doc) => ChangeTarget::Document {
                id: doc.id,
                revision: doc.revision(),
            },
            None => ChangeTarget::File {
                path: marker.path.clone(),
                version: None,
            },
        };
        Ok(EditProposal {
            kind: ChangeKind::General,
            title,
            source: ProposalSource::User,
            explanation: format!("Line {}", marker.line + 1),
            evidence: Vec::new(),
            resources: Vec::new(),
            changes: vec![FileChange {
                target,
                edits: vec![TextChange {
                    range: ChangeRange::Chars(range),
                    new_text,
                    expected: Some(expected),
                }],
            }],
        })
    }

    /// Insert `text` as a comment of the document's language, with the caret
    /// after it.
    pub(crate) fn insert_comment(&mut self, id: DocumentId, text: &str) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("the document is not open")?;
        let marks = self
            .languages
            .get(&doc.language)
            .map(|l| l.comment_marks())
            .unwrap_or_default();
        let (before, after) = match marks {
            Comments {
                line: Some(mark), ..
            } => (format!("{mark} {text}"), String::new()),
            Comments {
                block: Some((open, close)),
                ..
            } => (format!("{open} {text}"), format!(" {close}")),
            _ => (text.to_owned(), String::new()),
        };
        self.edit(
            id,
            ide_text::EditCommand::Insert(format!("{before}{after}")),
        );
        let back = after.chars().count();
        if back > 0
            && let Some(doc) = self.documents.get(&id)
        {
            let caret = doc.selection.head.saturating_sub(back);
            self.set_selection(id, ide_text::Selection::caret(caret));
        }
        Ok(())
    }
}

fn words_of(settings: &Settings) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for key in WORDS {
        if let Some((_, Some(SettingValue::Text(list)))) = settings.iter().find(|(k, _)| *k == key)
        {
            for word in words_in(list) {
                if !words.iter().any(|w| w == word) {
                    words.push(word.to_owned());
                }
            }
        }
    }
    words
}

fn by_place(a: &Marker, b: &Marker) -> std::cmp::Ordering {
    (&a.path, a.chars.start).cmp(&(&b.path, b.chars.start))
}

/// What a reading needs, away from the session.
struct Read {
    provider: Arc<dyn ScanProvider>,
    settings: Settings,
    languages: LanguageRegistry,
    open: HashMap<PathBuf, ide_text::Rope>,
    stop: Arc<AtomicBool>,
}

impl Read {
    fn run(&self, job: Option<crate::search_job::SearchJob>) -> Answer {
        let mut answer = Answer {
            markers: Vec::new(),
            files_searched: 0,
            skipped: HashSet::new(),
            truncated: None,
        };
        let Some(SearchOutput::Text(found)) = job.map(|job| job.run()) else {
            return answer;
        };
        answer.files_searched = found.files_searched;
        answer.truncated = found.truncated;
        let paths: BTreeSet<PathBuf> = found.hits.into_iter().map(|h| h.path).collect();
        for path in paths {
            if self.stop.load(Ordering::Relaxed) {
                break;
            }
            let text = match self.open.get(&path) {
                Some(rope) => rope.to_string(),
                None => {
                    let limit = SearchLimits::default().max_file_bytes as usize;
                    let read = crate::fsio::read_bounded(&path, limit)
                        .ok()
                        .and_then(|(bytes, _)| crate::documents::text_as_edited(&bytes).ok());
                    let Some(text) = read else {
                        answer.skipped.insert(path);
                        continue;
                    };
                    text
                }
            };
            if !self.file(&path, &text, &mut answer.markers) {
                answer.skipped.insert(path);
            }
            if answer.markers.len() > MAX_MARKERS {
                answer.markers.truncate(MAX_MARKERS);
                answer.truncated = Some(format!("stopped after {MAX_MARKERS} markers"));
                break;
            }
        }
        answer
    }

    /// The markers of one file. Whether it was understood to its end.
    fn file(&self, path: &Path, text: &str, out: &mut Vec<Marker>) -> bool {
        let head: String = text.chars().take(200).collect();
        let language = self.languages.detect_with_head(path, &head);
        let lookup = |key: &str| {
            let found = self.settings.iter().find(|(k, _)| *k == key);
            found.and_then(|(_, value)| value.clone())
        };
        let cx = ScanContext {
            language: language.id.as_str(),
            tab_size: 4,
            comments: language.comment_marks(),
            settings: &lookup,
        };
        if !self.provider.applies_to(cx.language) {
            return true;
        }
        let mut state = self.provider.initial(&cx);
        let mut found = Vec::new();
        let mut start = 0;
        let mut lines = text.split('\n').enumerate().peekable();
        while let Some((number, line)) = lines.next() {
            found.clear();
            let read = Line {
                number,
                text: line,
                start,
            };
            if self
                .provider
                .scan(&cx, read, &mut state, Some(&mut found))
                .is_err()
            {
                return false;
            }
            found.truncate(MAX_PER_LINE);
            let last = lines.peek().is_none();
            out.extend(found.iter().filter_map(|d| {
                let ComputedKind::Marker {
                    urgency,
                    sure,
                    before,
                    after,
                } = d.kind
                else {
                    return None;
                };
                let of = d.range.start - start..d.range.end - start;
                let comment = of.start - before as usize..of.end + after as usize;
                Some(marker(
                    path,
                    read,
                    (of, comment),
                    (urgency, sure),
                    &cx.comments,
                    last,
                ))
            }));
            start += line.chars().count() + 1;
        }
        true
    }
}

fn marker(
    path: &Path,
    line: Line,
    (word, comment): (Range<usize>, Range<usize>),
    (urgency, sure): (Urgency, bool),
    marks: &Comments,
    last_line: bool,
) -> Marker {
    let chars: Vec<char> = line.text.chars().collect();
    let text = |r: Range<usize>| -> String { chars[r].iter().collect() };
    let whole = text(word.clone());
    let (name, owner) = match whole.strip_suffix(')').and_then(|w| w.split_once('(')) {
        Some((name, owner)) => (name.to_owned(), Some(owner.to_owned())),
        None => (whole, None),
    };
    let mut says = text(word.end..comment.end);
    if let Some((_, close)) = marks.block
        && let Some(cut) = says.trim_end().strip_suffix(close)
    {
        says = cut.to_owned();
    }
    let says = says
        .trim_start_matches(|c: char| c.is_whitespace() || ":-".contains(c))
        .trim_end();
    Marker {
        path: path.to_owned(),
        line: line.number,
        column: word.start,
        chars: line.start + word.start..line.start + word.start + name.chars().count(),
        word: name,
        owner,
        text: says.chars().take(MAX_TEXT).collect(),
        urgency,
        sure,
        removal: sure
            .then(|| removal(&chars, &comment, marks, last_line))
            .flatten()
            .filter(|r| r.len() <= MAX_REMOVED)
            .map(|r| {
                let newline = if r.end > chars.len() { "\n" } else { "" };
                let end = r.end.min(chars.len());
                (line.start + r.start, text(r.start..end) + newline)
            }),
    }
}

/// What removing a comment takes from its line, one past the end of it for
/// the line break. Only of a comment that begins and ends here, or a line
/// that lies inside a longer one.
fn removal(
    chars: &[char],
    comment: &Range<usize>,
    marks: &Comments,
    last_line: bool,
) -> Option<Range<usize>> {
    let text: String = chars[comment.clone()].iter().collect();
    let said = text.trim();
    let own = match marks.line {
        Some(mark) if said.starts_with(mark) => true,
        _ => marks.block.is_some_and(|(open, close)| {
            let inner = said
                .strip_prefix(open)
                .and_then(|rest| rest.strip_suffix(close));
            match inner {
                Some(inner) => !inner.contains(close),
                // A line inside.
                None => {
                    *comment == (0..chars.len()) && !said.contains(open) && !said.contains(close)
                }
            }
        }),
    };
    if !own {
        return None;
    }
    let blank = |c: &char| c.is_whitespace();
    let before = &chars[..comment.start];
    let ends = chars[comment.end..].iter().all(blank);
    if ends && before.iter().all(blank) {
        // The line goes, with its break.
        return Some(0..chars.len() + usize::from(!last_line));
    }
    let gap = before.iter().rev().take_while(|c| blank(c)).count();
    Some(if ends {
        comment.start - gap..chars.len()
    } else {
        comment.clone()
    })
}
