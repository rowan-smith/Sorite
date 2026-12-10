//! Pickers of the native shell (NF-011): the command palette, quick open
//! (files, or `#` and a workspace symbol) and choosers (run task, theme).
//! A port of `CommandPalette.tsx` and `QuickOpen.tsx`: the query, the
//! selected row, the keys, and when to ask the language servers for
//! symbols. The rows come from the core (command registry, its fuzzy
//! file list, its symbol search); the host lists them and draws.

use std::time::{Duration, Instant};

use ide_core::symbols::SymbolSearch;

/// Rows a picker shows at most (the WebView's limit).
pub const LIMIT: usize = 50;

/// Wait for a pause in typing before asking the servers for symbols.
pub const SYMBOL_DELAY: Duration = Duration::from_millis(150);

/// The longest query kept; typing past it is ignored.
pub const MAX_QUERY: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Commands,
    /// Files, or symbols after `#`.
    QuickOpen,
    /// A list the host supplies (tasks, themes), with its label.
    Choose {
        label: String,
        placeholder: String,
    },
}

/// What the query asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode<'a> {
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

    pub fn commands() -> Self {
        Self::with(Kind::Commands, "")
    }

    /// Quick open, starting with `initial` (`#` for Go to Symbol).
    pub fn quick_open(initial: &str) -> Self {
        let mut p = Self::with(Kind::QuickOpen, initial);
        // Opening on `#` asks nothing until a name is typed.
        p.symbol_due = None;
        p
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
            Kind::Commands => Mode::Commands,
            Kind::Choose { .. } => Mode::Choose(&self.query),
            Kind::QuickOpen => match mode_of(&self.query) {
                (true, text) => Mode::Symbols(text),
                (false, text) => Mode::Files(text),
            },
        }
    }

    /// The accessible name and placeholder of the field.
    pub fn label(&self) -> (&str, &str) {
        match &self.kind {
            Kind::Commands => ("Command palette", "Type a command"),
            Kind::QuickOpen => (
                "Go to file or symbol",
                "Type a file name, or # and a symbol name",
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
        self.symbol_due = match self.mode() {
            Mode::Symbols(text) if !text.is_empty() => Some(now + SYMBOL_DELAY),
            _ => None,
        };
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
        let Mode::Symbols(text) = self.mode() else {
            return None;
        };
        let text = text.to_owned();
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
    if search.pending > 0 {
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
