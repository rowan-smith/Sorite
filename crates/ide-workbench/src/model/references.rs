//! The References tool window (NF-019, converted from the egui list):
//! the core's reference list grouped by file, with folding, a keyboard
//! selection and the entry to open. The core owns the list
//! (`Ide::locations`) and the jump (`Ide::open_location`); this keeps the
//! selection and the folded files, and words the rows (`Locations.tsx`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ide_core::semantics::LocationList;

/// The references of one file, in the core's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub path: PathBuf,
    /// The path as shown (relative to its workspace folder).
    pub shown: String,
    /// Indexes into the list's items.
    pub items: Vec<usize>,
}

/// One shown row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    File { group: usize, expanded: bool },
    Item { group: usize, item: usize },
}

/// What the window shows of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferencesView {
    pub title: String,
    pub count: usize,
    pub groups: Vec<Group>,
    pub rows: Vec<Row>,
}

impl ReferencesView {
    /// "3 references in 2 files".
    pub fn summary(&self) -> String {
        let n = self.count;
        let f = self.groups.len();
        format!(
            "{n} reference{} in {f} file{}",
            if n == 1 { "" } else { "s" },
            if f == 1 { "" } else { "s" }
        )
    }
}

/// The selected row, kept across frames by what it stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Selected {
    File(PathBuf),
    Item(usize),
}

/// What the window keeps.
#[derive(Debug, Default)]
pub struct References {
    collapsed: HashSet<PathBuf>,
    selected: Option<Selected>,
    /// The list the state belongs to (title and length): a new list
    /// starts again.
    list: Option<(String, usize)>,
}

impl References {
    /// The view of `list`; `shown` words a path.
    pub fn view(
        &mut self,
        list: &LocationList,
        mut shown: impl FnMut(&Path) -> String,
    ) -> ReferencesView {
        let key = (list.title.clone(), list.items.len());
        if self.list.as_ref() != Some(&key) {
            self.list = Some(key);
            self.collapsed.clear();
            self.selected = None;
        }
        let mut groups: Vec<Group> = Vec::new();
        for (i, item) in list.items.iter().enumerate() {
            match groups.iter_mut().find(|g| g.path == item.path) {
                Some(g) => g.items.push(i),
                None => groups.push(Group {
                    path: item.path.clone(),
                    shown: shown(&item.path),
                    items: vec![i],
                }),
            }
        }
        let mut rows = Vec::with_capacity(list.items.len() + groups.len());
        for (gi, g) in groups.iter().enumerate() {
            let expanded = !self.collapsed.contains(&g.path);
            rows.push(Row::File {
                group: gi,
                expanded,
            });
            if expanded {
                rows.extend(g.items.iter().map(|&item| Row::Item { group: gi, item }));
            }
        }
        ReferencesView {
            title: list.title.clone(),
            count: list.items.len(),
            groups,
            rows,
        }
    }

    fn selected_of(row: Row, view: &ReferencesView) -> Selected {
        match row {
            Row::File { group, .. } => Selected::File(view.groups[group].path.clone()),
            Row::Item { item, .. } => Selected::Item(item),
        }
    }

    /// The selected row's position in `view.rows`.
    pub fn selected_index(&self, view: &ReferencesView) -> Option<usize> {
        let s = self.selected.as_ref()?;
        view.rows
            .iter()
            .position(|&r| Self::selected_of(r, view) == *s)
    }

    pub fn selected_row(&self, view: &ReferencesView) -> Option<Row> {
        self.selected_index(view).map(|i| view.rows[i])
    }

    pub fn is_selected(&self, row: Row, view: &ReferencesView) -> bool {
        self.selected.as_ref() == Some(&Self::selected_of(row, view))
    }

    pub fn select(&mut self, row: Row, view: &ReferencesView) {
        self.selected = Some(Self::selected_of(row, view));
    }

    /// Move the selection by `delta` rows (clamped); from nothing, start
    /// at the first row.
    pub fn move_selection(&mut self, delta: isize, view: &ReferencesView) {
        if view.rows.is_empty() {
            return;
        }
        let at = match self.selected_index(view) {
            Some(i) => (i as isize + delta).clamp(0, view.rows.len() as isize - 1) as usize,
            None => 0,
        };
        self.select(view.rows[at], view);
    }

