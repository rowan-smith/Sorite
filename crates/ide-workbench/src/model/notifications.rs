//! The notification centre of the native shell (unified UI U13): what the
//! window shows of the core's notification service (NF-R8), plus the parts
//! that belong to one window: unread state, the newest-first list and its
//! keyboard selection, the running operations for the status bar, and
//! which notifications may appear transiently.
//!
//! The core owns the notifications (bounded, deduplicated, redacted). This
//! model reads them incrementally ([`Centre::pull`]: the entries changed
//! since the last revision read, and the ids still alive) and keeps at most
//! [`MAX_ITEMS`]. Text is shaped as plain text again
//! here ([`plain`]): a tool's or an extension's text never reaches a view
//! with control characters or unbounded lines.
//!
//! Transient notifications are selective: only errors and outcomes the
//! person is waiting on ([`Item::awaited`]), and only at the levels the
//! person allows ([`TransientLevels`]). Routine background work goes to the
//! centre and the status bar, never over the editor.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::SystemTime;

use ide_core::Ide;
pub use ide_core::notifications::StepState;
use ide_core::notifications::{
    Notification, NotificationLevel, NotificationSource, NotificationTarget, ProgressStep,
};

/// Notifications the window keeps (the core's own bound).
pub const MAX_ITEMS: usize = 500;
/// Transient notifications waiting to be shown at once.
pub const MAX_TRANSIENT: usize = 3;
/// Bytes of a title kept for a row.
pub const MAX_TITLE: usize = 200;
/// Lines of text a row shows; the rest is cut with `…`.
pub const MAX_ROW_LINES: usize = 4;
/// Bytes of text kept for a row.
pub const MAX_TEXT: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Level {
    Info,
    Success,
    Warning,
    Error,
}

impl Level {
    pub fn from_core(level: NotificationLevel) -> Self {
        match level {
            NotificationLevel::Info => Level::Info,
            NotificationLevel::Success => Level::Success,
            NotificationLevel::Warning => Level::Warning,
            NotificationLevel::Error => Level::Error,
        }
    }

    pub const ALL: [Level; 4] = [Level::Error, Level::Warning, Level::Success, Level::Info];

    pub fn name(self) -> &'static str {
        match self {
            Level::Info => "Information",
            Level::Success => "Success",
            Level::Warning => "Warning",
            Level::Error => "Error",
        }
    }

    /// The setting value (`native.transient_notifications`).
    pub fn key(self) -> &'static str {
        match self {
            Level::Info => "info",
            Level::Success => "success",
            Level::Warning => "warning",
            Level::Error => "error",
        }
    }
}

/// Who raised a notification. An extension's is always shown as the
/// extension's, never as the IDE's own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// A part of the IDE: "tasks", "vcs", "language", "toolchains", …
    Subsystem(String),
    /// An extension, by its display name.
    Extension(String),
    /// This window.
    Window,
}

impl Source {
    /// The source as a row shows it.
    pub fn label(&self) -> String {
        match self {
            Source::Subsystem(s) => subsystem_title(s).to_owned(),
            Source::Extension(name) => format!("Extension: {}", plain_line(name, MAX_TITLE)),
            Source::Window => "Workbench".into(),
        }
    }

    pub fn is_extension(&self) -> bool {
        matches!(self, Source::Extension(_))
    }
}

/// Titles of the subsystems that raise notifications.
pub fn subsystem_title(id: &str) -> &str {
    match id {
        "core" => "Sorite",
        "tasks" => "Run",
        "vcs" => "Version Control",
        "language" => "Language Services",
        "toolchains" => "Development Environment",
        "extensions" => "Extensions",
        "files" => "Files",
        "history" => "Local History",
        "ai" => "AI Assistant",
        other => other,
    }
}

