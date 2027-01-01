//! The Bookmarks tool window (P4E-036): the core's bookmarks filtered,
//! grouped and laid out as rows, and the words of the chosen one while they
//! are written.

use std::collections::{BTreeMap, HashSet};

use ide_core::Ide;
use ide_core::bookmarks::{Bookmark, BookmarkId, Standing, Words};

use super::resources::Resources;
use super::search::shown_path;

/// What the rows are grouped by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupBy {
    #[default]
    Group,
    File,
}

impl GroupBy {
    pub const ALL: [GroupBy; 2] = [GroupBy::Group, GroupBy::File];

    pub fn label(self) -> &'static str {
        match self {
            GroupBy::Group => "By Group",
            GroupBy::File => "By File",
        }
    }
}

/// The label of the bookmarks without a group.
pub const NO_GROUP: &str = "No Group";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub id: BookmarkId,
    pub words: Words,
    /// What the line says.
    pub text: String,
    /// `src/app.rs:12`.
    pub place: String,
    pub standing: Standing,
}

impl Item {
    /// What the row shows first: the name, or else the line.
    pub fn title(&self) -> &str {
        match (self.words.name.as_str(), self.text.trim()) {
            ("", "") => "(empty line)",
            ("", text) => text,
            (name, _) => name,
        }
    }

    /// The row in words.
    pub fn says(&self) -> String {
        let mut said = self.title().to_owned();
        if let Some(n) = self.words.number {
            said = format!("{n}, {said}");
        }
        said = format!("{said}, {}", self.place);
        if self.standing == Standing::Lost {
            said.push_str(", line not found");
        }
        said
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    Group {
        label: String,
        count: usize,
        expanded: bool,
    },
    Item(Item),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selected {
    Group(String),
    Item(BookmarkId),
}

#[derive(Debug, Default)]
pub struct BookmarksModel {
    pub filter: String,
    pub by: GroupBy,
    folded: HashSet<String>,
    pub selected: Option<Selected>,
    /// The words of the selected bookmark as they are being written.
    pub draft: Option<(BookmarkId, Words)>,
    /// The name field takes the keyboard with the next frame.
    pub focus_name: bool,
    rows: Vec<Row>,
    shown: usize,
    made: Option<(u64, String, GroupBy, HashSet<String>)>,
}

/// Every word of the filter stands in what the row shows or its note.
fn matches(b: &Bookmark, place: &str, filter: &str) -> bool {
    filter.split_whitespace().all(|f| {
        let has = |s: &str| s.to_lowercase().contains(f);
        let w = &b.words;
        has(&w.name) || has(&w.group) || has(&w.note) || has(&b.text) || has(place)
    })
}

impl BookmarksModel {
    /// Make the rows anew when the bookmarks or a choice changed.
    pub fn view(&mut self, ide: &Ide) {
        let made = (
            ide.bookmarks_generation(),
            self.filter.trim().to_lowercase(),
            self.by,
            self.folded.clone(),
        );
        if self.made.as_ref() == Some(&made) {
            return;
        }
        let mut resources = Resources::default();
        resources.set_roots(Resources::local_roots(ide));
        let mut groups: BTreeMap<(bool, String), Vec<Item>> = BTreeMap::new();
        self.shown = 0;
        for b in ide.bookmarks() {
            let file = shown_path(&mut resources, ide, &b.path);
            if !matches(b, &file, &made.1) {
                continue;
            }
            self.shown += 1;
            let item = Item {
                id: b.id,
                words: b.words.clone(),
                text: b.text.clone(),
                place: format!("{file}:{}", b.line + 1),
                standing: b.standing,
            };
            // Without a group: last.
            let key = match self.by {
                GroupBy::File => (false, file),
                GroupBy::Group if b.words.group.is_empty() => (true, NO_GROUP.into()),
                GroupBy::Group => (false, b.words.group.clone()),
            };
            groups.entry(key).or_default().push(item);
        }
        self.rows.clear();
        for ((_, label), items) in groups {
            let expanded = !self.folded.contains(&label);
            self.rows.push(Row::Group {
                label,
                count: items.len(),
                expanded,
            });
            if expanded {
                self.rows.extend(items.into_iter().map(Row::Item));
            }
        }
        self.made = Some(made);
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// How many there are, and how many of them are shown.
    pub fn status(&self, all: usize) -> String {
        let count = |n: usize| format!("{n} bookmark{}", if n == 1 { "" } else { "s" });
        match all {
            0 => "No bookmarks yet. Put the caret on a line and run Toggle Bookmark.".into(),
            all if all != self.shown => format!("{} of {}", self.shown, count(all)),
            all => count(all),
        }
    }

    pub fn key(row: &Row) -> Selected {
        match row {
            Row::Group { label, .. } => Selected::Group(label.clone()),
            Row::Item(item) => Selected::Item(item.id),
        }
    }

    pub fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|r| Self::key(r) == *selected)
    }

    pub fn select(&mut self, index: usize) {
        if let Some(row) = self.rows.get(index) {
            self.selected = Some(Self::key(row));
        }
    }

    /// Move the selection by `delta` rows; from nothing, to the first.
    pub fn move_selection(&mut self, delta: isize) {
        if let Some(last) = self.rows.len().checked_sub(1) {
            let at = self.selected_index();
            self.select(at.map_or(0, |i| i.saturating_add_signed(delta).min(last)));
        }
    }

    /// Left folds the selected group, or goes from a bookmark to its group;
    /// Right unfolds it.
    pub fn expand_selected(&mut self, expand: bool) {
        let Some(at) = self.selected_index() else {
            return;
        };
        match &self.rows[at] {
            Row::Group {
                label, expanded, ..
            } if *expanded != expand => {
                let label = label.clone();
                self.toggle(&label);
            }
            Row::Item(_) if !expand => {
                let above = self.rows[..at].iter();
                let group = above.rev().find(|r| matches!(r, Row::Group { .. }));
                self.selected = group.map(Self::key);
            }
            _ => {}
        }
    }

    pub fn toggle(&mut self, label: &str) {
        if !self.folded.remove(label) {
            self.folded.insert(label.to_owned());
        }
    }

    /// The group whose bookmarks an export takes: the selected one.
    pub fn group_to_export(&self) -> Option<&str> {
        match (&self.selected, self.by) {
            (Some(Selected::Group(label)), GroupBy::Group) if label != NO_GROUP => Some(label),
            _ => None,
        }
    }

    /// Show a bookmark so that its name can be written.
    pub fn name(&mut self, ide: &Ide, id: BookmarkId) {
        self.filter.clear();
        self.selected = Some(Selected::Item(id));
        self.focus_name = true;
        // Its group may be folded, whatever the rows are grouped by.
        self.folded.clear();
        if ide.bookmark(id).is_none() {
            self.selected = None;
        }
    }

    /// The words to write in for the selected bookmark. What was written
    /// for another one is kept first.
    pub fn follow_selected(&mut self, ide: &mut Ide) {
        let now = match self.selected {
            Some(Selected::Item(id)) => Some(id),
            _ => None,
        };
        if self.draft.as_ref().map(|d| d.0) == now {
            if now.is_some_and(|id| ide.bookmark(id).is_none()) {
                (self.draft, self.selected) = (None, None);
            }
            return;
        }
        self.keep(ide);
        self.draft = now.and_then(|id| Some((id, ide.bookmark(id)?.words.clone())));
    }

    /// Keep what was written.
    pub fn keep(&mut self, ide: &mut Ide) {
        if let Some((id, words)) = &self.draft {
            ide.describe_bookmark(*id, words.clone());
        }
    }
}
