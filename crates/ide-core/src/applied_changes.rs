//! Whether a change the person applied is in the files as they are on disk
//! (ADR 0118).
//!
//! Applying a proposal edits open documents; the person saves them, edits
//! on, or takes the change back. A build or a test run reads the disk, so
//! it says something about a proposal only while the disk holds what that
//! proposal made. This is kept per proposal as the versions of its files
//! before and after, and compared when a run starts and when it ended.
//!
//! Values and file reads; the comparison never runs on the owner thread.

use std::collections::BTreeMap;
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
    files: Vec<(PathBuf, Version, Version)>,
}

pub(crate) fn version_of(bytes: &[u8]) -> FileVersion {
    FileVersion {
        len: bytes.len() as u64,
        hash: crate::fsio::content_hash(bytes),
    }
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
            .map(|(path, made)| {
                let was = was.get(&path).copied().flatten();
                (path, was, made)
            })
            // The person can leave out some of a proposal.
            .filter(|(_, was, made)| was != made)
            .collect();
        Self { id, files }
    }
}

/// The paths whose version has to be known before the operations run.
pub(crate) fn sources_of(ops: &[ResourceOp]) -> Vec<&Path> {
    ops.iter()
        .filter_map(|op| match op {
            ResourceOp::Move { from, .. } | ResourceOp::Copy { from, .. } => Some(from.as_path()),
            ResourceOp::Delete { path, .. } => Some(path.as_path()),
            ResourceOp::CreateFile { .. } | ResourceOp::CreateFolder { .. } => None,
        })
        .collect()
}

/// Which of `applied` (oldest first) the disk holds now. A later proposal
/// that is in place and started from what an earlier one made holds that
/// one too.
pub(crate) fn in_place(applied: &[AppliedChange]) -> Vec<u64> {
    let mut held: BTreeMap<&Path, Vec<Version>> = BTreeMap::new();
    let mut found = Vec::new();
    for change in applied.iter().rev() {
        let holds = !change.files.is_empty()
            && change.files.iter().all(|(path, _, made)| {
                held.entry(path)
                    .or_insert_with(|| vec![file_version(path)])
                    .contains(made)
            });
        if holds {
            for (path, was, _) in &change.files {
                held.entry(path).or_default().push(*was);
            }
            found.push(change.id);
        }
    }
    found.reverse();
    found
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
    fn one_change_on_top_of_another_holds_both() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        let applied = [
            change(1, &path, Some("one"), Some("two")),
            change(2, &path, Some("two"), Some("three")),
            // On what the person wrote in between.
            change(3, &path, Some("mine"), Some("four")),
        ];
        let held = |text: &str| {
            fs::write(&path, text).unwrap();
            in_place(&applied)
        };
        assert_eq!(held("three"), [1, 2]);
        assert_eq!(held("two"), [1]);
        assert_eq!(held("four"), [3]);
        assert!(held("one").is_empty());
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
