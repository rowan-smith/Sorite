//! Views that extensions contribute (PF-010, NF-022): drawn by the
//! window's own components from a page of rows that the core's capability
//! returned and already bounded and cleaned (`sanitize_tree`). A port of
//! the WebView workbench's `treeModel.ts` and `DeclarativeView.tsx` state.
//!
//! A view asks for data only while it is shown and releases it when
//! hidden; every string a contributor sent is plain text, drawn as text
//! with the contributor named beside it. Trees, lists, tables and plain
//! text are drawn; forms and Markdown say they are not available, and so
//! does the WebView workbench for everything but trees.

use std::collections::{BTreeMap, BTreeSet};

use ide_core::Ide;
use ide_core::capabilities::CallTicket;
use ide_core::presentation::{Cell, TreePage, TreeRow, ViewContent, ViewData, ViewModelKind};

/// A row as drawn: its path of ids, depth (1-based) and place among its
/// siblings.
#[derive(Debug, Clone, PartialEq)]
pub struct VisibleRow<'a> {
    pub key: String,
    pub row: &'a TreeRow,
    pub level: usize,
    pub set_size: usize,
    pub pos_in_set: usize,
    pub parent: Option<String>,
    pub expandable: bool,
}

/// Rows on screen: children only under expanded rows.
pub fn visible_rows<'a>(rows: &'a [TreeRow], expanded: &BTreeSet<String>) -> Vec<VisibleRow<'a>> {
    fn walk<'a>(
        list: &'a [TreeRow],
        level: usize,
        parent: Option<&str>,
        expanded: &BTreeSet<String>,
        out: &mut Vec<VisibleRow<'a>>,
    ) {
        for (i, row) in list.iter().enumerate() {
            let key = match parent {
                None => row.id.clone(),
                Some(p) => format!("{p}/{}", row.id),
            };
            let expandable = !row.children.is_empty();
            let open = expandable && expanded.contains(&key);
            out.push(VisibleRow {
                key: key.clone(),
                row,
                level,
                set_size: list.len(),
                pos_in_set: i + 1,
                parent: parent.map(str::to_owned),
                expandable,
            });
            if open {
                walk(&row.children, level + 1, Some(&key), expanded, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(rows, 1, None, expanded, &mut out);
    out
}

/// The keys of every row that has rows under it.
fn parents(rows: &[TreeRow]) -> BTreeSet<String> {
    fn walk(rows: &[TreeRow], prefix: &str, out: &mut BTreeSet<String>) {
        for r in rows.iter().filter(|r| !r.children.is_empty()) {
            let key = format!("{prefix}{}", r.id);
            walk(&r.children, &format!("{key}/"), out);
            out.insert(key);
        }
    }
    let mut out = BTreeSet::new();
    walk(rows, "", &mut out);
    out
}

/// A cell as text (icons draw nothing).
pub fn cell_text(cell: &Cell) -> String {
    match cell {
        Cell::Text(t) | Cell::Badge(t) | Cell::Path(t) => t.clone(),
        Cell::Number(n) if n.is_finite() => n.to_string(),
        Cell::Number(_) | Cell::Icon(_) => String::new(),
        Cell::Timestamp(ms) => timestamp(*ms),
    }
}

/// Milliseconds since the Unix epoch as `YYYY-MM-DDTHH:MM:SS.mmmZ` (the
/// WebView's `toISOString`).
fn timestamp(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let milli = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rest = secs.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{milli:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// The accessible name: the label and its cells' text.
pub fn accessible_name(row: &TreeRow) -> String {
    std::iter::once(row.label.clone())
        .chain(row.cells.iter().map(cell_text))
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

/// [`accessible_name`] of a table's row: each cell after its heading.
pub fn accessible_table_name(row: &TreeRow, columns: &[String]) -> String {
    let cells = row.cells.iter().enumerate().filter_map(|(i, cell)| {
        let text = cell_text(cell);
        match columns.get(i + 1) {
            _ if text.is_empty() => None,
            Some(heading) => Some(format!("{heading}: {text}")),
            None => Some(text),
        }
    });
    std::iter::once(row.label.clone())
        .chain(cells)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Keys of the tree (WAI-ARIA tree view pattern).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TreeKey {
    Down,
    Up,
    Home,
    End,
    Right,
    Left,
    Enter,
}

/// What a key does on the focused row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TreeMove {
    Focus(String),
    Expand(String),
    Collapse(String),
    /// Run the row's first action.
    Activate(String),
}

/// What `key` does on the row `focused` (the first row when none).
pub fn tree_key(
    rows: &[VisibleRow<'_>],
    focused: Option<&str>,
    key: TreeKey,
    expanded: &BTreeSet<String>,
) -> Option<TreeMove> {
    let (first, last) = (rows.first()?, rows.last()?);
    let at = focused
        .and_then(|f| rows.iter().position(|r| r.key == f))
        .unwrap_or(0);
    let row = &rows[at];
    let key_at = |i: isize| {
        rows[i.clamp(0, rows.len() as isize - 1) as usize]
            .key
            .clone()
    };
    let at = at as isize;
    match key {
        TreeKey::Down => Some(TreeMove::Focus(key_at(at + 1))),
        TreeKey::Up => Some(TreeMove::Focus(key_at(at - 1))),
        TreeKey::Home => Some(TreeMove::Focus(first.key.clone())),
        TreeKey::End => Some(TreeMove::Focus(last.key.clone())),
        TreeKey::Right if !row.expandable => None,
        TreeKey::Right if !expanded.contains(&row.key) => Some(TreeMove::Expand(row.key.clone())),
        TreeKey::Right => Some(TreeMove::Focus(key_at(at + 1))),
        TreeKey::Left if row.expandable && expanded.contains(&row.key) => {
            Some(TreeMove::Collapse(row.key.clone()))
        }
        TreeKey::Left => row.parent.clone().map(TreeMove::Focus),
        TreeKey::Enter if !row.row.actions.is_empty() => Some(TreeMove::Activate(row.key.clone())),
        TreeKey::Enter => None,
    }
}

/// A line saying the page was cut to fit, if it was.
pub fn truncation_note(page: &TreePage) -> Option<&'static str> {
    page.truncated
        .then_some("Some of this view's data was cut or cleaned to fit Sorite's limits.")
}

/// What one contributed view shows now.
#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    /// Not asked for (hidden, or never shown).
    Idle,
    Pending,
    Ready(TreePage),
    Failed(String),
}

/// One shown contributed view's state.
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub data: Data,
    /// Rows of earlier pages, kept when a later page arrives.
    pub earlier: Vec<TreeRow>,
    /// The request in flight, if any.
    ticket: Option<CallTicket>,
    /// Whether the request in flight is for a later page.
    appending: bool,
    pub expanded: BTreeSet<String>,
    pub focused: Option<String>,
    /// A contributed tab's instance (type id, token) when the panel is a
    /// declarative tab's content (AW-002) rather than a view's.
    tab: Option<(String, String)>,
}

impl Default for Panel {
    fn default() -> Self {
        Self {
            data: Data::Idle,
            earlier: Vec::new(),
            ticket: None,
            appending: false,
            expanded: BTreeSet::new(),
            focused: None,
            tab: None,
        }
    }
}

impl Panel {
    /// Every row shown: earlier pages, then the latest.
    pub fn rows(&self) -> Vec<TreeRow> {
        let mut rows = self.earlier.clone();
        if let Data::Ready(page) = &self.data {
            rows.extend(page.rows.iter().cloned());
        }
        rows
    }

    /// The cursor of the next page, when there is one and nothing is in
    /// flight.
    pub fn next_page(&self) -> Option<&str> {
        match &self.data {
            Data::Ready(page) if self.ticket.is_none() => page.next.as_deref(),
            _ => None,
        }
    }
}

/// The contributed views' panels. A panel exists only while its view is
/// shown; at most one request per view is in flight (a newer one cancels
/// the older), so the work is bounded by the views on screen (three
/// docks).
#[derive(Debug, Default)]
pub struct Panels {
    panels: BTreeMap<String, Panel>,
    /// Requests made, for tests: proves hidden views ask for nothing.
    pub requests: u64,
}

impl Panels {
    pub fn get(&self, view: &str) -> Option<&Panel> {
        self.panels.get(view)
    }

    pub fn get_mut(&mut self, view: &str) -> Option<&mut Panel> {
        self.panels.get_mut(view)
    }

    /// `view` is on screen: ask for its first page if it has nothing.
    pub fn shown(&mut self, ide: &mut Ide, view: &str) {
        if !self.panels.contains_key(view) {
            self.panels.insert(view.to_owned(), Panel::default());
            self.request(ide, view, None);
        }
    }

    /// The declarative tab instance `token` of `tab_type` is on screen
    /// under panel `key`: ask for its first page if it has nothing.
    pub fn shown_tab(&mut self, ide: &mut Ide, key: &str, tab_type: &str, token: &str) {
        if !self.panels.contains_key(key) {
            self.panels.insert(
                key.to_owned(),
                Panel {
                    tab: Some((tab_type.to_owned(), token.to_owned())),
                    ..Panel::default()
                },
            );
            self.request(ide, key, None);
        }
    }

    /// Ask again from the first page (the data changed). Earlier pages,
    /// expansion and focus are kept until the answer replaces the rows.
    pub fn refresh(&mut self, ide: &mut Ide, view: &str) {
        if self.panels.contains_key(view) {
            self.request(ide, view, None);
        }
    }

    /// Ask for the page after the shown ones.
    pub fn more(&mut self, ide: &mut Ide, view: &str) {
        let Some(next) = self
            .panels
            .get(view)
            .and_then(|p| p.next_page().map(str::to_owned))
        else {
            return;
        };
        self.request(ide, view, Some(&next));
    }

    fn request(&mut self, ide: &mut Ide, view: &str, page: Option<&str>) {
        let Some(panel) = self.panels.get_mut(view) else {
            return;
        };
        if let Some(old) = panel.ticket.take() {
            ide.cancel_capability(old);
        }
        self.requests += 1;
        let asked = match &panel.tab {
            Some((tab_type, token)) => ide.request_tab_data(tab_type, token, page),
            None => ide.request_view_data(view, page),
        };
        match asked {
            Ok(ticket) => {
                panel.appending = page.is_some();
                panel.ticket = Some(ticket);
                if !panel.appending {
                    panel.data = match std::mem::replace(&mut panel.data, Data::Idle) {
                        // Keep what is shown while the new data comes.
                        Data::Ready(p) => Data::Ready(p),
                        _ => Data::Pending,
                    };
                }
                self.poll_one(ide, view);
            }
            Err(why) => {
                panel.data = Data::Failed(why);
            }
        }
    }

    /// Take the answers that arrived. True when any view changed.
    pub fn poll(&mut self, ide: &mut Ide) -> bool {
        let waiting: Vec<String> = self
            .panels
            .iter()
            .filter(|(_, p)| p.ticket.is_some())
            .map(|(v, _)| v.clone())
            .collect();
        let mut changed = false;
        for view in waiting {
            changed |= self.poll_one(ide, &view);
        }
        changed
    }

    fn poll_one(&mut self, ide: &mut Ide, view: &str) -> bool {
        let Some(panel) = self.panels.get_mut(view) else {
            return false;
        };
        let Some(ticket) = panel.ticket else {
            return false;
        };
        let content = match &panel.tab {
            Some((tab_type, _)) => ide.presentation().tab_type(tab_type).map(|t| &t.content),
            None => ide.presentation().view(view).map(|v| &v.content),
        };
        let written = matches!(content, Some(ViewContent::Packaged { .. }));
        let answer = match &panel.tab {
            Some((tab_type, _)) => ide.tab_data(tab_type, ticket),
            None => ide.view_data(view, ticket),
        };
        match answer {
            ViewData::Pending => false,
            ViewData::Ready(page) => {
                panel.ticket = None;
                if panel.appending {
                    if let Data::Ready(old) = std::mem::replace(&mut panel.data, Data::Idle) {
                        panel.earlier.extend(old.rows);
                    }
                } else {
                    panel.earlier.clear();
                }
                // What an author wrote out is short and starts open; a
                // query's tree starts folded.
                if written && !matches!(panel.data, Data::Ready(_)) {
                    panel.expanded = parents(&page.rows);
                }
                panel.data = Data::Ready(page);
                true
            }
            ViewData::Failed(why) => {
                panel.ticket = None;
                panel.data = Data::Failed(why);
                true
            }
        }
    }

    /// Views that are no longer shown give their data back.
    pub fn release_hidden(&mut self, ide: &mut Ide, shown: &dyn Fn(&str) -> bool) {
        let gone: Vec<String> = self.panels.keys().filter(|v| !shown(v)).cloned().collect();
        for view in gone {
            if let Some(ticket) = self.panels.remove(&view).and_then(|p| p.ticket) {
                ide.cancel_capability(ticket);
            }
        }
    }

    /// Views shown now (they have a panel).
    pub fn views(&self) -> impl Iterator<Item = &str> {
        self.panels.keys().map(String::as_str)
    }
}

/// What a contributed view of `kind` can show here.
pub fn drawable(kind: ViewModelKind) -> bool {
    matches!(
        kind,
        ViewModelKind::Tree | ViewModelKind::List | ViewModelKind::Table | ViewModelKind::Text
    )
}

/// The text shown for a kind this window does not draw (the WebView's).
pub const NOT_AVAILABLE: &str = "This kind of view is not available in this build.";

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::presentation::RowAction;

    fn row(id: &str, label: &str, children: Vec<TreeRow>) -> TreeRow {
        TreeRow {
            id: id.into(),
            label: label.into(),
            cells: Vec::new(),
            actions: Vec::new(),
            children,
        }
    }

    fn sample() -> Vec<TreeRow> {
        let mut b = row("b", "Beta", Vec::new());
        b.cells = vec![Cell::Badge("3".into())];
        b.actions = vec![RowAction {
            title: "Open".into(),
            command: "file.saveAll".into(),
            args: serde_json::Value::Null,
        }];
        vec![
            row(
                "a",
                "Alpha",
                vec![row("a1", "One", vec![]), row("a2", "Two", vec![])],
            ),
            b,
        ]
    }

    fn page(rows: Vec<TreeRow>, truncated: bool) -> TreePage {
        TreePage {
            rows,
            columns: Vec::new(),
            text: None,
            next: None,
            truncated,
            attribution: "extension acme.views".into(),
        }
    }

    // declarativeTree.test.ts: "shows children only under expanded rows,
    // with levels and positions".
    #[test]
    fn shows_children_only_under_expanded_rows_with_levels_and_positions() {
        let rows = sample();
        let keys = |v: Vec<VisibleRow<'_>>| v.into_iter().map(|r| r.key).collect::<Vec<_>>();
        assert_eq!(keys(visible_rows(&rows, &BTreeSet::new())), ["a", "b"]);
        let open = visible_rows(&rows, &BTreeSet::from(["a".to_owned()]));
        let got: Vec<_> = open
            .iter()
            .map(|r| (r.key.as_str(), r.level, r.pos_in_set, r.set_size))
            .collect();
        assert_eq!(
            got,
            [
                ("a", 1, 1, 2),
                ("a/a1", 2, 1, 2),
                ("a/a2", 2, 2, 2),
                ("b", 1, 2, 2)
            ]
        );
    }

    // declarativeTree.test.ts: "moves, expands and collapses with the
    // keyboard".
    #[test]
    fn moves_expands_and_collapses_with_the_keyboard() {
        let rows = sample();
        let closed = BTreeSet::new();
        let shown = visible_rows(&rows, &closed);
        let f = |k: &str| Some(TreeMove::Focus(k.into()));
        assert_eq!(tree_key(&shown, Some("a"), TreeKey::Down, &closed), f("b"));
        assert_eq!(tree_key(&shown, Some("b"), TreeKey::Down, &closed), f("b"));
        assert_eq!(tree_key(&shown, Some("b"), TreeKey::Home, &closed), f("a"));
        assert_eq!(tree_key(&shown, Some("a"), TreeKey::End, &closed), f("b"));
        assert_eq!(
            tree_key(&shown, Some("a"), TreeKey::Right, &closed),
            Some(TreeMove::Expand("a".into()))
        );
        assert_eq!(
            tree_key(&shown, Some("b"), TreeKey::Enter, &closed),
            Some(TreeMove::Activate("b".into()))
        );
        assert_eq!(tree_key(&shown, Some("a"), TreeKey::Enter, &closed), None);
        let open = BTreeSet::from(["a".to_owned()]);
        let all = visible_rows(&rows, &open);
        assert_eq!(tree_key(&all, Some("a"), TreeKey::Right, &open), f("a/a1"));
        assert_eq!(tree_key(&all, Some("a/a2"), TreeKey::Left, &open), f("a"));
        assert_eq!(
            tree_key(&all, Some("a"), TreeKey::Left, &open),
            Some(TreeMove::Collapse("a".into()))
        );
        assert_eq!(tree_key(&[], None, TreeKey::Down, &open), None);
    }

    // declarativeTree.test.ts: "names rows by label and cell text".
    #[test]
    fn names_rows_by_label_and_cell_text() {
        let rows = sample();
        assert_eq!(accessible_name(&rows[1]), "Beta, 3");
        assert_eq!(truncation_note(&page(rows.clone(), false)), None);
        assert!(truncation_note(&page(rows, true)).is_some_and(|n| n.contains("cut")));
    }

    #[test]
    fn cells_read_as_the_webview_reads_them() {
        assert_eq!(cell_text(&Cell::Number(2.5)), "2.5");
        assert_eq!(cell_text(&Cell::Number(f64::NAN)), "");
        assert_eq!(cell_text(&Cell::Icon("gear".into())), "");
        assert_eq!(cell_text(&Cell::Timestamp(0)), "1970-01-01T00:00:00.000Z");
        assert_eq!(
            cell_text(&Cell::Timestamp(1_765_700_000_123)),
            "2025-12-14T08:13:20.123Z"
        );
        assert_eq!(cell_text(&Cell::Timestamp(-1)), "1969-12-31T23:59:59.999Z");
    }

    #[test]
    fn says_when_data_was_cut() {
        let mut page = TreePage {
            rows: sample(),
            columns: Vec::new(),
            text: None,
            next: Some("2".into()),
            truncated: false,
            attribution: String::new(),
        };
        assert_eq!(truncation_note(&page), None);
        page.truncated = true;
        assert!(truncation_note(&page).is_some_and(|n| n.contains("cut or cleaned")));
    }

    #[test]
    fn forms_and_markdown_are_not_drawn() {
        for k in [
            ViewModelKind::Tree,
            ViewModelKind::Table,
            ViewModelKind::List,
            ViewModelKind::Text,
        ] {
            assert!(drawable(k));
        }
        for k in [ViewModelKind::Form, ViewModelKind::Markdown] {
            assert!(!drawable(k));
        }
    }
}