/// Where activating a notification goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A file, at a 1-based line and column when known.
    File {
        path: std::path::PathBuf,
        line: Option<u32>,
        column: Option<u32>,
    },
    /// A tool window, by view id.
    View(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    /// Done, 0 to 1; `None` while the operation cannot tell.
    pub fraction: Option<f32>,
    /// The operation can be cancelled (through its own cancellation).
    pub cancellable: bool,
    /// Its plan, in order (at most 32 steps; ADR 0080 decision 6).
    pub steps: Vec<ProgressStep>,
}

/// One notification as the core reports it.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: u64,
    /// Changes whenever the entry changes (count, progress, outcome).
    pub revision: u64,
    pub level: Level,
    pub source: Source,
    pub title: String,
    pub text: String,
    pub at: SystemTime,
    /// Times this notification was raised (repeats are one entry).
    pub count: u32,
    /// Titles of its actions (registered commands), in order.
    pub actions: Vec<String>,
    pub target: Option<Target>,
    /// Running operations carry progress until they finish.
    pub progress: Option<Progress>,
    /// The outcome of something the person started and waits for.
    pub awaited: bool,
    /// Gone from the core (dismissed anywhere, or evicted).
    pub dismissed: bool,
}

impl Item {
    pub fn running(&self) -> bool {
        self.progress.is_some()
    }

    /// The window's copy of a core notification.
    pub fn from_core(n: &Notification) -> Self {
        Item {
            id: n.id,
            revision: n.revision,
            level: Level::from_core(n.level),
            source: match &n.source {
                NotificationSource::Subsystem(s) => Source::Subsystem((*s).to_owned()),
                NotificationSource::Extension(install) => {
                    Source::Extension(install.extension().to_string())
                }
                NotificationSource::Frontend(_) => Source::Window,
            },
            title: n.title.clone(),
            text: n.text.clone(),
            at: n.at,
            count: n.count,
            actions: n.actions.iter().map(|a| a.title.clone()).collect(),
            target: n.target.as_ref().map(|t| match t {
                NotificationTarget::File { path, line, column } => Target::File {
                    path: path.clone(),
                    line: Some(*line),
                    column: Some(*column),
                },
                NotificationTarget::View(v) => Target::View(v.clone()),
            }),
            progress: n
                .progress
                .as_ref()
                .filter(|_| !n.finished)
                .map(|p| Progress {
                    fraction: p.fraction,
                    cancellable: p.cancellable,
                    steps: p.steps.clone(),
                }),
            awaited: n.awaited,
            dismissed: false,
        }
    }
}

/// Levels that may appear transiently (the person's setting). Only errors
/// and awaited outcomes are candidates at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransientLevels(u8);

impl Default for TransientLevels {
    fn default() -> Self {
        Self::from_keys(["error", "warning", "success", "info"])
    }
}

impl TransientLevels {
    pub const NONE: TransientLevels = TransientLevels(0);

    /// From setting values; unknown values are ignored.
    pub fn from_keys<'a>(keys: impl IntoIterator<Item = &'a str>) -> Self {
        let mut bits = 0;
        for key in keys {
            if let Some(level) = Level::ALL.iter().find(|l| l.key() == key) {
                bits |= 1 << *level as u8;
            }
        }
        Self(bits)
    }

    pub fn allows(self, level: Level) -> bool {
        self.0 & (1 << level as u8) != 0
    }
}

/// Whether `item` may appear over the editor: an error, or an outcome the
/// person waits on, at an allowed level, and not while it is still running.
pub fn is_transient(item: &Item, levels: TransientLevels) -> bool {
    !item.running()
        && !item.dismissed
        && levels.allows(item.level)
        && (item.level == Level::Error || item.awaited)
}

/// `text` as plain text for a row: control characters dropped (tabs become
/// spaces), at most [`MAX_ROW_LINES`] lines and [`MAX_TEXT`] bytes, cut
/// with `…`.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut cut = false;
    for (i, line) in text.lines().enumerate() {
        if i == MAX_ROW_LINES {
            cut = true;
            break;
        }
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&plain_line(line, MAX_TEXT));
        if out.len() >= MAX_TEXT {
            cut = true;
            break;
        }
    }
    let mut out = bounded(&out, MAX_TEXT);
    if cut && !out.ends_with('…') {
        out.push('…');
    }
    out
}

