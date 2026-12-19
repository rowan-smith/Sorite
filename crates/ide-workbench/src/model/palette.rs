//! Pickers of the native shell: Search Everywhere (UI-005, unified UI
//! U5) and choosers (run task, theme).
//!
//! Search Everywhere is the one surface for what were the command
//! palette, quick open and Go to Symbol (NF-011, ports of
//! `CommandPalette.tsx` and `QuickOpen.tsx`): categories All, Files,
//! Symbols and Actions, and a hand-over to workspace search. The command
//! palette and quick open shortcuts open it on their category. This
//! module keeps the query, the category, the selected row, the keys, and
//! when to ask the language servers for symbols. The rows come from the
//! core (command registry, its fuzzy file list, its symbol search); the
//! host lists them and draws. A category with no provider is absent: no
//! recent-files or settings category until the core lists them.

use std::time::{Duration, Instant};

use ide_core::symbols::{SymbolItem, SymbolScope, SymbolSearch};

/// Rows a picker shows at most (the WebView's limit).
pub const LIMIT: usize = 50;

/// Wait for a pause in typing before asking the servers for symbols.
pub const SYMBOL_DELAY: Duration = Duration::from_millis(150);

/// The longest query kept; typing past it is ignored.
pub const MAX_QUERY: usize = 512;

/// Rows each category contributes to All, at most.
pub const ALL_LIMIT: usize = 8;

/// A category of Search Everywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    All,
    Files,
    /// Classes and other types (U5).
    Classes,
    Symbols,
    Actions,
}

impl Category {
    pub fn title(self) -> &'static str {
        match self {
            Category::All => "All",
            Category::Files => "Files",
            Category::Classes => "Classes",
            Category::Symbols => "Symbols",
            Category::Actions => "Actions",
        }
    }
}

/// The categories present: files and symbols need an open workspace
/// (their providers are the workspace file list and its language
/// servers); actions are always there.
pub fn categories(workspace: bool) -> Vec<Category> {
    if workspace {
        vec![
            Category::All,
            Category::Files,
            Category::Classes,
            Category::Symbols,
            Category::Actions,
        ]
    } else {
        vec![Category::Actions]
    }
}

/// The hand-over row's text: the query, sent to workspace search.
pub fn handover(query: &str, workspace: bool) -> Option<String> {
    let query = query.trim();
    (workspace && !query.is_empty() && !query.starts_with('#'))
        .then(|| format!("Find in Files: {query}"))
}

/// Where the file rows come from: the index's listings, or a walk of
/// the folders; and whether files changed since (the list is made again
/// when Search Everywhere opens next).
pub fn files_note(from_index: bool, stale: bool) -> Option<&'static str> {
    match (from_index, stale) {
        (_, true) => Some("files changed since this list was made"),
        (true, false) => Some("from the index"),
        (false, false) => None,
    }
}

/// How sure one symbol row is, when it is not a language server's
/// answer: results from the symbol index are read from syntax, so names
/// are not resolved and generated declarations are missing.
pub fn symbol_class(item: &SymbolItem) -> Option<&'static str> {
    item.is_approximate().then_some("approximate (from syntax)")
}

/// What the symbol rows say about themselves when they may be
/// incomplete (approximate results are labelled one by one, see
/// [`symbol_class`]).
pub fn symbol_note(search: &SymbolSearch) -> Option<&'static str> {
    if search.pending > 0 {
        Some("partial: servers are still answering")
    } else if search.index_pending {
        Some("partial: the symbol index is still looking")
    } else if search.truncated {
        Some("partial: more matches than shown")
    } else if !search.errors.is_empty() {
        Some("partial: a server failed")
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Search Everywhere on a category. In All and Files, `#` and a name
    /// searches symbols.
    Everywhere(Category),
    /// A list the host supplies (tasks, themes), with its label.
    Choose { label: String, placeholder: String },
}

