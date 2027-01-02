//! Whether a change the person applied is in the files as they are on disk
//! (ADR 0118).
//!
//! Applying a proposal edits open documents; the person saves them, edits
//! on, or takes the change back. A build or a test run reads the disk, so
//! it says something about a proposal only while the disk holds what that
//! proposal made. This is kept per proposal as the versions of its files
//! before and after, and compared when a run starts and when it ended.
//!
//! A later proposal can build on an earlier one in the same file. The
//! earlier one then counts only while every line it wrote is still there
//! untouched: a proposal that takes a fix back, or rewrites it, ends it.
//!
//! Values and file reads; the comparison never runs on the owner thread.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use ide_contracts::wire::FileVersion;

use crate::proposals::file_version;
use crate::resources::ResourceOp;

/// `None`: there is no file.
type Version = Option<FileVersion>;

/// What one applied proposal did to the files it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppliedChange {
    pub(crate) id: u64,
    files: Vec<ChangedFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChangedFile {
    path: PathBuf,
    was: Version,
    made: Version,
    /// The lines of `made` it wrote. `None`: they cannot be followed (it
    /// only removed something, or it was no change of the text).
    own: Option<Vec<Range<usize>>>,
    /// Earlier proposals whose lines `made` still holds, and where.
    earlier: Vec<(u64, Vec<Range<usize>>)>,
}

/// The texts of a proposal's files; `None`: no such file.
pub(crate) type Texts = BTreeMap<PathBuf, Option<Vec<u8>>>;

/// Texts longer than this are not compared line by line.
const MAX_FOLLOWED: usize = 1 << 20;

pub(crate) fn version_of(bytes: &[u8]) -> FileVersion {
    FileVersion {
        len: bytes.len() as u64,
        hash: crate::fsio::content_hash(bytes),
    }
}

pub(crate) fn versions(texts: &Texts) -> BTreeMap<PathBuf, Version> {
    texts
        .iter()
        .map(|(path, text)| (path.clone(), text.as_deref().map(version_of)))
        .collect()
}

impl AppliedChange {
    /// From the versions of its text files `before` and `after` it, and the
    /// file operations that follow in this order.
    pub(crate) fn new(
        id: u64,
        before: BTreeMap<PathBuf, Version>,
        after: &BTreeMap<PathBuf, Version>,
        ops: &[ResourceOp],
    ) -> Self {
        let mut was = before;
        let mut now = after.clone();
        for op in ops {
            match op {
                ResourceOp::CreateFile { path } => {
                    was.entry(path.clone()).or_insert(None);
                    now.entry(path.clone())
                        .or_insert_with(|| Some(version_of(b"")));
                }
                ResourceOp::Write { path, text } => {
                    was.entry(path.clone()).or_insert(None);
                    now.insert(path.clone(), Some(version_of(text.as_bytes())));
                }
                ResourceOp::CreateFolder { path } => {
                    was.entry(path.clone()).or_insert(None);
                    now.insert(path.clone(), Some(FileVersion { len: 0, hash: 0 }));
                }
                ResourceOp::Move { from, to } | ResourceOp::Copy { from, to } => {
                    let version = *now
                        .entry(from.clone())
                        .or_insert_with(|| *was.entry(from.clone()).or_insert(None));
                    was.entry(to.clone()).or_insert(None);
                    now.insert(to.clone(), version);
                    if matches!(op, ResourceOp::Move { .. }) {
                        now.insert(from.clone(), None);
                    }
                }
                ResourceOp::Delete { path, .. } => {
                    was.entry(path.clone()).or_insert(None);
                    now.insert(path.clone(), None);
                }
            }
        }
        let files = now
            .into_iter()
            .map(|(path, made)| ChangedFile {
                was: was.get(&path).copied().flatten(),
                path,
                made,
                own: None,
                earlier: Vec::new(),
            })
            // The person can leave out some of a proposal.
            .filter(|f| f.was != f.made)
            .collect();
        Self { id, files }
    }

