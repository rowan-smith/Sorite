//! The TODO Explorer tool window (P4E-035): the core's markers
//! ([`ide_core::markers::Markers`]) filtered, grouped and laid out as rows.
//! The rows are made again only when the list or a choice changed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use ide_core::Ide;
use ide_core::markers::{Marker, Markers, MarkersState};

use super::resources::Resources;
use super::search::shown_path;

/// The view's id in the shell's layout.
pub use ide_core::markers::VIEW as MARKERS_VIEW;

/// What the rows are grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupBy {
    #[default]
    File,
    Project,
    Word,
}

impl GroupBy {
    pub const ALL: [GroupBy; 3] = [GroupBy::File, GroupBy::Project, GroupBy::Word];

    pub fn label(self) -> &'static str {
        match self {
            GroupBy::File => "By File",
            GroupBy::Project => "By Project",
            GroupBy::Word => "By Word",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub label: String,
    /// Positions in the core's list.
    pub items: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Row {
    Group { group: usize, expanded: bool },
    Item { group: usize, item: usize },
}

/// The rows to draw.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MarkersView {
    pub groups: Vec<Group>,
    pub rows: Vec<Row>,
    /// Markers the filter lets through, and their files.
    pub shown: usize,
    pub files: usize,
}

/// What stays selected while the list is read again.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Selected {
    Group(String),
    Item(PathBuf, usize, String),
}

/// Where a marker belongs, in words: its file and its project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub file: String,
    pub project: String,
}

/// The list, the projects, the filter, the grouping and the choice.
type Made = ((u64, u64), String, GroupBy, bool);

#[derive(Debug, Default)]
pub struct MarkersModel {
    pub filter: String,
    pub by: GroupBy,
    /// Leave out words that were found by their letters alone.
    pub comments_only: bool,
    folded: HashSet<String>,
    selected: Option<Selected>,
    /// What `view` and `places` were made from.
    made: Option<Made>,
    view: MarkersView,
    /// By the marker's position in the list.
    places: Vec<Place>,
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

impl MarkersModel {
    /// The rows of the list as it stands.
    pub fn view(&mut self, ide: &Ide) -> &MarkersView {
        let projects = ide.project_model().generation;
        let mut resources = Resources::default();
        resources.set_roots(Resources::local_roots(ide));
        self.view_of(ide.markers(), projects, &mut |path| {
            place(&mut resources, ide, path)
        })
    }

    fn view_of(
        &mut self,
        list: &Markers,
        projects: u64,
        place: &mut dyn FnMut(&Path) -> Place,
    ) -> &MarkersView {
        let made = (
            (list.generation, projects),
            self.filter.trim().to_lowercase(),
            self.by,
            self.comments_only,
        );
        if self.made.as_ref() != Some(&made) {
            if self.made.as_ref().is_none_or(|m| m.0 != made.0) {
                self.places.clear();
                for (i, m) in list.markers.iter().enumerate() {
                    let same = i > 0 && list.markers[i - 1].path == m.path;
                    let here = if same {
                        self.places[i - 1].clone()
                    } else {
                        place(&m.path)
                    };
                    self.places.push(here);
                }
            }
            self.group(&list.markers, &made.1);
            self.made = Some(made);
        }
        &self.view
    }

    fn group(&mut self, markers: &[Marker], filter: &str) {
        let mut groups: Vec<Group> = Vec::new();
        let mut files = HashSet::new();
        let mut shown = 0;
        for (i, m) in markers.iter().enumerate() {
            let at = &self.places[i];
            if (self.comments_only && !m.sure) || !matches(m, at, filter) {
                continue;
            }
            shown += 1;
            files.insert(&m.path);
            let label = match self.by {
                GroupBy::File => &at.file,
                GroupBy::Project => &at.project,
                GroupBy::Word => &m.word,
            };
            // A file's markers stand together.
            match groups.iter_mut().rev().find(|g| g.label == *label) {
                Some(g) => g.items.push(i),
                None => groups.push(Group {
                    label: label.clone(),
                    items: vec![i],
                }),
            }
        }
        match self.by {
            GroupBy::Word => {
                groups.sort_by_key(|g| (markers[g.items[0]].urgency, g.label.clone()));
            }
            _ => groups.sort_by(|a, b| a.label.cmp(&b.label)),
        }
        self.view = MarkersView {
            rows: Vec::new(),
            files: files.len(),
            groups,
            shown,
        };
        self.lay();
    }