/// What the query asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode<'a> {
    /// Every category, each bounded by [`ALL_LIMIT`].
    All(&'a str),
    Commands,
    Files(&'a str),
    Symbols(&'a str),
    Choose(&'a str),
}

/// `#name` searches symbols; anything else file names (`modeOf`).
pub fn mode_of(query: &str) -> (bool, &str) {
    match query.strip_prefix('#') {
        Some(rest) => (true, rest.trim()),
        None => (false, query),
    }
}

/// Keys a picker handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
    Enter,
    Escape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing to do, or the selection moved.
    Stay,
    /// Row `n` was chosen; the picker is closed.
    Chosen(usize),
    Closed,
}

/// Rows a page key moves.
const PAGE: usize = 10;

#[derive(Debug, Clone)]
pub struct Palette {
    pub kind: Kind,
    query: String,
    pub selected: usize,
    /// When the symbol query becomes due (typing paused).
    symbol_due: Option<Instant>,
    /// The symbol text last asked for.
    asked: Option<String>,
    /// The servers were asked once: closing cancels their work.
    used_symbols: bool,
}

impl Palette {
    fn with(kind: Kind, query: &str) -> Self {
        let mut p = Self {
            kind,
            query: String::new(),
            selected: 0,
            symbol_due: None,
            asked: None,
            used_symbols: false,
        };
        p.set_query(query, Instant::now());
        p
    }

    /// Search Everywhere on `category`, starting with `initial`.
    pub fn everywhere(category: Category, initial: &str) -> Self {
        let mut p = Self::with(Kind::Everywhere(category), initial);
        // Opening asks nothing until a name is typed.
        p.symbol_due = None;
        p
    }

    /// The command palette's shortcut: Search Everywhere on Actions.
    pub fn commands() -> Self {
        Self::everywhere(Category::Actions, "")
    }

    /// Quick open's shortcut: Search Everywhere on Files, starting with
    /// `initial` (`#` for Go to Symbol).
    pub fn quick_open(initial: &str) -> Self {
        Self::everywhere(Category::Files, initial)
    }

    /// The category, for Search Everywhere.
    pub fn category(&self) -> Option<Category> {
        match self.kind {
            Kind::Everywhere(c) => Some(c),
            Kind::Choose { .. } => None,
        }
    }

    /// Show `category` (a tab was chosen). The query stays.
    pub fn set_category(&mut self, category: Category, now: Instant) {
        if let Kind::Everywhere(c) = &mut self.kind
            && *c != category
        {
            *c = category;
            self.selected = 0;
            self.asked = None;
            self.symbol_due = self.symbol_text().map(|_| now + SYMBOL_DELAY);
        }
    }

    /// Move to the next (`step` 1) or previous (-1) of `present`.
    pub fn cycle_category(&mut self, present: &[Category], step: isize, now: Instant) {
        let Some(current) = self.category() else {
            return;
        };
        if present.is_empty() {
            return;
        }
        let at = present.iter().position(|c| *c == current).unwrap_or(0) as isize;
        let next = (at + step).rem_euclid(present.len() as isize) as usize;
        self.set_category(present[next], now);
    }

    pub fn choose(label: &str, placeholder: &str) -> Self {
        Self::with(
            Kind::Choose {
                label: label.into(),
                placeholder: placeholder.into(),
            },
            "",
        )
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn mode(&self) -> Mode<'_> {
        match &self.kind {
            Kind::Choose { .. } => Mode::Choose(&self.query),
            Kind::Everywhere(Category::Actions) => Mode::Commands,
            Kind::Everywhere(Category::Symbols | Category::Classes) => {
                Mode::Symbols(self.query.trim())
            }
            Kind::Everywhere(Category::Files) => match mode_of(&self.query) {
                (true, text) => Mode::Symbols(text),
                (false, text) => Mode::Files(text),
            },
            Kind::Everywhere(Category::All) => match mode_of(&self.query) {
                (true, text) => Mode::Symbols(text),
                (false, text) => Mode::All(text),
            },
        }
    }

    /// Which symbols the current category lists.
    pub fn symbol_scope(&self) -> SymbolScope {
        match self.kind {
            Kind::Everywhere(Category::Classes) => SymbolScope::Types,
            _ => SymbolScope::All,
        }
    }

    /// The symbol text the current mode asks the servers for, if any.
    fn symbol_text(&self) -> Option<&str> {
        match self.mode() {
            Mode::Symbols(t) | Mode::All(t) if !t.trim().is_empty() => Some(t.trim()),
            _ => None,
        }
    }

    /// The accessible name and placeholder of the field.
    pub fn label(&self) -> (&str, &str) {
        match &self.kind {
            Kind::Everywhere(c) => (
                "Search Everywhere",
                match c {
                    Category::All => "Type a file, symbol or action",
                    Category::Files => "Type a file name, or # and a symbol name",
                    Category::Classes => "Type a class or type name",
                    Category::Symbols => "Type a symbol name",
                    Category::Actions => "Type a command",
                },
            ),
            Kind::Choose { label, placeholder } => (label, placeholder),
        }
    }

    /// The query changed (typed text). The selection goes back to the
    /// first row; a symbol query is asked after a pause.
    pub fn set_query(&mut self, query: &str, now: Instant) {
        let query = match query.char_indices().nth(MAX_QUERY) {
            Some((end, _)) => &query[..end],
            None => query,
        };
        if query == self.query {
            return;
        }
        self.query = query.to_owned();
        self.selected = 0;
        self.symbol_due = self.symbol_text().map(|_| now + SYMBOL_DELAY);
    }

    /// When the host should look again (a symbol query is waiting).
    pub fn next_wakeup(&self) -> Option<Instant> {
        self.symbol_due
    }

    /// The symbol text to ask the servers for now, once per pause. The
    /// core cancels the previous query itself.
    pub fn symbol_request(&mut self, now: Instant) -> Option<String> {
        let due = self.symbol_due?;
        if now < due {
            return None;
        }
        self.symbol_due = None;
        let text = self.symbol_text()?.to_owned();
        if self.asked.as_deref() == Some(text.as_str()) {
            return None;
        }
        self.asked = Some(text.clone());
        self.used_symbols = true;
        Some(text)
    }

    /// The servers were asked: the host cancels their work on close.
    pub fn used_symbols(&self) -> bool {
        self.used_symbols
    }

    /// A key, with `count` rows listed. Enter on an empty list does
    /// nothing; Escape closes.
    pub fn key(&mut self, key: Key, count: usize) -> Outcome {
        let last = count.saturating_sub(1);
        match key {
            Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Down => self.selected = (self.selected + 1).min(last),
            Key::PageUp => self.selected = self.selected.saturating_sub(PAGE),
            Key::PageDown => self.selected = (self.selected + PAGE).min(last),
            Key::Home => self.selected = 0,
            Key::End => self.selected = last,
            Key::Enter => {
                return if self.selected < count {
                    Outcome::Chosen(self.selected)
                } else {
                    Outcome::Stay
                };
            }
            Key::Escape => return Outcome::Closed,
        }
        Outcome::Stay
    }

    /// The list got shorter: keep the selection on a row.
    pub fn clamp(&mut self, count: usize) {
        self.selected = self.selected.min(count.saturating_sub(1));
    }
}

/// What the symbol list says when it has no rows (`symbolStatus`).
pub fn symbol_status(search: Option<&SymbolSearch>, text: &str) -> Option<String> {
    if text.is_empty() {
        return Some("Type a symbol name".into());
    }
    let Some(search) = search.filter(|s| s.query == text) else {
        return Some("Searching symbols…".into());
    };
    if !search.items.is_empty() {
        return None;
    }
    if search.pending > 0 || search.index_pending {
        return Some("Searching symbols…".into());
    }
    Some(
        search
            .errors
            .first()
            .cloned()
            .unwrap_or_else(|| "No matching symbols".into()),
    )
}

/// The choices of a chooser that match `query`: every word, in any order
/// (the palette's filter), as indexes into `items`.
pub fn filter_items(items: &[String], query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    items
        .iter()
        .enumerate()
        .filter(|(_, item)| {
            let item = item.to_lowercase();
            words.iter().all(|w| item.contains(w))
        })
        .map(|(i, _)| i)
        .take(LIMIT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_rows_say_where_they_come_from() {
        assert_eq!(files_note(true, false), Some("from the index"));
        assert_eq!(files_note(false, false), None);
        assert_eq!(
            files_note(true, true),
            Some("files changed since this list was made")
        );
    }

    #[test]
    fn hash_switches_quick_open_to_symbols() {
        assert_eq!(mode_of("main"), (false, "main"));
        assert_eq!(mode_of("# Foo "), (true, "Foo"));
        let mut p = Palette::quick_open("");
        assert_eq!(p.mode(), Mode::Files(""));
        p.set_query("#bar", Instant::now());
        assert_eq!(p.mode(), Mode::Symbols("bar"));
        assert_eq!(Palette::commands().mode(), Mode::Commands);
    }

    #[test]
    fn search_everywhere_has_categories_and_keeps_the_query() {
        let t = Instant::now();
        assert_eq!(categories(false), [Category::Actions], "no workspace");
        let present = categories(true);
        let mut p = Palette::everywhere(Category::All, "main");
        assert_eq!(p.mode(), Mode::All("main"));
        assert_eq!(p.next_wakeup(), None, "opening asks nothing");
        p.cycle_category(&present, 1, t);
        assert_eq!(p.category(), Some(Category::Files));
        assert_eq!(p.mode(), Mode::Files("main"));
        p.cycle_category(&present, 1, t);
        assert_eq!(p.category(), Some(Category::Classes));
        assert_eq!(p.mode(), Mode::Symbols("main"));
        assert_eq!(p.symbol_scope(), SymbolScope::Types);
        assert_eq!(p.next_wakeup(), Some(t + SYMBOL_DELAY), "types asked");
        assert_eq!(p.symbol_request(t + SYMBOL_DELAY).as_deref(), Some("main"));
        p.cycle_category(&present, 1, t);
        assert_eq!(p.mode(), Mode::Symbols("main"));
        assert_eq!(p.symbol_scope(), SymbolScope::All);
        assert_eq!(p.next_wakeup(), Some(t + SYMBOL_DELAY), "symbols asked");
        assert_eq!(
            p.symbol_request(t + SYMBOL_DELAY).as_deref(),
            Some("main"),
            "the same text is asked again for another scope"
        );
        p.cycle_category(&present, 1, t);
        assert_eq!(p.mode(), Mode::Commands);
        p.cycle_category(&present, 1, t);
        assert_eq!(p.category(), Some(Category::All), "wraps");
        p.cycle_category(&present, -1, t);
        assert_eq!(p.category(), Some(Category::Actions));
        // The shortcuts of the old surfaces open their category.
        assert_eq!(Palette::commands().category(), Some(Category::Actions));
        assert_eq!(Palette::quick_open("").category(), Some(Category::Files));
        assert_eq!(Palette::commands().label().0, "Search Everywhere");
    }

    #[test]
    fn approximate_rows_and_a_looking_index_are_labelled() {
        let item = |confidence| SymbolItem {
            name: "Order".into(),
            kind: "struct",
            container: None,
            path: "/w/a.rs".into(),
            position: None,
            external: false,
            server: "syntax".into(),
            confidence,
        };
        assert_eq!(
            symbol_class(&item(ide_core::symbols::Confidence::Approximate)),
            Some("approximate (from syntax)")
        );
        assert_eq!(
            symbol_class(&item(ide_core::symbols::Confidence::Derived)),
            None
        );
        let s = SymbolSearch {
            query: "a".into(),
            index_pending: true,
            ..SymbolSearch::default()
        };
        assert_eq!(
            symbol_note(&s),
            Some("partial: the symbol index is still looking")
        );
        assert_eq!(
            symbol_status(Some(&s), "a").as_deref(),
            Some("Searching symbols…")
        );
    }

    #[test]
    fn all_asks_symbols_after_a_pause_and_cancels_by_replacing() {
        let t = Instant::now();
        let mut p = Palette::everywhere(Category::All, "");
        p.set_query("fo", t);
        p.set_query("foo", t + Duration::from_millis(50));
        assert_eq!(p.symbol_request(t + Duration::from_millis(100)), None);
        assert_eq!(
            p.symbol_request(t + Duration::from_millis(50) + SYMBOL_DELAY),
            Some("foo".into()),
            "only the last text is asked: the core cancels the one before"
        );
        p.set_query("", t + Duration::from_secs(1));
        assert_eq!(p.next_wakeup(), None, "an empty query asks nothing");
    }

    #[test]
    fn the_hand_over_and_partial_symbols_are_labelled() {
        assert_eq!(
            handover(" needle ", true).as_deref(),
            Some("Find in Files: needle")
        );
        assert_eq!(handover("", true), None);
        assert_eq!(handover("#sym", true), None);
        assert_eq!(handover("needle", false), None, "no workspace to search");
        let mut s = SymbolSearch {
            pending: 1,
            ..SymbolSearch::default()
        };
        assert!(symbol_note(&s).is_some());
        s.pending = 0;
        assert_eq!(symbol_note(&s), None);
        s.truncated = true;
        assert!(symbol_note(&s).is_some());
    }

    #[test]
    fn symbols_are_asked_after_a_pause_once_per_text() {
        let t = Instant::now();
        let mut p = Palette::quick_open("#");
        assert_eq!(p.symbol_request(t + SYMBOL_DELAY), None, "nothing typed");
        p.set_query("#fo", t);
        p.set_query("#foo", t + Duration::from_millis(100));
        assert_eq!(p.symbol_request(t + Duration::from_millis(200)), None);
        assert_eq!(
            p.next_wakeup(),
            Some(t + Duration::from_millis(100) + SYMBOL_DELAY)
        );
        assert_eq!(
            p.symbol_request(t + Duration::from_millis(250)),
            Some("foo".into())
        );
        assert_eq!(p.symbol_request(t + Duration::from_secs(1)), None);
        assert!(p.used_symbols());
        p.set_query("#foo ", t + Duration::from_secs(2));
        assert_eq!(
            p.symbol_request(t + Duration::from_secs(3)),
            None,
            "same text after trimming is not asked again"
        );
        p.set_query("main", t + Duration::from_secs(4));
        assert_eq!(p.next_wakeup(), None, "file mode asks nothing");
    }

    #[test]
    fn keys_move_choose_and_close() {
        let mut p = Palette::commands();
        assert_eq!(p.key(Key::Enter, 0), Outcome::Stay, "empty list");
        assert_eq!(p.key(Key::Down, 3), Outcome::Stay);
        assert_eq!(p.key(Key::Down, 3), Outcome::Stay);
        assert_eq!(p.key(Key::Down, 3), Outcome::Stay);
        assert_eq!(p.selected, 2, "stops at the last row");
        assert_eq!(p.key(Key::Home, 3), Outcome::Stay);
        assert_eq!(p.key(Key::PageDown, 30), Outcome::Stay);
        assert_eq!(p.selected, 10);
        assert_eq!(p.key(Key::Enter, 30), Outcome::Chosen(10));
        p.set_query("x", Instant::now());
        assert_eq!(p.selected, 0, "typing selects the first row");
        p.selected = 5;
        p.clamp(2);
        assert_eq!(p.selected, 1);
        assert_eq!(p.key(Key::Escape, 2), Outcome::Closed);
    }

    #[test]
    fn the_query_is_bounded() {
        let mut p = Palette::commands();
        p.set_query(&"é".repeat(MAX_QUERY + 10), Instant::now());
        assert_eq!(p.query().chars().count(), MAX_QUERY);
    }

    #[test]
    fn symbol_status_matches_the_webview() {
        assert_eq!(
            symbol_status(None, "").as_deref(),
            Some("Type a symbol name")
        );
        assert_eq!(
            symbol_status(None, "a").as_deref(),
            Some("Searching symbols…")
        );
        let mut s = SymbolSearch {
            query: "a".into(),
            pending: 1,
            ..SymbolSearch::default()
        };
        assert_eq!(
            symbol_status(Some(&s), "a").as_deref(),
            Some("Searching symbols…")
        );
        s.pending = 0;
        assert_eq!(
            symbol_status(Some(&s), "a").as_deref(),
            Some("No matching symbols")
        );
        s.errors.push("rust-analyzer: timed out".into());
        assert_eq!(
            symbol_status(Some(&s), "a").as_deref(),
            Some("rust-analyzer: timed out")
        );
        assert_eq!(
            symbol_status(Some(&s), "b").as_deref(),
            Some("Searching symbols…"),
            "an older query's answer is not shown"
        );
    }

    #[test]
    fn choosers_filter_by_every_word() {
        let items = vec![
            "cargo build".to_string(),
            "cargo test".into(),
            "npm test".into(),
        ];
        assert_eq!(filter_items(&items, "test cargo"), [1]);
        assert_eq!(filter_items(&items, ""), [0, 1, 2]);
    }
}