    /// Its files that are not among `read`, the real paths of what a build
    /// said it read. Empty: it read all this change made. A file that was
    /// removed cannot be read, so it is among them, unless the same text is
    /// in another file that was read: it was moved.
    pub(crate) fn not_read(&self, read: &BTreeSet<PathBuf>) -> Vec<PathBuf> {
        let was_read = |f: &ChangedFile| {
            let path = crate::workspace::canonicalize(&f.path);
            path.is_ok_and(|p| read.contains(&p))
        };
        let moved = |f: &ChangedFile| {
            let mut others = self.files.iter();
            f.was.is_some() && others.any(|o| o.made == f.was && was_read(o))
        };
        let missing = self.files.iter().filter(|f| match f.made {
            Some(_) => !f.path.is_dir() && !was_read(f),
            None => !moved(f),
        });
        let missing: Vec<PathBuf> = missing.map(|f| f.path.clone()).collect();
        // Folders are nothing a build reads. Alone, they are all there is
        // to say.
        if missing.is_empty() && self.files.iter().all(|f| f.path.is_dir()) {
            return self.files.iter().map(|f| f.path.clone()).collect();
        }
        missing
    }

    /// Work out which lines are its own and which of `applied` (oldest
    /// first) it leaves alone, from its files' texts `before` and `after`.
    pub(crate) fn follow(&mut self, before: &Texts, after: &Texts, applied: &[&Self]) {
        for file in &mut self.files {
            let text = |of: &Texts| match of.get(&file.path) {
                Some(Some(bytes)) if bytes.len() <= MAX_FOLLOWED => {
                    String::from_utf8(bytes.clone()).ok()
                }
                _ => None,
            };
            let (Some(old), Some(new)) = (text(before), text(after)) else {
                continue;
            };
            // A move or a deletion that came after the text.
            if file.made != Some(version_of(new.as_bytes())) {
                continue;
            }
            let Some(hunks) = hunks(&old, &new) else {
                continue;
            };
            if hunks.iter().all(|h| !h.new.is_empty()) {
                file.own = Some(hunks.iter().map(|h| h.new.clone()).collect());
            }
            // The latest that made what this one started from.
            let Some((id, base)) = applied.iter().rev().find_map(|a| {
                let base = a.files.iter().find(|f| f.path == file.path)?;
                (base.made == file.was).then_some((a.id, base))
            }) else {
                continue;
            };
            let candidates = base
                .own
                .iter()
                .map(|own| (id, own))
                .chain(base.earlier.iter().map(|(id, own)| (*id, own)));
            for (id, own) in candidates {
                let taken_back = applied
                    .iter()
                    .filter(|a| a.id == id)
                    .flat_map(|a| &a.files)
                    .any(|f| f.path == file.path && f.was == file.made);
                let kept: Option<Vec<_>> = own.iter().map(|r| moved(r, &hunks)).collect();
                if let Some(kept) = kept.filter(|_| !taken_back) {
                    file.earlier.push((id, kept));
                }
            }
        }
    }
}

/// Lines `old` that became lines `new`, each as wide as the lines around
/// it allow: of several equal lines nobody can say which one was added.
struct Lines {
    old: Range<usize>,
    new: Range<usize>,
    /// How many lines longer the text got.
    grew: isize,
}

fn hunks(old: &str, new: &str) -> Option<Vec<Lines>> {
    use ide_vcs::diff::{DiffLimits, diff_lines, split_lines};
    let (a, b) = (split_lines(old), split_lines(new));
    let limits = DiffLimits {
        max_cost: 500,
        ..DiffLimits::default()
    };
    let diff = diff_lines(&a, &b, limits, &ide_vcs::Cancel::default()).ok()?;
    // Only line endings differ, which is every line.
    if diff.hunks.is_empty() || diff.line_endings_differ {
        return None;
    }
    let wide = |lines: &[ide_vcs::diff::Line<'_>], start: usize, len: usize| {
        let same = |x: usize, y: usize| lines[x].text == lines[y].text;
        let (mut low, mut high) = (start, start + len);
        if len > 0 {
            while low > 0 && same(low - 1, low + len - 1) {
                low -= 1;
            }
            while high < lines.len() && same(high, high - len) {
                high += 1;
            }
        }
        low..high
    };
    Some(
        diff.hunks
            .iter()
            .map(|h| Lines {
                old: wide(&a, h.old_start, h.old_len),
                new: wide(&b, h.new_start, h.new_len),
                grew: h.new_len.cast_signed() - h.old_len.cast_signed(),
            })
            .collect(),
    )
}

/// Where `lines` are after `hunks`, unless one touches them or the text
/// right beside them.
fn moved(lines: &Range<usize>, hunks: &[Lines]) -> Option<Range<usize>> {
    let mut by = 0isize;
    for hunk in hunks {
        if hunk.old.end < lines.start {
            by += hunk.grew;
        } else if hunk.old.start <= lines.end {
            return None;
        }
    }
    Some(lines.start.checked_add_signed(by)?..lines.end.checked_add_signed(by)?)
}