    fn lay(&mut self) {
        let mut rows = Vec::with_capacity(self.view.shown + self.view.groups.len());
        for (group, g) in self.view.groups.iter().enumerate() {
            let expanded = !self.folded.contains(&g.label);
            rows.push(Row::Group { group, expanded });
            if expanded {
                rows.extend(g.items.iter().map(|&item| Row::Item { group, item }));
            }
        }
        self.view.rows = rows;
    }

    /// The rows as they were last made.
    pub fn rows(&self) -> &MarkersView {
        &self.view
    }

    pub fn place(&self, item: usize) -> Option<&Place> {
        self.places.get(item)
    }

    /// How much was found, or what is going on.
    pub fn status(&self, list: &Markers) -> String {
        match &list.state {
            MarkersState::Idle | MarkersState::Running => "Reading the folder…".into(),
            MarkersState::Failed(why) => why.clone(),
            MarkersState::Done => {
                let v = &self.view;
                let total = list.markers.len();
                let mut text =
                    format!("{} in {}", count(v.shown, "marker"), count(v.files, "file"));
                if v.shown != total {
                    text.push_str(&format!(" of {total}"));
                }
                text
            }
        }
    }

    /// What the list is missing.
    pub fn notes(list: &Markers) -> Vec<String> {
        let mut notes = Vec::new();
        if let Some(why) = &list.truncated {
            notes.push(format!("The list is not complete: {why}."));
        }
        if list.files_skipped > 0 {
            notes.push(format!(
                "{} could not be read to the end.",
                count(list.files_skipped, "file")
            ));
        }
        notes
    }

    fn selected_of(&self, row: Row, markers: &[Marker]) -> Option<Selected> {
        Some(match row {
            Row::Group { group, .. } => Selected::Group(self.view.groups.get(group)?.label.clone()),
            Row::Item { item, .. } => {
                let m = markers.get(item)?;
                Selected::Item(m.path.clone(), m.line, m.word.clone())
            }
        })
    }

    pub fn selected_index(&self, markers: &[Marker]) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.view.rows.iter().position(|r| match (selected, r) {
            (Selected::Group(label), Row::Group { group, .. }) => {
                self.view.groups[*group].label == *label
            }
            (Selected::Item(path, line, word), Row::Item { item, .. }) => {
                let m = &markers[*item];
                m.line == *line && m.path == *path && m.word == *word
            }
            _ => false,
        })
    }

    pub fn select(&mut self, row: Row, markers: &[Marker]) {
        self.selected = self.selected_of(row, markers);
    }

    /// Move the selection by `delta` rows; from nothing, to the first.
    pub fn move_selection(&mut self, delta: isize, markers: &[Marker]) {
        let Some(last) = self.view.rows.len().checked_sub(1) else {
            return;
        };
        let at = self
            .selected_index(markers)
            .map_or(0, |i| i.saturating_add_signed(delta).min(last));
        self.select(self.view.rows[at], markers);
    }

    /// Left folds the selected group, or goes from a marker to its group;
    /// Right unfolds it.
    pub fn expand_selected(&mut self, expand: bool, markers: &[Marker]) {
        let row = self.selected_index(markers).map(|i| self.view.rows[i]);
        match row {
            Some(Row::Group { group, expanded }) if expanded != expand => self.toggle(group),
            Some(Row::Item { group, .. }) if !expand => {
                self.selected = Some(Selected::Group(self.view.groups[group].label.clone()));
            }
            _ => {}
        }
    }

    pub fn toggle(&mut self, group: usize) {
        let Some(g) = self.view.groups.get(group) else {
            return;
        };
        if !self.folded.remove(&g.label) {
            self.folded.insert(g.label.clone());
        }
        self.lay();
    }

    /// Nothing of a list that went stays.
    pub fn forget(&mut self) {
        let Self {
            filter,
            by,
            comments_only,
            ..
        } = std::mem::take(self);
        *self = Self {
            filter,
            by,
            comments_only,
            ..Self::default()
        };
    }
}

