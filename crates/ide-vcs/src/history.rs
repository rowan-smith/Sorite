//! History and per-line annotation for every provider
//! (`sorite.vcs.history`).
//!
//! A provider that declares [`Capability::History`] lists revisions in
//! pages and describes one revision with the files it changed; one that
//! declares [`Capability::Annotation`] says which revision last changed
//! each line of a file. The core pages, caches and cancels; the views are
//! the same for every provider.
//!
//! A provider whose revisions form a graph with branches and merges (Git)
//! may also lay out graph lanes for each row ([`GraphRow`]); the lane
//! state travels in the page cursor so lanes continue across pages.
//! Providers with linear history leave the graph out and their history is
//! shown as a plain list.
//!
//! [`Capability::History`]: crate::Capability::History
//! [`Capability::Annotation`]: crate::Capability::Annotation

use std::path::PathBuf;

use crate::model::{Change, Label};

/// Revisions in one page at most.
/// Revisions whose files are counted in one answer.
pub const MAX_COUNTED_REVISIONS: usize = 5_000;
pub const MAX_PAGE: usize = 200;
/// Bytes of a revision's message kept.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
/// Changed files listed for one revision.
pub const MAX_CHANGED_FILES: usize = 2_000;
/// Lines annotated at most; a longer file is refused.
pub const MAX_ANNOTATED_LINES: usize = 200_000;
/// Graph lanes laid out at most; wider history is listed without a graph.
pub const MAX_LANES: usize = 64;
/// Bytes a filter field may hold.
pub const MAX_FILTER_BYTES: usize = 256;

/// The revision before the first one: a file there has no content. Used
/// as the older side when comparing a revision without parents.
pub const EMPTY_REVISION: &str = ":empty";

/// What history is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryScope {
    /// Every revision of the repository.
    Repository,
    /// Revisions that changed a file (following renames) or anything
    /// below a folder. Absolute path in the working tree.
    Path { path: PathBuf, is_dir: bool },
    /// Revisions that changed lines `start..=end` (one-based) of a file
    /// as it is in the newest revision listed, following the lines as
    /// they move within the file (capability [`LineHistory`], contract
    /// 1.1). `name` says what the lines are, for people ("fn total").
    ///
    /// [`LineHistory`]: crate::Capability::LineHistory
    Lines {
        path: PathBuf,
        start: u32,
        end: u32,
        name: String,
    },
}

/// Lines a line-range history may cover.
pub const MAX_HISTORY_LINES: u32 = 5_000;

/// Narrows a history listing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryFilter {
    /// Text the message contains (case-insensitive, literal).
    pub text: String,
    /// Text the author's name or address contains.
    pub author: String,
    /// Every line of development the provider knows (Git: all branches,
    /// remote branches and tags), not only the current one.
    pub all: bool,
}

impl HistoryFilter {
    /// Whether text or author narrow the list (a narrowed list has gaps,
    /// so providers draw no graph for it).
    pub fn narrows(&self) -> bool {
        !self.text.trim().is_empty() || !self.author.trim().is_empty()
    }

    pub fn check(&self) -> Result<(), crate::VcsError> {
        if self.text.len() > MAX_FILTER_BYTES || self.author.len() > MAX_FILTER_BYTES {
            return Err(crate::VcsError::Refused("the filter is too long".into()));
        }
        if self
            .text
            .chars()
            .chain(self.author.chars())
            .any(|c| c.is_control())
        {
            return Err(crate::VcsError::Refused(
                "the filter holds control characters".into(),
            ));
        }
        Ok(())
    }
}

/// One page request. `cursor` is what the previous page returned as
/// `next`; it is the provider's own and opaque to everyone else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryQuery {
    pub scope: HistoryScope,
    pub filter: HistoryFilter,
    pub cursor: Option<String>,
    /// Revisions wanted (at most [`MAX_PAGE`]).
    pub limit: usize,
}

/// A name pointing at a revision (Git: a branch, remote branch or tag).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionRef {
    pub name: String,
    /// Provider-qualified kind (`git.branch`, `git.remote`, `git.tag`,
    /// `git.head`).
    pub kind: Label,
    /// The working copy is on it (Git: `HEAD -> main`).
    pub current: bool,
}

