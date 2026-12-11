//! The Structure tool window (NF-014; WebView: Outline.tsx): the symbols
//! of the active editor's file as a tree, from the language server's
//! outline ([`super::semantics::Semantic::outline`]). It follows the
//! caret, filters by name, folds and unfolds symbols, and moves the
//! caret to a symbol's name when one is chosen. Toolkit-free: a host
//! draws [`Structure::rows`] and forwards keys and clicks.

use std::collections::HashSet;

use super::semantics::{Outline, Symbol, current_symbol};

/// Rows shown; a filter or folding narrows a longer outline (the core
/// bounds the outline itself and says when it cut it short).
pub const MAX_ROWS: usize = 5_000;

/// Why there is nothing to list (the WebView's empty states).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Empty {
    /// No editor is open.
    NoEditor,
    /// No outline: the file's language service has none, or is starting.
    NoOutline,
    /// The outline has no symbols.
    NoSymbols,
    /// The filter matches nothing.
    NoMatch,
}

impl Empty {
    pub fn text(self) -> &'static str {
        match self {
            Empty::NoEditor => "No editor is open.",
            Empty::NoOutline => "No outline: the file's language service has none, or is starting.",
            Empty::NoSymbols => "No symbols.",
            Empty::NoMatch => "No symbol matches the filter.",
        }
    }
}

/// One row of the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// Index of the symbol in the outline.
    pub symbol: usize,
    pub name: String,
    pub detail: Option<String>,
    pub kind: &'static str,
    pub depth: usize,
    /// It has children (shown or folded).
    pub parent: bool,
    pub folded: bool,
    /// The symbol the caret is in.
    pub current: bool,
}

/// What the host should do after a key or click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Go {
    /// Move the caret to this character range (a symbol's name) and
    /// reveal it; `focus` gives the editor the keyboard (Enter, a click
    /// does not).
    Reveal {
        range: std::ops::Range<usize>,
        focus: bool,
    },
}

/// Keys the tree handles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
    Home,
    End,
}

/// State of the Structure tool window for the active editor.
#[derive(Debug, Default)]
pub struct Structure {
    /// Folded symbols, by their path of names (stable across edits).
    folded: HashSet<Vec<String>>,
    pub filter: String,
    /// Select the caret's symbol as it moves.
    pub follow: bool,
    /// The selected row's symbol path.
    selected: Option<Vec<String>>,
}

/// LSP symbol kind names (1 file ... 26 type parameter).
pub fn kind_name(kind: u32) -> &'static str {
    const NAMES: [&str; 26] = [
        "file",
        "module",
        "namespace",
        "package",
        "class",
        "method",
        "property",
        "field",
        "constructor",
        "enum",
        "interface",
        "function",
        "variable",
        "constant",
        "string",
        "number",
        "boolean",
        "array",
        "object",
        "key",
        "null",
        "enum member",
        "struct",
        "event",
        "operator",
        "type parameter",
    ];
    kind.checked_sub(1)
        .and_then(|i| NAMES.get(i as usize))
        .copied()
        .unwrap_or("symbol")
}

/// Each symbol's path of names from the outermost (the key of folding
/// and selection, which survives edits that move offsets).
fn paths(symbols: &[Symbol]) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::with_capacity(symbols.len());
    let mut stack: Vec<(usize, String)> = Vec::new();
    for s in symbols {
        while stack.last().is_some_and(|(d, _)| *d >= s.depth) {
            stack.pop();
        }
        stack.push((s.depth, s.name.clone()));
        out.push(stack.iter().map(|(_, n)| n.clone()).collect());
    }
    out
}

impl Structure {
    pub fn new() -> Self {
        Self {
            follow: true,
            ..Self::default()
        }
    }