    /// Left folds the selected file (or goes from an entry to its file);
    /// Right unfolds it.
    pub fn expand_selected(&mut self, expand: bool, view: &ReferencesView) {
        match self.selected_row(view) {
            Some(Row::File { group, .. }) => {
                let path = view.groups[group].path.clone();
                if expand {
                    self.collapsed.remove(&path);
                } else {
                    self.collapsed.insert(path);
                }
            }
            Some(Row::Item { group, .. }) if !expand => {
                self.selected = Some(Selected::File(view.groups[group].path.clone()));
            }
            _ => {}
        }
    }

    pub fn toggle_file(&mut self, path: &Path) {
        if !self.collapsed.remove(path) {
            self.collapsed.insert(path.to_path_buf());
        }
    }

    /// The entry to open for `row` (selecting it); a file row opens its
    /// first entry.
    pub fn activate(&mut self, row: Row, view: &ReferencesView) -> Option<usize> {
        self.select(row, view);
        match row {
            Row::Item { item, .. } => Some(item),
            Row::File { group, .. } => view.groups[group].items.first().copied(),
        }
    }
}

/// A stable key for a row (its accessibility and focus id).
pub fn row_key(row: Row, view: &ReferencesView) -> (u8, String, usize) {
    match row {
        Row::File { group, .. } => (0, view.groups[group].shown.clone(), 0),
        Row::Item { group, item } => (1, view.groups[group].shown.clone(), item),
    }
}

#[cfg(test)]
mod tests {
    use ide_core::semantics::LocationItem;
    use ide_core::text::Utf16Position;

    use super::*;

    fn list() -> LocationList {
        let at = |p: &str, line| LocationItem {
            path: PathBuf::from(p),
            position: Utf16Position { line, character: 4 },
            preview: Some(format!("line {line}")),
        };
        LocationList {
            title: "References to total".into(),
            references: true,
            items: vec![at("/w/a.rs", 1), at("/w/b.rs", 7), at("/w/a.rs", 9)],
        }
    }

    fn shown(p: &Path) -> String {
        p.strip_prefix("/w").unwrap().to_string_lossy().into_owned()
    }

    #[test]
    fn groups_by_file_in_first_seen_order() {
        let mut r = References::default();
        let v = r.view(&list(), shown);
        assert_eq!(v.summary(), "3 references in 2 files");
        assert_eq!(v.groups[0].shown, "a.rs");
        assert_eq!(v.groups[0].items, vec![0, 2]);
        assert_eq!(v.groups[1].items, vec![1]);
        assert_eq!(v.rows.len(), 5);
        assert_eq!(v.rows[1], Row::Item { group: 0, item: 0 });
        assert_eq!(v.rows[2], Row::Item { group: 0, item: 2 });
    }

    #[test]
    fn keys_move_fold_and_open() {
        let mut r = References::default();
        let v = r.view(&list(), shown);
        r.move_selection(1, &v);
        assert_eq!(r.selected_row(&v), Some(v.rows[0]));
        r.move_selection(1, &v);
        assert_eq!(r.activate(r.selected_row(&v).unwrap(), &v), Some(0));
        // Left from an entry goes to its file, again folds it.
        r.expand_selected(false, &v);
        assert_eq!(r.selected_index(&v), Some(0));
        r.expand_selected(false, &v);
        let v = r.view(&list(), shown);
        assert_eq!(v.rows.len(), 3);
        assert_eq!(
            v.rows[0],
            Row::File {
                group: 0,
                expanded: false
            }
        );
        // A file row opens its first entry.
        assert_eq!(r.activate(v.rows[0], &v), Some(0));
        r.move_selection(10, &v);
        assert_eq!(r.selected_index(&v), Some(2));
        r.expand_selected(true, &v);
        r.toggle_file(Path::new("/w/a.rs"));
        let v = r.view(&list(), shown);
        assert_eq!(v.rows.len(), 5);
    }

    #[test]
    fn a_new_list_starts_again() {
        let mut r = References::default();
        let v = r.view(&list(), shown);
        r.toggle_file(Path::new("/w/a.rs"));
        r.move_selection(1, &v);
        let mut other = list();
        other.title = "References to cheapest".into();
        let v = r.view(&other, shown);
        assert_eq!(v.rows.len(), 5);
        assert_eq!(r.selected_index(&v), None);
    }
}