/// One revision in a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionInfo {
    /// Full provider id.
    pub id: String,
    /// Short id for people.
    pub short_id: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    /// Seconds since the Unix epoch.
    pub time: i64,
    /// First line of the message.
    pub subject: String,
    pub refs: Vec<RevisionRef>,
    /// In a file's history: the file's path in this revision (it differs
    /// before a rename).
    pub path: Option<PathBuf>,
}

/// Graph lanes of one row. Columns count from 0 at the left.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphRow {
    /// The revision's own column.
    pub column: u16,
    /// Lanes from the row above that end at the revision (its children).
    pub up: Vec<u16>,
    /// Lanes from the revision to the row below (its parents).
    pub down: Vec<u16>,
    /// Lanes passing this row, `(column above, column below)`.
    pub through: Vec<(u16, u16)>,
}

/// One page of history.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryPage {
    pub revisions: Vec<RevisionInfo>,
    /// Lanes for each revision, when the provider draws a graph for this
    /// listing (same length as `revisions`).
    pub graph: Option<Vec<GraphRow>>,
    /// Cursor of the next page; `None` at the end.
    pub next: Option<String>,
}

/// A file changed by a revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionChange {
    /// Absolute path in the working tree, as named in the revision.
    pub path: PathBuf,
    /// The path in the compared parent, when it was renamed or copied.
    pub old_path: Option<PathBuf>,
    pub change: Change,
}

/// One revision in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionDetail {
    pub info: RevisionInfo,
    pub committer: String,
    pub commit_time: i64,
    /// The whole message (at most [`MAX_MESSAGE_BYTES`]).
    pub message: String,
    pub message_truncated: bool,
    /// The parent the changes are against ([`EMPTY_REVISION`] for a
    /// revision without parents).
    pub compared_with: String,
    pub changes: Vec<RevisionChange>,
    pub changes_truncated: bool,
}

/// How often the files of a folder changed (capability `change-counts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeCountQuery {
    /// In the repository's working tree.
    pub folder: PathBuf,
    /// From this time on, in seconds since the Unix epoch.
    pub since: i64,
    /// The newest so many revisions (at most [`MAX_COUNTED_REVISIONS`]).
    pub max_revisions: usize,
    /// A revision that changed more files is left out: a new format or a
    /// move of everything says nothing about one file.
    pub max_files: usize,
}

/// The answer. Merges are not counted: their changes are in the revisions
/// that they join.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeCounts {
    /// Revisions by file, under the name that it has now.
    pub files: Vec<(PathBuf, u32)>,
    /// Revisions counted.
    pub revisions: usize,
    /// Revisions left out because they changed too many files.
    pub large: usize,
    /// There are more in that time than were read.
    pub more: bool,
    /// The copy has no older history (Git: a shallow clone).
    pub cut: bool,
    /// When the oldest revision that was read was made.
    pub oldest: Option<i64>,
}

/// A revision named by an annotation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotatedRevision {
    pub id: String,
    pub short_id: String,
    pub author: String,
    pub time: i64,
    pub subject: String,
    /// The file's path in that revision.
    pub path: PathBuf,
    /// The revision before it, for "changes in this revision" (absent for
    /// the first revision of the file).
    pub previous: Option<(String, PathBuf)>,
    /// The history here begins with this revision although there is an
    /// older one elsewhere (a shallow copy): its lines are from it or from
    /// an earlier one.
    pub cut_off: bool,
}

/// Which revision last changed each line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Annotation {
    /// One entry per line: an index into `revisions`, or `None` when the
    /// line is not in any revision yet (changed in the working copy or
    /// the contents given).
    pub lines: Vec<Option<u32>>,
    pub revisions: Vec<AnnotatedRevision>,
}

/// What to annotate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnnotateTarget {
    /// The working copy, with these contents in place of the file on disk
    /// (the editor buffer). `None`: the file on disk.
    Working(Option<String>),
    /// The file as it was in a revision.
    Revision(String),
}

/// Lays out graph lanes row by row. The state is a list of the revision
/// each lane waits for; [`Lanes::encode`] turns it into text for a page
/// cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Lanes {
    slots: Vec<Option<String>>,
}

