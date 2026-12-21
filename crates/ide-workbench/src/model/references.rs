//! The References tool window (NF-019, converted from the egui list):
//! the core's reference list grouped by file, with folding, a keyboard
//! selection and the entry to open. The core owns the list
//! (`Ide::locations`) and the jump (`Ide::open_location`); this keeps the
//! selection and the folded files, and words the rows (`Locations.tsx`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ide_core::semantics::{LocationList, ResultClass};

/// The references of one file and class, in the core's order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub path: PathBuf,
    /// The project the file belongs to, when the list spans several.
    pub project: Option<String>,
    /// Exact, approximate or textual: kept apart so a guess never sits
    /// among exact results.
    pub class: ResultClass,
    /// The cross-language relation of its results (P4-015), shown as a
    /// separate group after the language server's results.
    pub relation: Option<String>,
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
    /// Distinct projects among the results.
    pub projects: usize,
    pub groups: Vec<Group>,
    pub rows: Vec<Row>,
    /// Answers still coming.
    pub searching: usize,
    /// Lines on what the list is missing or does not follow (projects not
    /// searched, selections a server does not apply).
    pub notes: Vec<String>,
}

impl ReferencesView {
    /// "3 references in 2 files", with the projects when there are
    /// several and the answers still coming.
    pub fn summary(&self) -> String {
        let n = self.count;
        let mut files: Vec<&Path> = self.groups.iter().map(|g| g.path.as_path()).collect();
        files.sort();
        files.dedup();
        let f = files.len();
        let mut text = format!(
            "{n} reference{} in {f} file{}",
            if n == 1 { "" } else { "s" },
            if f == 1 { "" } else { "s" }
        );
        if self.projects > 1 {
            text.push_str(&format!(" and {} projects", self.projects));
        }
        if self.searching > 0 {
            text.push_str(&format!(
                ", searching {} more project{}",
                self.searching,
                if self.searching == 1 { "" } else { "s" }
            ));
        }
        text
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
    /// The list the state belongs to (its query, or title and length for
    /// a list that comes whole): a new list starts again, a list that is
    /// still streaming keeps the folds and the selection.
    list: Option<(u64, String, usize)>,
}

impl References {
    /// The view of `list`; `shown` words a path.
    pub fn view(
        &mut self,
        list: &LocationList,
        mut shown: impl FnMut(&Path) -> String,
    ) -> ReferencesView {
        let key = if list.query != 0 {
            (list.query, String::new(), 0)
        } else {
            (0, list.title.clone(), list.items.len())
        };
        if self.list.as_ref() != Some(&key) {
            self.list = Some(key);
            self.collapsed.clear();
            self.selected = None;
        }
        let mut groups: Vec<Group> = Vec::new();
        for (i, item) in list.items.iter().enumerate() {
            match groups.iter_mut().find(|g| {
                g.path == item.path && g.class == item.class && g.relation == item.relation
            }) {
                Some(g) => g.items.push(i),
                None => groups.push(Group {
                    path: item.path.clone(),
                    project: item.project.clone(),
                    class: item.class,
                    relation: item.relation.clone(),
                    shown: shown(&item.path),
                    items: vec![i],
                }),
            }
        }
        // Exact results first, cross-language ones last; the core's order
        // within each.
        groups.sort_by_key(|g| (g.relation.is_some(), g.class));
        let mut projects: Vec<&Option<String>> = list.items.iter().map(|i| &i.project).collect();
        projects.sort();
        projects.dedup();
        let projects = projects.len();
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
            projects,
            groups,
            rows,
            searching: list.searching,
            notes: list.partial.iter().chain(&list.context).cloned().collect(),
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
        Row::File { group, .. } => {
            let g = &view.groups[group];
            (0, g.shown.clone(), g.class as usize)
        }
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
            ..Default::default()
        };
        LocationList {
            title: "References to total".into(),
            references: true,
            items: vec![at("/w/a.rs", 1), at("/w/b.rs", 7), at("/w/a.rs", 9)],
            ..Default::default()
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

    #[test]
    fn cross_language_results_are_their_own_group_after_the_rest() {
        let mut l = list();
        l.items[0].relation = Some("generated from (contract binding: flatc)".into());
        let mut r = References::default();
        let v = r.view(&l, shown);
        // a.rs has a same-language result and a cross-language one: two
        // groups, the cross-language one last.
        assert_eq!(v.groups.len(), 3);
        assert_eq!(v.groups[2].items, vec![0]);
        assert!(v.groups[2].relation.is_some());
        assert!(v.groups[..2].iter().all(|g| g.relation.is_none()));
    }

    #[test]
    fn several_projects_and_classes_are_told_apart() {
        let mut l = list();
        l.items[1].project = Some("app".into());
        l.items[0].project = Some("core".into());
        l.items[2].project = Some("core".into());
        l.items[2].class = ResultClass::Textual;
        l.searching = 1;
        l.partial = vec!["tools: not searched".into()];
        let mut r = References::default();
        let v = r.view(&l, shown);
        assert_eq!(
            v.summary(),
            "3 references in 2 files and 2 projects, searching 1 more project"
        );
        // The textual match in a.rs is its own group, after the exact ones.
        assert_eq!(v.groups.len(), 3);
        assert_eq!(v.groups[2].class, ResultClass::Textual);
        assert_eq!(v.groups[2].items, vec![2]);
        assert_eq!(v.groups[0].project.as_deref(), Some("core"));
        assert_ne!(
            row_key(v.rows[0], &v),
            row_key(v.rows[v.rows.len() - 2], &v)
        );
        assert_eq!(v.notes, vec!["tools: not searched".to_owned()]);
    }

    #[test]
    fn a_streaming_list_keeps_folds_and_selection() {
        let mut l = list();
        l.query = 7;
        l.searching = 1;
        let mut r = References::default();
        let v = r.view(&l, shown);
        r.toggle_file(Path::new("/w/b.rs"));
        r.select(v.rows[1], &v);
        l.items.push(LocationItem {
            path: PathBuf::from("/w/c.rs"),
            ..Default::default()
        });
        l.title = "4 references".into();
        l.searching = 0;
        let v = r.view(&l, shown);
        assert_eq!(r.selected_row(&v), Some(Row::Item { group: 0, item: 0 }));
        assert!(v.rows.contains(&Row::File {
            group: 1,
            expanded: false
        }));
    }
}