/// The paths whose version has to be known before the operations run.
pub(crate) fn sources_of(ops: &[ResourceOp]) -> Vec<&Path> {
    ops.iter()
        .filter_map(|op| match op {
            ResourceOp::Move { from, .. } | ResourceOp::Copy { from, .. } => Some(from.as_path()),
            ResourceOp::Delete { path, .. } | ResourceOp::Write { path, .. } => {
                Some(path.as_path())
            }
            ResourceOp::CreateFile { .. } | ResourceOp::CreateFolder { .. } => None,
        })
        .collect()
}

/// Which of `applied` (oldest first) the disk holds now: as it was made,
/// or with a later proposal on top that left it alone.
pub(crate) fn in_place(applied: &[AppliedChange]) -> Vec<u64> {
    let mut disk: BTreeMap<&Path, Version> = BTreeMap::new();
    for file in applied.iter().flat_map(|a| &a.files) {
        disk.entry(&file.path)
            .or_insert_with(|| file_version(&file.path));
    }
    let on_disk = |file: &ChangedFile| disk.get(file.path.as_path()) == Some(&file.made);
    let kept = |id: u64, path: &Path| {
        applied
            .iter()
            .flat_map(|a| &a.files)
            .any(|f| f.path == path && on_disk(f) && f.earlier.iter().any(|(e, _)| *e == id))
    };
    applied
        .iter()
        .filter(|a| {
            !a.files.is_empty() && a.files.iter().all(|f| on_disk(f) || kept(a.id, &f.path))
        })
        .map(|a| a.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn change(id: u64, path: &Path, was: Option<&str>, made: Option<&str>) -> AppliedChange {
        let version = |t: Option<&str>| t.map(|t| version_of(t.as_bytes()));
        AppliedChange::new(
            id,
            BTreeMap::from([(path.to_path_buf(), version(was))]),
            &BTreeMap::from([(path.to_path_buf(), version(made))]),
            &[],
        )
    }

    #[test]
    fn a_change_counts_only_while_the_disk_holds_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one").unwrap();
        let applied = [change(1, &path, Some("one"), Some("two"))];
        // Applied in the editor and not saved.
        assert!(in_place(&applied).is_empty());
        fs::write(&path, "two").unwrap();
        assert_eq!(in_place(&applied), [1]);
        // Undone, edited on, deleted.
        for text in ["one", "two and more"] {
            fs::write(&path, text).unwrap();
            assert!(in_place(&applied).is_empty(), "{text}");
        }
        fs::remove_file(&path).unwrap();
        assert!(in_place(&applied).is_empty());
    }

    #[test]
    fn a_file_that_nobody_read_is_named_and_a_moved_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let root = crate::workspace::canonicalize(dir.path()).unwrap();
        let at = |name: &str| root.join(name);
        let version = |t: &str| Some(version_of(t.as_bytes()));
        let change = |was: &[(&str, &str)], made: &[(&str, &str)]| {
            let all = |list: &[(&str, &str)]| -> BTreeMap<PathBuf, Version> {
                let named = was.iter().chain(made).map(|(n, _)| (at(n), None));
                let there = list.iter().map(|(n, t)| (at(n), version(t)));
                named.chain(there).collect()
            };
            AppliedChange::new(1, all(was), &all(made), &[])
        };
        for (name, text) in [("read", "new"), ("other", "new")] {
            fs::write(at(name), text).unwrap();
        }
        let read = BTreeSet::from([at("read")]);
        let edited = change(&[("read", "old")], &[("read", "new")]);
        assert!(edited.not_read(&read).is_empty());
        let two = change(&[], &[("read", "new"), ("other", "new")]);
        assert_eq!(two.not_read(&read), [at("other")]);
        // Nobody can say that a file is not there in the program.
        let removed = change(&[("read", "old"), ("gone", "x")], &[("read", "new")]);
        assert_eq!(removed.not_read(&read), [at("gone")]);
        let moved = change(&[("gone", "new")], &[("read", "new")]);
        assert!(moved.not_read(&read).is_empty());
        // No build reads a folder. It is not worth a word beside a file.
        fs::create_dir(at("folder")).unwrap();
        let folder = change(&[], &[("folder", "")]);
        assert_eq!(folder.not_read(&read), [at("folder")]);
        let both = change(&[], &[("folder", ""), ("read", "new")]);
        assert!(both.not_read(&read).is_empty());
    }

    /// Proposals that made each of `texts` from the one before.
    fn chain(path: &Path, texts: &[&str]) -> Vec<AppliedChange> {
        let mut applied: Vec<AppliedChange> = Vec::new();
        for (index, pair) in texts.windows(2).enumerate() {
            let id = index as u64 + 1;
            let mut next = change(id, path, Some(pair[0]), Some(pair[1]));
            let texts = |t: &str| Texts::from([(path.to_path_buf(), Some(t.as_bytes().to_vec()))]);
            let earlier: Vec<&AppliedChange> = applied.iter().collect();
            next.follow(&texts(pair[0]), &texts(pair[1]), &earlier);
            applied.push(next);
        }
        applied
    }

    fn held(texts: &[&str]) -> Vec<u64> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, texts.last().unwrap()).unwrap();
        in_place(&chain(&path, texts))
    }

    #[test]
    fn a_change_elsewhere_in_the_file_leaves_an_earlier_one_in_place() {
        let start = "a\nb\nc\nd\ne\nf\n";
        let first = "a\nB\nc\nd\ne\nf\n";
        // Below, above with other line numbers, and both.
        assert_eq!(held(&[start, first, "a\nB\nc\nd\nE\nf\n"]), [1, 2]);
        let moved = "0\n1\na\nB\nc\nd\ne\nf\n";
        assert_eq!(held(&[start, first, moved]), [1, 2]);
        assert_eq!(
            held(&[start, first, moved, "0\n1\na\nB\nc\nd\nE\nf\n"]),
            [1, 2, 3]
        );
        // An older state of the file holds what there was then.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        let applied = chain(&path, &[start, first, moved]);
        fs::write(&path, first).unwrap();
        assert_eq!(in_place(&applied), [1]);
        fs::write(&path, start).unwrap();
        assert!(in_place(&applied).is_empty());
    }

    #[test]
    fn a_change_that_a_later_one_takes_back_or_rewrites_is_not_in_place() {
        let start = "a\nb\nc\nd\ne\nf\n";
        let first = "a\nfix\nb\nc\nd\ne\nf\n";
        // Taken back, alone and together with something else.
        assert_eq!(held(&[start, first, start]), [2]);
        assert_eq!(held(&[start, first, "a\nb\nc\nd\ne\nF\n"]), [2]);
        // Another line in its place, and one right beside it.
        assert_eq!(held(&[start, first, "a\nother\nb\nc\nd\ne\nf\n"]), [2]);
        assert_eq!(held(&[start, first, "a\nfix\nmore\nb\nc\nd\ne\nf\n"]), [2]);
        // By a third, with an unrelated one in between.
        let second = "a\nfix\nb\nc\nd\nE\nf\n";
        assert_eq!(held(&[start, first, second, "a\nb\nc\nd\nE\nf\n"]), [2, 3]);
        assert_eq!(held(&[start, first, second, start]), [3]);
        // A removal cannot be followed: the line could be back anywhere.
        assert_eq!(held(&[start, "a\nc\nd\ne\nf\n", "a\nc\nd\ne\nf\nb\n"]), [2]);
    }

    #[test]
    fn of_equal_lines_nobody_can_say_which_was_added() {
        assert_eq!(
            held(&[
                "a\nx\nx\nx\nb\nc\n",
                "a\nx\nx\nx\nx\nb\nc\n",
                "a\nx\nx\nx\nb\nc\nd\n"
            ]),
            [2]
        );
    }

    #[test]
    fn every_file_of_a_change_counts_and_so_do_moves() {
        let dir = tempfile::tempdir().unwrap();
        let at = |n: &str| dir.path().join(n);
        fs::write(at("a"), "text").unwrap();
        fs::write(at("gone"), "x").unwrap();
        let ops = [
            ResourceOp::Move {
                from: at("a"),
                to: at("b"),
            },
            ResourceOp::CreateFile { path: at("new") },
            ResourceOp::Delete {
                path: at("gone"),
                discard_unsaved: false,
            },
        ];
        let before = sources_of(&ops)
            .into_iter()
            .map(|p| (p.to_path_buf(), file_version(p)))
            .collect();
        let after = BTreeMap::new();
        let applied = [AppliedChange::new(1, before, &after, &ops)];
        assert!(in_place(&applied).is_empty());
        fs::rename(at("a"), at("b")).unwrap();
        fs::remove_file(at("gone")).unwrap();
        assert!(in_place(&applied).is_empty(), "one file is missing");
        fs::write(at("new"), "").unwrap();
        assert_eq!(in_place(&applied), [1]);
    }

    #[test]
    fn a_proposal_of_which_nothing_was_accepted_is_in_no_run() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "one").unwrap();
        assert!(in_place(&[change(1, &path, Some("one"), Some("one"))]).is_empty());
    }
}