impl Lanes {
    /// The row of revision `id` with `parents`. `None` once more than
    /// [`MAX_LANES`] would be needed.
    pub fn row(&mut self, id: &str, parents: &[String]) -> Option<GraphRow> {
        let incoming: Vec<usize> = self
            .slots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.as_deref() == Some(id))
            .map(|(i, _)| i)
            .collect();
        let column = match incoming.first() {
            Some(c) => *c,
            None => self.free_slot(0),
        };
        for &i in &incoming {
            self.slots[i] = None;
        }
        let mut down = Vec::new();
        for (n, parent) in parents.iter().enumerate() {
            if let Some(j) = self
                .slots
                .iter()
                .position(|s| s.as_deref() == Some(parent.as_str()))
            {
                down.push(j);
                continue;
            }
            let j = if n == 0 && self.slots.get(column).is_none_or(|s| s.is_none()) {
                column
            } else {
                self.free_slot(column + 1)
            };
            if j >= self.slots.len() {
                self.slots.resize(j + 1, None);
            }
            self.slots[j] = Some(parent.clone());
            down.push(j);
        }
        while self.slots.last().is_some_and(|s| s.is_none()) {
            self.slots.pop();
        }
        if self.slots.len() > MAX_LANES || column >= MAX_LANES {
            return None;
        }
        let through = self
            .slots
            .iter()
            .enumerate()
            .filter(|(i, s)| s.is_some() && !down.contains(i))
            .map(|(i, _)| (i as u16, i as u16))
            .collect();
        Some(GraphRow {
            column: column as u16,
            up: incoming.iter().map(|&i| i as u16).collect(),
            down: down.into_iter().map(|i| i as u16).collect(),
            through,
        })
    }

    fn free_slot(&self, from: usize) -> usize {
        (from..)
            .find(|&i| self.slots.get(i).is_none_or(|s| s.is_none()))
            .expect("unbounded")
    }

    /// Text form for a cursor (`-` for an empty lane).
    pub fn encode(&self) -> String {
        self.slots
            .iter()
            .map(|s| s.as_deref().unwrap_or("-"))
            .collect::<Vec<_>>()
            .join(",")
    }

    pub fn decode(text: &str) -> Option<Self> {
        if text.is_empty() {
            return Some(Self::default());
        }
        let slots: Vec<Option<String>> = text
            .split(',')
            .map(|s| (s != "-").then(|| s.to_owned()))
            .collect();
        let valid = slots.len() <= MAX_LANES
            && slots.iter().flatten().all(|s| {
                !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric())
            });
        valid.then_some(Self { slots })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_merge_opens_and_closes_a_lane() {
        // m (merge of a and b) -> a -> b -> root; a and b both have root as parent.
        let mut lanes = Lanes::default();
        let m = lanes.row("m", &ids(&["a", "b"])).unwrap();
        assert_eq!((m.column, m.down.clone()), (0, vec![0, 1]));
        let a = lanes.row("a", &ids(&["r"])).unwrap();
        assert_eq!(
            (a.column, a.up.clone(), a.through.clone()),
            (0, vec![0], vec![(1, 1)])
        );
        let b = lanes.row("b", &ids(&["r"])).unwrap();
        // b joins the lane that already waits for r.
        assert_eq!((b.column, b.down.clone()), (1, vec![0]));
        let r = lanes.row("r", &[]).unwrap();
        assert_eq!(
            (r.column, r.up.clone(), r.down.clone()),
            (0, vec![0], vec![])
        );
        assert_eq!(lanes.encode(), "");
    }

    #[test]
    fn lanes_survive_the_cursor() {
        let mut lanes = Lanes::default();
        lanes.row("m", &ids(&["a1", "b1"])).unwrap();
        let text = lanes.encode();
        let mut again = Lanes::decode(&text).unwrap();
        assert_eq!(again, lanes);
        let b = again.row("b1", &ids(&["r1"])).unwrap();
        assert_eq!(b.column, 1);
        assert!(Lanes::decode("a b").is_none());
        assert!(Lanes::decode(&vec!["a"; MAX_LANES + 1].join(",")).is_none());
    }

    #[test]
    fn too_many_lanes_stop_the_graph() {
        let mut lanes = Lanes::default();
        let parents: Vec<String> = (0..MAX_LANES + 1).map(|i| format!("p{i}")).collect();
        assert!(lanes.row("octopus", &parents).is_none());
    }

    #[test]
    fn filters_are_bounded() {
        let mut f = HistoryFilter::default();
        assert!(f.check().is_ok() && !f.narrows());
        f.text = "x".repeat(MAX_FILTER_BYTES + 1);
        assert!(f.check().is_err());
        f.text = "a\nb".into();
        assert!(f.check().is_err());
        f.text = "fix".into();
        assert!(f.check().is_ok() && f.narrows());
    }
}