    /// The rows to draw, or why there are none. `caret` is the editor's
    /// caret (characters) for the current-symbol mark and following.
    pub fn rows(
        &mut self,
        outline: Option<&Outline>,
        caret: Option<usize>,
    ) -> Result<Vec<Row>, Empty> {
        let Some(outline) = outline else {
            return Err(if caret.is_none() {
                Empty::NoEditor
            } else {
                Empty::NoOutline
            });
        };
        if outline.symbols.is_empty() {
            return Err(Empty::NoSymbols);
        }
        let paths = paths(&outline.symbols);
        let current = caret.and_then(|c| current_symbol(outline, c));
        if self.follow
            && let Some(i) = current
        {
            self.selected = Some(paths[i].clone());
        }
        let filter = self.filter.to_lowercase();
        let symbols = &outline.symbols;
        // With a filter: matches and their ancestors, unfolded.
        let keep: Vec<bool> = if filter.is_empty() {
            vec![true; symbols.len()]
        } else {
            let mut keep = vec![false; symbols.len()];
            for (i, s) in symbols.iter().enumerate() {
                if s.name.to_lowercase().contains(&filter) {
                    keep[i] = true;
                    // Ancestors: the nearest earlier symbol at each
                    // shallower depth.
                    let mut depth = s.depth;
                    for j in (0..i).rev() {
                        if symbols[j].depth < depth {
                            keep[j] = true;
                            depth = symbols[j].depth;
                        }
                    }
                }
            }
            keep
        };
        let mut rows = Vec::new();
        let mut hidden_below: Option<usize> = None;
        for (i, s) in symbols.iter().enumerate() {
            if let Some(d) = hidden_below {
                if s.depth > d {
                    continue;
                }
                hidden_below = None;
            }
            if !keep[i] {
                continue;
            }
            let parent = symbols.get(i + 1).is_some_and(|n| n.depth > s.depth);
            let folded = parent && filter.is_empty() && self.folded.contains(&paths[i]);
            if folded {
                hidden_below = Some(s.depth);
            }
            rows.push(Row {
                symbol: i,
                name: s.name.clone(),
                detail: s.detail.clone(),
                kind: kind_name(s.kind),
                depth: s.depth,
                parent,
                folded,
                current: current == Some(i),
            });
            if rows.len() >= MAX_ROWS {
                break;
            }
        }
        if rows.is_empty() {
            return Err(Empty::NoMatch);
        }
        Ok(rows)
    }

    /// The selected row among `rows`.
    pub fn selected(&self, outline: &Outline, rows: &[Row]) -> Option<usize> {
        let want = self.selected.as_ref()?;
        let paths = paths(&outline.symbols);
        rows.iter().position(|r| &paths[r.symbol] == want)
    }

    /// Select a row (a click), and reveal its symbol without moving the
    /// keyboard.
    pub fn click(&mut self, outline: &Outline, row: &Row) -> Go {
        self.selected = Some(paths(&outline.symbols)[row.symbol].clone());
        Go::Reveal {
            range: outline.symbols[row.symbol].name_range.clone(),
            focus: false,
        }
    }

    /// Fold or unfold a row's children.
    pub fn toggle(&mut self, outline: &Outline, row: &Row) {
        let path = paths(&outline.symbols)[row.symbol].clone();
        if !self.folded.remove(&path) {
            self.folded.insert(path);
        }
    }