/// One line of plain text, at most `max` bytes.
pub fn plain_line(text: &str, max: usize) -> String {
    // Stop reading once the line is longer than it can be shown: a long
    // tool message costs its bound, not its length.
    let line: String = text
        .chars()
        .take(max + 1)
        .filter_map(|c| match c {
            '\t' => Some(' '),
            '\n' | '\r' => Some(' '),
            // Bidirectional overrides and isolates could reorder what the
            // row shows; other controls have no glyph.
            '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => None,
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect();
    bounded(&line, max)
}

fn bounded(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max.saturating_sub('…'.len_utf8());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// What the window keeps of one notification.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub item: Item,
    pub unread: bool,
    /// Plain-text title and text, shaped once per revision.
    pub title: String,
    pub text: String,
}

/// The notification centre's state.
#[derive(Debug, Default)]
pub struct Centre {
    entries: HashMap<u64, Entry>,
    /// Ids, newest first.
    order: Vec<u64>,
    unread: usize,
    /// Notifications to show transiently, oldest first.
    transient: VecDeque<u64>,
    /// Transient notifications already shown (never shown twice for one
    /// revision).
    shown: HashSet<(u64, u64)>,
    pub levels: TransientLevels,
    /// The core's sequence number read up to.
    pub last_seq: u64,
    /// Pages were lost between reads (the core evicted them first).
    pub truncated: bool,
    /// The list's keyboard selection, an index into [`Self::rows`].
    pub selected: Option<usize>,
    /// Reads of the core, for tests and counters.
    pub pulls: u64,
}

impl Centre {
    /// Apply one page of changed items. `visible`: the centre is on
    /// screen, so new notifications are read as they arrive.
    pub fn apply(&mut self, items: impl IntoIterator<Item = Item>, visible: bool) {
        let mut reorder = false;
        for item in items {
            self.last_seq = self.last_seq.max(item.revision);
            if item.dismissed {
                reorder |= self.remove(item.id);
                continue;
            }
            let previous = self.entries.get(&item.id);
            // New, repeated or finished: worth the person's attention again.
            let news = previous.is_none_or(|e| {
                e.item.count != item.count || (e.item.running() && !item.running())
            });
            let moved = previous.is_none_or(|e| e.item.at != item.at);
            let was_unread = previous.is_some_and(|e| e.unread);
            let unread = !visible && (was_unread || news);
            if unread != was_unread {
                if unread {
                    self.unread += 1;
                } else {
                    self.unread -= 1;
                }
            }
            if news
                && is_transient(&item, self.levels)
                && self.shown.insert((item.id, item.revision))
            {
                self.transient.retain(|id| *id != item.id);
                self.transient.push_back(item.id);
                while self.transient.len() > MAX_TRANSIENT {
                    self.transient.pop_front();
                }
            }
            // A notice has text only: its first line is the title.
            let (title, text) = if item.title.trim().is_empty() {
                let (first, rest) = item.text.split_once('\n').unwrap_or((&item.text, ""));
                (plain_line(first, MAX_TITLE), plain(rest))
            } else {
                (plain_line(&item.title, MAX_TITLE), plain(&item.text))
            };
            let entry = Entry {
                title,
                text,
                item,
                unread,
            };
            self.entries.insert(entry.item.id, entry);
            reorder |= moved;
        }
        if reorder {
            self.sort();
        }
        self.bound();
    }

    /// Read what the core changed since the last read: changed entries,
    /// and the end of every entry no longer alive (dismissed anywhere, or
    /// evicted). `visible`: the centre is on screen.
    pub fn pull(&mut self, ide: &Ide, visible: bool) {
        self.pulls += 1;
        let page = ide.notifications_since(self.last_seq);
        self.apply(page.changed.iter().map(Item::from_core), visible);
        let live: HashSet<u64> = page.live.iter().copied().collect();
        let gone: Vec<u64> = self
            .entries
            .keys()
            .copied()
            .filter(|id| !live.contains(id))
            .collect();
        if !gone.is_empty() {
            for id in gone {
                self.remove(id);
            }
            self.sort();
        }
        self.last_seq = page.revision;
    }

    fn remove(&mut self, id: u64) -> bool {
        let Some(entry) = self.entries.remove(&id) else {
            return false;
        };
        if entry.unread {
            self.unread -= 1;
        }
        self.transient.retain(|t| *t != id);
        self.shown.retain(|(t, _)| *t != id);
        true
    }

    fn sort(&mut self) {
        let mut order: Vec<(SystemTime, u64)> = self
            .entries
            .values()
            .map(|e| (e.item.at, e.item.id))
            .collect();
        // Newest first; the later id first at equal times.
        order.sort_unstable_by(|a, b| b.cmp(a));
        self.order = order.into_iter().map(|(_, id)| id).collect();
        self.clamp_selection();
    }

    fn bound(&mut self) {
        while self.order.len() > MAX_ITEMS {
            // The oldest finished notification goes first; a running one
            // only when nothing else is left to drop.
            let victim = self
                .order
                .iter()
                .rposition(|id| !self.entries[id].item.running())
                .unwrap_or(self.order.len() - 1);
            let id = self.order.remove(victim);
            self.remove(id);
        }
        self.clamp_selection();
    }

    fn clamp_selection(&mut self) {
        if let Some(i) = self.selected {
            self.selected = (!self.order.is_empty()).then(|| i.min(self.order.len() - 1));
        }
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    /// Row `i`, newest first.
    pub fn row(&self, i: usize) -> Option<&Entry> {
        self.order.get(i).map(|id| &self.entries[id])
    }

    pub fn rows(&self) -> impl Iterator<Item = &Entry> {
        self.order.iter().map(|id| &self.entries[id])
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.get(&id)
    }

    /// Unread notifications (the activity bar's badge).
    pub fn unread(&self) -> usize {
        self.unread
    }

    /// The centre was seen: nothing is unread any more.
    pub fn mark_all_read(&mut self) {
        for e in self.entries.values_mut() {
            e.unread = false;
        }
        self.unread = 0;
    }

    /// Running operations, newest first (the status bar's progress).
    pub fn running(&self) -> impl Iterator<Item = &Entry> {
        self.rows().filter(|e| e.item.running())
    }

    /// The next transient notification to show, if any. Each appears once.
    pub fn take_transient(&mut self) -> Option<&Entry> {
        while let Some(id) = self.transient.pop_front() {
            if self.entries.contains_key(&id) {
                return self.entries.get(&id);
            }
        }
        None
    }

    /// Notifications waiting to appear transiently.
    pub fn pending_transient(&self) -> usize {
        self.transient.len()
    }

    /// Move the keyboard selection by `delta` rows (clamped).
    pub fn move_selection(&mut self, delta: isize) {
        if self.order.is_empty() {
            self.selected = None;
            return;
        }
        let last = self.order.len() as isize - 1;
        let from = self.selected.map_or(-1, |i| i as isize);
        let to = if from < 0 && delta < 0 {
            last
        } else {
            (from + delta).clamp(0, last)
        };
        self.selected = Some(to as usize);
    }

    pub fn selected_id(&self) -> Option<u64> {
        self.selected.and_then(|i| self.order.get(i).copied())
    }

    /// Forget everything (a new workspace session).
    pub fn clear(&mut self) {
        let levels = self.levels;
        *self = Centre {
            levels,
            ..Centre::default()
        };
    }
}

/// When a notification was raised, as a row shows it ("Just now",
/// "5 min ago", "3 h ago", "2 d ago").
pub fn age(at: SystemTime, now: SystemTime) -> String {
    let secs = now.duration_since(at).map_or(0, |d| d.as_secs());
    match secs {
        0..60 => "Just now".into(),
        60..3600 => format!("{} min ago", secs / 60),
        3600..86_400 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86_400),
    }
}

/// The status bar's progress entry: the running operations, which open
/// the centre when clicked. `None` while nothing runs.
pub fn status_entry(centre: &Centre) -> Option<super::status::Entry> {
    let running: Vec<&Entry> = centre.running().collect();
    let first = running.first()?;
    let text = match running.len() {
        1 => match first.item.progress.as_ref().and_then(|p| p.fraction) {
            Some(f) => format!("{} {}%", first.title, (f.clamp(0.0, 1.0) * 100.0).round()),
            None => format!("{}…", first.title),
        },
        n => format!("{n} operations running"),
    };
    let tooltip = running
        .iter()
        .map(|e| e.title.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    Some(super::status::Entry {
        id: "sorite.status.activity".into(),
        side: ide_core::presentation::Side::Left,
        text: plain_line(&text, MAX_TITLE),
        tooltip: format!("{tooltip}\nShow notifications"),
        command: Some(ide_core::commands::ids::SHOW_ACTIVITY.into()),
        problem: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn at(s: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_000 + s)
    }

    fn item(id: u64, revision: u64, level: Level) -> Item {
        Item {
            id,
            revision,
            level,
            source: Source::Subsystem("tasks".into()),
            title: format!("Notification {id}"),
            text: String::new(),
            at: at(revision),
            count: 1,
            actions: Vec::new(),
            target: None,
            progress: None,
            awaited: false,
            dismissed: false,
        }
    }

    #[test]
    fn rows_are_newest_first_and_unread_until_seen() {
        let mut c = Centre::default();
        c.apply([item(1, 1, Level::Info), item(2, 2, Level::Warning)], false);
        let titles: Vec<_> = c.rows().map(|e| e.title.clone()).collect();
        assert_eq!(titles, ["Notification 2", "Notification 1"]);
        assert_eq!(c.unread(), 2);
        assert_eq!(c.last_seq, 2);
        c.mark_all_read();
        assert_eq!(c.unread(), 0);
        // Arriving while the centre is visible: read at once.
        c.apply([item(3, 3, Level::Info)], true);
        assert_eq!(c.unread(), 0);
        assert_eq!(c.row(0).unwrap().item.id, 3);
    }

    #[test]
    fn a_repeat_moves_to_the_top_and_is_unread_again() {
        let mut c = Centre::default();
        c.apply([item(1, 1, Level::Info), item(2, 2, Level::Info)], false);
        c.mark_all_read();
        let mut again = item(1, 3, Level::Info);
        again.count = 2;
        c.apply([again], false);
        assert_eq!(c.row(0).unwrap().item.id, 1);
        assert_eq!(c.row(0).unwrap().item.count, 2);
        assert_eq!(c.unread(), 1);
        // A change that is not news (progress text) keeps it read.
        c.mark_all_read();
        let mut same = c.get(1).unwrap().item.clone();
        same.revision = 4;
        same.text = "still".into();
        c.apply([same], false);
        assert_eq!(c.unread(), 0);
    }

    #[test]
    fn dismissed_items_leave_and_take_their_unread_mark_with_them() {
        let mut c = Centre::default();
        c.apply([item(1, 1, Level::Error), item(2, 2, Level::Info)], false);
        let mut gone = item(1, 3, Level::Error);
        gone.dismissed = true;
        c.apply([gone], false);
        assert_eq!(c.len(), 1);
        assert_eq!(c.unread(), 1);
        assert!(
            c.take_transient().is_none(),
            "a dismissed error never shows"
        );
    }

    #[test]
    fn only_errors_and_awaited_outcomes_appear_transiently() {
        let mut c = Centre::default();
        let mut awaited = item(3, 3, Level::Success);
        awaited.awaited = true;
        let mut running = item(4, 4, Level::Info);
        running.awaited = true;
        running.progress = Some(Progress {
            fraction: None,
            cancellable: true,
            steps: Vec::new(),
        });
        c.apply(
            [
                item(1, 1, Level::Info),
                item(2, 2, Level::Error),
                awaited,
                running.clone(),
                item(5, 5, Level::Warning),
            ],
            false,
        );
        let mut shown = Vec::new();
        while let Some(e) = c.take_transient() {
            shown.push(e.item.id);
        }
        assert_eq!(shown, [2, 3], "routine background work stays in the centre");
        // The running operation finishes: its outcome is awaited.
        running.revision = 6;
        running.progress = None;
        running.level = Level::Success;
        c.apply([running], false);
        assert_eq!(c.take_transient().map(|e| e.item.id), Some(4));
        assert!(c.take_transient().is_none());
    }

    #[test]
    fn the_setting_chooses_the_transient_levels() {
        let mut c = Centre {
            levels: TransientLevels::from_keys(["warning", "bogus"]),
            ..Centre::default()
        };
        let mut awaited = item(2, 2, Level::Warning);
        awaited.awaited = true;
        c.apply([item(1, 1, Level::Error), awaited], false);
        assert_eq!(c.take_transient().map(|e| e.item.id), Some(2));
        assert!(c.take_transient().is_none(), "errors are not allowed here");
        assert!(TransientLevels::default().allows(Level::Info));
        assert!(!TransientLevels::NONE.allows(Level::Error));
    }

    #[test]
    fn a_transient_notification_shows_once_per_revision() {
        let mut c = Centre::default();
        c.apply([item(1, 1, Level::Error)], false);
        assert!(c.take_transient().is_some());
        // The same revision again (a re-read after a resync).
        c.apply([item(1, 1, Level::Error)], false);
        assert!(c.take_transient().is_none());
        let mut repeat = item(1, 2, Level::Error);
        repeat.count = 2;
        c.apply([repeat], false);
        assert!(c.take_transient().is_some(), "a repeat shows again");
    }

    #[test]
    fn the_queue_of_transient_notifications_is_bounded() {
        let mut c = Centre::default();
        c.apply((1..=10).map(|i| item(i, i, Level::Error)), false);
        assert_eq!(c.pending_transient(), MAX_TRANSIENT);
        // The newest ones are kept.
        assert_eq!(c.take_transient().map(|e| e.item.id), Some(8));
    }

    #[test]
    fn the_list_is_bounded_and_keeps_running_operations() {
        let mut c = Centre::default();
        let mut running = item(1, 1, Level::Info);
        running.progress = Some(Progress {
            fraction: Some(0.5),
            cancellable: false,
            steps: Vec::new(),
        });
        c.apply([running], false);
        c.apply(
            (2..=(MAX_ITEMS as u64 + 50)).map(|i| item(i, i, Level::Info)),
            false,
        );
        assert_eq!(c.len(), MAX_ITEMS);
        assert!(c.get(1).is_some(), "the running operation stays");
        assert!(c.get(2).is_none(), "the oldest finished one goes");
        assert_eq!(c.unread(), MAX_ITEMS);
        assert_eq!(c.running().count(), 1);
    }

    #[test]
    fn a_flood_from_one_source_stays_within_the_bound_and_is_fast() {
        let mut c = Centre::default();
        let started = std::time::Instant::now();
        for page in 0..100u64 {
            c.apply(
                (0..100u64).map(|i| {
                    let id = page * 100 + i + 1;
                    let mut it = item(id, id, Level::Warning);
                    it.text = "x".repeat(10_000);
                    it
                }),
                false,
            );
        }
        assert_eq!(c.len(), MAX_ITEMS);
        assert!(c.rows().all(|e| e.text.len() <= MAX_TEXT + '…'.len_utf8()));
        // Generous for a debug build on a loaded runner; the point is that
        // ten thousand notifications are not quadratic.
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn text_is_shaped_as_bounded_plain_text() {
        assert_eq!(plain("a\tb\u{1b}[31mc"), "a b[31mc");
        assert_eq!(plain("evil\u{202E}txt.exe"), "eviltxt.exe");
        assert_eq!(plain("1\n2\n3\n4\n5\n6"), "1\n2\n3\n4…");
        let long = plain(&"é".repeat(5_000));
        assert!(long.len() <= MAX_TEXT + '…'.len_utf8() && long.ends_with('…'));
        assert_eq!(plain_line("a\nb", 10), "a b");
        // A notice has no title: its first line is one.
        let mut c = Centre::default();
        let mut notice = item(2, 2, Level::Info);
        notice.title = String::new();
        notice.text = "Server crashed\nexit code 1".into();
        c.apply([notice], false);
        assert_eq!(c.get(2).unwrap().title, "Server crashed");
        assert_eq!(c.get(2).unwrap().text, "exit code 1");
        let mut c = Centre::default();
        let mut it = item(1, 1, Level::Info);
        it.title = "t".repeat(500);
        c.apply([it], false);
        assert!(c.row(0).unwrap().title.len() <= MAX_TITLE);
    }

    #[test]
    fn an_extension_is_named_as_the_source() {
        assert_eq!(
            Source::Extension("Acme\nTools".into()).label(),
            "Extension: Acme Tools"
        );
        assert_eq!(Source::Subsystem("vcs".into()).label(), "Version Control");
        assert!(Source::Extension("x".into()).is_extension());
    }

    #[test]
    fn ages_read_like_the_prototype() {
        let now = at(100_000);
        assert_eq!(age(now, now), "Just now");
        assert_eq!(age(at(100_000 - 59), now), "Just now");
        assert_eq!(age(at(100_000 - 125), now), "2 min ago");
        assert_eq!(age(at(100_000 - 7_300), now), "2 h ago");
        assert_eq!(age(at(100_000 - 90_000), now), "1 d ago");
        // A clock that went back reads as now.
        assert_eq!(age(at(100_001), now), "Just now");
    }

    #[test]
    fn the_status_bar_shows_what_runs() {
        let mut c = Centre::default();
        assert!(status_entry(&c).is_none());
        let mut build = item(1, 1, Level::Info);
        build.title = "Build".into();
        build.progress = Some(Progress {
            fraction: Some(0.25),
            cancellable: true,
            steps: Vec::new(),
        });
        c.apply([build.clone()], false);
        let e = status_entry(&c).unwrap();
        assert_eq!(e.text, "Build 25%");
        assert_eq!(e.command.as_deref(), Some("view.showActivity"));
        let mut index = item(2, 2, Level::Info);
        index.title = "Index".into();
        index.progress = Some(Progress {
            fraction: None,
            cancellable: false,
            steps: Vec::new(),
        });
        c.apply([index], false);
        assert_eq!(status_entry(&c).unwrap().text, "2 operations running");
        assert!(status_entry(&c).unwrap().tooltip.contains("Build"));
    }

    #[test]
    fn keyboard_selection_moves_within_the_list() {
        let mut c = Centre::default();
        c.move_selection(1);
        assert_eq!(c.selected, None);
        c.apply((1..=3).map(|i| item(i, i, Level::Info)), true);
        c.move_selection(1);
        assert_eq!(c.selected_id(), Some(3));
        c.move_selection(5);
        assert_eq!(c.selected_id(), Some(1));
        c.move_selection(-1);
        assert_eq!(c.selected_id(), Some(2));
        let mut gone = item(1, 4, Level::Info);
        gone.dismissed = true;
        c.apply([gone], true);
        c.move_selection(1);
        assert_eq!(c.selected_id(), Some(2), "clamped to the shorter list");
    }
}