/// Every word of the filter stands in what the row shows.
fn matches(m: &Marker, at: &Place, filter: &str) -> bool {
    filter.split_whitespace().all(|f| {
        let has = |s: &str| s.to_lowercase().contains(f);
        has(&m.word)
            || has(&m.text)
            || m.owner.as_deref().is_some_and(has)
            || has(&at.file)
            || has(&at.project)
    })
}

/// A file as the Search window shows it, and the project that holds it, or
/// else its folder.
fn place(resources: &mut Resources, ide: &Ide, path: &Path) -> Place {
    let root = ide.owner_root(path);
    let folder = root.map_or("Other files", |r| r.label());
    let project = ide
        .project_context_for(path)
        .filter(|p| root.is_some_and(|r| r.root() != p.root))
        .map(|p| shown_path(resources, ide, &p.root))
        .filter(|label| !label.is_empty());
    Place {
        file: shown_path(resources, ide, path),
        project: project.unwrap_or_else(|| folder.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use ide_core::contracts::decorations::Urgency;

    use super::*;

    fn at(path: &str, line: usize, word: &str, text: &str, sure: bool) -> Marker {
        let mut m = Marker::default();
        m.path = path.into();
        m.line = line;
        m.word = word.into();
        m.text = text.into();
        m.sure = sure;
        m.urgency = if word == "FIXME" {
            Urgency::High
        } else {
            Urgency::Normal
        };
        m
    }

    fn list() -> Markers {
        Markers {
            state: MarkersState::Done,
            markers: vec![
                at("a/x.rs", 1, "TODO", "round up", true),
                at("a/x.rs", 7, "FIXME", "no tax", true),
                at("b/notes.txt", 0, "TODO", "buy milk", false),
            ],
            generation: 1,
            ..Markers::default()
        }
    }

    fn rows(m: &mut MarkersModel, list: &Markers) -> Vec<String> {
        let view = m.view_of(list, 0, &mut |p| {
            let file = p.to_string_lossy().into_owned();
            let project = file[..1].to_owned();
            Place { file, project }
        });
        let words = |r: &Row| match r {
            Row::Group { group, expanded } => {
                let sign = if *expanded { "-" } else { "+" };
                format!("{sign}{}", view.groups[*group].label)
            }
            Row::Item { item, .. } => list.markers[*item].text.clone(),
        };
        view.rows.iter().map(words).collect()
    }

    #[test]
    fn rows_are_grouped_and_filtered() {
        let (mut m, list) = (MarkersModel::default(), list());
        let by_file = ["-a/x.rs", "round up", "no tax", "-b/notes.txt", "buy milk"];
        assert_eq!(rows(&mut m, &list), by_file);
        assert_eq!(m.status(&list), "3 markers in 2 files");
        m.by = GroupBy::Word;
        let by_word = ["-FIXME", "no tax", "-TODO", "round up", "buy milk"];
        assert_eq!(rows(&mut m, &list), by_word);
        m.by = GroupBy::Project;
        m.comments_only = true;
        assert_eq!(rows(&mut m, &list), ["-a", "round up", "no tax"]);
        m.comments_only = false;
        m.filter = "Todo  X.rs".into();
        assert_eq!(rows(&mut m, &list), ["-a", "round up"]);
        assert_eq!(m.status(&list), "1 marker in 1 file of 3");
    }

    #[test]
    fn folds_and_the_selection_outlive_a_reading() {
        let (mut m, mut list) = (MarkersModel::default(), list());
        rows(&mut m, &list);
        m.move_selection(1, &list.markers);
        assert_eq!(m.selected_index(&list.markers), Some(0));
        m.move_selection(2, &list.markers);
        assert_eq!(m.selected_index(&list.markers), Some(2));
        list.markers.remove(0);
        list.generation += 1;
        rows(&mut m, &list);
        assert_eq!(m.selected_index(&list.markers), Some(1), "the same marker");
        m.expand_selected(false, &list.markers);
        m.expand_selected(false, &list.markers);
        list.generation += 1;
        assert_eq!(rows(&mut m, &list), ["+a/x.rs", "-b/notes.txt", "buy milk"]);
        m.expand_selected(true, &list.markers);
        assert_eq!(rows(&mut m, &list).len(), 4);
    }
}