    /// A key in the tree.
    pub fn key(&mut self, outline: &Outline, rows: &[Row], key: Key) -> Option<Go> {
        if rows.is_empty() {
            return None;
        }
        let paths = paths(&outline.symbols);
        let at = self.selected(outline, rows);
        let select = |s: &mut Self, i: usize| s.selected = Some(paths[rows[i].symbol].clone());
        // Keys move the selection away from the caret: stop following
        // until the caret moves the tree again (the host turns it back).
        match key {
            Key::Down => select(self, at.map_or(0, |i| (i + 1).min(rows.len() - 1))),
            Key::Up => select(self, at.map_or(0, |i| i.saturating_sub(1))),
            Key::Home => select(self, 0),
            Key::End => select(self, rows.len() - 1),
            Key::Right => {
                let i = at?;
                if rows[i].folded {
                    self.folded.remove(&paths[rows[i].symbol]);
                } else if rows[i].parent && i + 1 < rows.len() {
                    select(self, i + 1);
                }
            }
            Key::Left => {
                let i = at?;
                if rows[i].parent && !rows[i].folded {
                    self.folded.insert(paths[rows[i].symbol].clone());
                } else if let Some(p) = (0..i).rev().find(|j| rows[*j].depth < rows[i].depth) {
                    select(self, p);
                }
            }
            Key::Enter => {
                let i = at?;
                return Some(Go::Reveal {
                    range: outline.symbols[rows[i].symbol].name_range.clone(),
                    focus: true,
                });
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sym(name: &str, range: std::ops::Range<usize>, depth: usize) -> Symbol {
        Symbol {
            name: name.into(),
            detail: None,
            kind: 12,
            name_range: range.start + 3..range.start + 3 + name.len(),
            range,
            depth,
        }
    }

    fn outline() -> Outline {
        Outline {
            symbols: vec![
                sym("m", 0..40, 0),
                sym("a", 10..19, 1),
                sym("b", 20..30, 1),
                sym("main", 50..80, 0),
            ],
            truncated: false,
            current: true,
        }
    }

    fn names(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn rows_follow_the_caret_fold_and_filter() {
        let o = outline();
        let mut s = Structure::new();
        let rows = s.rows(Some(&o), Some(12)).unwrap();
        assert_eq!(names(&rows), ["m", "a", "b", "main"]);
        assert!(rows[1].current && rows[0].parent && !rows[1].parent);
        assert_eq!(s.selected(&o, &rows), Some(1), "follows the caret into `a`");
        assert_eq!(rows[1].kind, "function");
        // Fold `m`.
        s.toggle(&o, &rows[0].clone());
        let rows = s.rows(Some(&o), Some(60)).unwrap();
        assert_eq!(names(&rows), ["m", "main"]);
        assert!(rows[0].folded);
        // A filter shows matches with their ancestors, unfolded.
        s.filter = "B".into();
        assert_eq!(names(&s.rows(Some(&o), Some(60)).unwrap()), ["m", "b"]);
        s.filter = "zzz".into();
        assert_eq!(s.rows(Some(&o), Some(60)), Err(Empty::NoMatch));
    }

    #[test]
    fn keys_walk_the_tree_and_enter_goes_to_the_name() {
        let o = outline();
        let mut s = Structure::new();
        s.follow = false;
        let rows = s.rows(Some(&o), Some(0)).unwrap();
        assert_eq!(s.key(&o, &rows, Key::Down), None);
        assert_eq!(s.selected(&o, &rows), Some(0));
        s.key(&o, &rows, Key::Right); // into the first child
        assert_eq!(s.selected(&o, &rows), Some(1));
        s.key(&o, &rows, Key::Left); // back to the parent
        assert_eq!(s.selected(&o, &rows), Some(0));
        s.key(&o, &rows, Key::Left); // fold it
        let rows = s.rows(Some(&o), Some(0)).unwrap();
        assert_eq!(names(&rows), ["m", "main"]);
        s.key(&o, &rows, Key::End);
        assert_eq!(
            s.key(&o, &rows, Key::Enter),
            Some(Go::Reveal {
                range: 53..57,
                focus: true
            })
        );
    }

    #[test]
    fn empty_states_say_why() {
        let mut s = Structure::new();
        assert_eq!(s.rows(None, None), Err(Empty::NoEditor));
        assert_eq!(s.rows(None, Some(3)), Err(Empty::NoOutline));
        let none = Outline::default();
        assert_eq!(s.rows(Some(&none), Some(3)), Err(Empty::NoSymbols));
    }
}
