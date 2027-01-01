//! The Scratchpads tool window (P4E-044): the core's scratches filtered,
//! grouped by where they are and laid out as rows.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ide_core::Ide;
use ide_core::scratchpads::{Place, Scratch};

/// Characters shown of what a scratch says.
const MAX_PREVIEW: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub pinned: bool,
    pub deleted: bool,
    /// Its first line that says something; with a filter, the one found.
    pub preview: String,
    /// `3 days ago`.
    pub when: String,
}

impl Item {
    /// The row in words.
    pub fn says(&self) -> String {
        let pinned = if self.pinned { ", pinned" } else { "" };
        format!("{}{pinned}, {}", self.name, self.when)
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
    Item(PathBuf),
}

/// What the rows were made from: the scratches' generation, the filter, the
/// turned groups, the open folder and the minute.
type Made = (u64, String, HashSet<String>, Option<PathBuf>, u64);

#[derive(Debug, Default)]
pub struct ScratchpadsModel {
    pub filter: String,
    /// Groups that are not as they are at first.
    turned: HashSet<String>,
    pub selected: Option<Selected>,
    rows: Vec<Row>,
    shown: usize,
    made: Option<Made>,
}

/// In the order of the groups: those of the open folder first.
fn group(place: &Place, root: Option<&Path>) -> (u8, String) {
    match place {
        Place::Folder(f) if Some(f.as_path()) == root => (0, "This Folder".into()),
        Place::Everywhere => (1, "Every Folder".into()),
        Place::Folder(f) => (2, f.display().to_string()),
        Place::Deleted(_) => (3, "Deleted".into()),
    }
}

fn ago(at: SystemTime, now: SystemTime) -> String {
    let minutes = now.duration_since(at).unwrap_or_default().as_secs() / 60;
    let said = |n: u64, what: &str| {
        let s = if n == 1 { "" } else { "s" };
        format!("{n} {what}{s} ago")
    };
    match minutes {
        0 => "just now".into(),
        1..60 => said(minutes, "minute"),
        60..1440 => said(minutes / 60, "hour"),
        _ => said(minutes / 1440, "day"),
    }
}

/// The line to show, if every word of the filter is in the name or text.
fn preview(s: &Scratch, filter: &str) -> Option<String> {
    let words: Vec<&str> = filter.split_whitespace().collect();
    let name = s.name.to_lowercase();
    if !words.is_empty() {
        let text = s.text.to_lowercase();
        if !words.iter().all(|w| name.contains(w) || text.contains(w)) {
            return None;
        }
    }
    let lines = || s.text.lines().map(str::trim).filter(|l| !l.is_empty());
    let found = lines().find(|l| {
        let l = l.to_lowercase();
        words.iter().any(|w| l.contains(w))
    });
    let line = found.or_else(|| lines().next()).unwrap_or_default();
    Some(line.chars().take(MAX_PREVIEW).collect())
}

impl ScratchpadsModel {
    /// Make the rows anew when the scratches or a choice changed, and once
    /// a minute for the times.
    pub fn view(&mut self, ide: &Ide, now: SystemTime) {
        let root = ide.roots().first().map(|r| r.root().to_path_buf());
        let minute = now.duration_since(SystemTime::UNIX_EPOCH);
        let made = (
            ide.scratches_generation(),
            self.filter.trim().to_lowercase(),
            self.turned.clone(),
            root,
            minute.unwrap_or_default().as_secs() / 60,
        );
        if self.made.as_ref() == Some(&made) {
            return;
        }
        let mut groups: BTreeMap<(u8, String), Vec<(&Scratch, String)>> = BTreeMap::new();
        for s in ide.scratches() {
            if let Some(line) = preview(s, &made.1) {
                let key = group(&s.place, made.3.as_deref());
                groups.entry(key).or_default().push((s, line));
            }
        }
        self.rows.clear();
        self.shown = groups.values().map(Vec::len).sum();
        for ((order, label), mut all) in groups {
            // Other folders and the deleted ones are folded at first; what
            // a filter finds is always seen.
            let expanded = !made.1.is_empty() || (order < 2) != self.turned.contains(&label);
            self.rows.push(Row::Group {
                label,
                count: all.len(),
                expanded,
            });
            if !expanded {
                continue;
            }
            all.sort_by_key(|(s, _)| (Reverse(s.pinned), Reverse(s.changed), s.name.clone()));
            self.rows.extend(all.into_iter().map(|(s, preview)| {
                let deleted = match s.place {
                    Place::Deleted(at) => Some(at),
                    _ => None,
                };
                let when = match deleted {
                    Some(at) => {
                        let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(at);
                        format!("deleted {}", ago(at, now))
                    }
                    None => ago(s.changed, now),
                };
                Row::Item(Item {
                    path: s.path.clone(),
                    name: s.name.clone(),
                    pinned: s.pinned,
                    deleted: deleted.is_some(),
                    preview,
                    when,
                })
            }));
        }
        self.made = Some(made);
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// How many there are, and how many of them are shown.
    pub fn status(&self, all: usize) -> String {
        let s = if all == 1 { "" } else { "es" };
        match all {
            0 => "No scratches yet. New Scratch makes one that saves itself.".into(),
            all if all != self.shown => format!("{} of {all} scratch{s}", self.shown),
            all => format!("{all} scratch{s}"),
        }
    }

    pub fn key(row: &Row) -> Selected {
        match row {
            Row::Group { label, .. } => Selected::Group(label.clone()),
            Row::Item(item) => Selected::Item(item.path.clone()),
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

    /// Left folds the selected group, or goes from a scratch to its group;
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
                let mut above = self.rows[..at].iter().rev();
                let group = above.find(|r| matches!(r, Row::Group { .. }));
                self.selected = group.map(Self::key);
            }
            _ => {}
        }
    }

    pub fn toggle(&mut self, label: &str) {
        if !self.turned.remove(label) {
            self.turned.insert(label.to_owned());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_time_is_said_in_words() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
        let before = |s| ago(now - Duration::from_secs(s), now);
        assert_eq!(before(59), "just now");
        assert_eq!(before(60), "1 minute ago");
        assert_eq!(before(7_200), "2 hours ago");
        assert_eq!(before(86_400), "1 day ago");
        // A clock that was put back.
        assert_eq!(ago(now + Duration::from_secs(99), now), "just now");
    }

    #[test]
    fn a_filter_finds_by_name_and_text_and_shows_the_line() {
        let s = Scratch {
            path: "/a/Users.sql".into(),
            name: "Users.sql".into(),
            place: Place::Everywhere,
            pinned: false,
            changed: SystemTime::UNIX_EPOCH,
            bytes: 0,
            text: "\n  -- all of them\n  SELECT name\n".into(),
        };
        assert_eq!(preview(&s, "").as_deref(), Some("-- all of them"));
        assert_eq!(preview(&s, "users select").as_deref(), Some("SELECT name"));
        assert_eq!(preview(&s, "users").as_deref(), Some("-- all of them"));
        assert_eq!(preview(&s, "orders"), None);
    }
}
