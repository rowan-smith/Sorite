//! Git conflicts for the shared merge editor: the index stages of a
//! conflicted file, labelled for the operation in progress, and marking it
//! resolved.
//!
//! Git keeps the base in stage 1, "ours" in stage 2 and "theirs" in stage
//! 3. What those mean depends on the operation: in a merge or cherry-pick
//! "ours" is the current branch; in a rebase it is the branch being
//! rebased onto and "theirs" is your own commit being replayed; in a
//! revert "theirs" is the parent of the reverted commit. The labels say
//! so, so people never have to remember Git's naming.

use std::path::Path;

use super::changes::{self, Git};
use super::files::read_bounded;
use super::operations::{InProgress, in_progress};
use crate::diff::Snapshot;
use crate::merge::{ConflictInfo, ConflictSide, Role};
use crate::model::{ChangeRequest, Label, VcsError};

/// The unmerged index entries of `rel`: `(stage, mode, oid)`.
fn stages(git: &Git<'_>, rel: &str) -> Result<Vec<(u8, String, String)>, VcsError> {
    let out = git.run(&["ls-files", "-u", "-z", "--", rel])?;
    let mut found = Vec::new();
    for entry in out.split(|b| *b == 0).filter(|e| !e.is_empty()) {
        // `<mode> <oid> <stage>\t<path>`
        let line = String::from_utf8_lossy(entry);
        let Some((meta, path)) = line.split_once('\t') else {
            continue;
        };
        if path != rel {
            continue;
        }
        let mut parts = meta.split(' ');
        let (Some(mode), Some(oid), Some(stage)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if let Ok(stage @ 1..=3) = stage.parse::<u8>() {
            found.push((stage, mode.to_owned(), oid.to_owned()));
        }
    }
    Ok(found)
}

/// The commit a state file names (`MERGE_HEAD`, `REBASE_HEAD`).
fn state_commit(storage: &Path, name: &str) -> Option<String> {
    let text = read_bounded(&storage.join(name), 4096)?;
    let text = String::from_utf8_lossy(&text);
    let id = text.lines().next()?.trim();
    (id.len() >= 7 && id.bytes().all(|b| b.is_ascii_hexdigit())).then(|| id.to_owned())
}

/// `1a2b3c4 subject` of a commit (hardened read).
fn describe(git: &Git<'_>, id: &str) -> Option<(String, String)> {
    let out = git
        .run(&[
            "log",
            "-1",
            "--no-show-signature",
            "--format=%h%x00%s",
            "--end-of-options",
            id,
        ])
        .ok()?;
    let text = String::from_utf8_lossy(&out);
    let (short, subject) = text.trim_end().split_once('\0')?;
    Some((short.to_owned(), subject.to_owned()))
}

struct Labels {
    operation: Label,
    base: (String, Option<String>),
    ours: (String, Option<String>),
    theirs: (String, Option<String>),
    /// The operation's own commit: part of the token.
    head: String,
}

fn labels(git: &Git<'_>) -> Labels {
    let repo = git.repo;
    let mut scratch = Vec::new();
    let branch = super::head(&repo.storage, &mut scratch).unwrap_or_else(|| "HEAD".into());
    let commit = |name: &str| state_commit(&repo.storage, name);
    let about = |id: &Option<String>| {
        id.as_deref()
            .and_then(|id| describe(git, id))
            .unwrap_or_else(|| ("?".into(), String::new()))
    };
    let base = ("Common ancestor".to_owned(), None);
    match in_progress(repo)
        .into_iter()
        .find(|p| *p != InProgress::Bisect)
    {
        Some(InProgress::Rebase) => {
            let replayed = commit("REBASE_HEAD");
            let onto = commit("rebase-merge/onto").or_else(|| commit("rebase-apply/onto"));
            let (short, subject) = about(&replayed);
            let (onto_short, _) = about(&onto);
            Labels {
                operation: Label::new("git.rebase", "Rebase"),
                base,
                ours: (
                    format!("Upstream (onto {onto_short})"),
                    Some("The branch being rebased onto (Git calls it \"ours\")".into()),
                ),
                theirs: (
                    format!("Your commit {short}"),
                    Some(format!(
                        "{subject} (the commit being replayed; Git calls it \"theirs\")"
                    )),
                ),
                head: replayed.unwrap_or_default(),
            }
        }
        Some(InProgress::CherryPick) => {
            let picked = commit("CHERRY_PICK_HEAD");
            let (short, subject) = about(&picked);
            Labels {
                operation: Label::new("git.cherry-pick", "Cherry-pick"),
                base,
                ours: (branch, Some("The current branch".into())),
                theirs: (format!("Cherry-picked {short}"), Some(subject)),
                head: picked.unwrap_or_default(),
            }
        }
        Some(InProgress::Revert) => {
            let reverted = commit("REVERT_HEAD");
            let (short, subject) = about(&reverted);
            Labels {
                operation: Label::new("git.revert", "Revert"),
                base: (format!("Reverted commit {short}"), Some(subject.clone())),
                ours: (branch, Some("The current branch".into())),
                theirs: (
                    format!("Before {short}"),
                    Some(format!("The parent of \"{subject}\"")),
                ),
                head: reverted.unwrap_or_default(),
            }
        }
        Some(InProgress::Merge) => {
            let merged = commit("MERGE_HEAD");
            let (short, subject) = about(&merged);
            // `Merge branch 'feature'` names what is merged in.
            let name = read_bounded(&repo.storage.join("MERGE_MSG"), 4096)
                .map(|t| {
                    String::from_utf8_lossy(&t)
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_owned()
                })
                .and_then(|l| {
                    let (_, rest) = l.split_once('\'')?;
                    Some(rest.split('\'').next()?.to_owned())
                })
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| short.clone());
            Labels {
                operation: Label::new("git.merge", "Merge"),
                base,
                ours: (branch, Some("The current branch".into())),
                theirs: (name, Some(format!("Being merged in: {short} {subject}"))),
                head: merged.unwrap_or_default(),
            }
        }
        _ => Labels {
            // A stash applied with conflicts, or a merge driven by hand.
            operation: Label::new("git.conflict", "Conflict"),
            base,
            ours: (branch, Some("The current branch".into())),
            theirs: ("Incoming".into(), Some("The changes being applied".into())),
            head: String::new(),
        },
    }
}

fn kind(present: &[u8]) -> Label {
    let has = |s| present.contains(&s);
    let (id, label) = match (has(1), has(2), has(3)) {
        (true, true, true) => ("git.both-modified", "Modified by both"),
        (false, true, true) => ("git.both-added", "Added by both"),
        (true, true, false) => ("git.deleted-by-them", "Deleted by them"),
        (true, false, true) => ("git.deleted-by-us", "Deleted by us"),
        (false, true, false) => ("git.added-by-us", "Added by us"),
        (false, false, true) => ("git.added-by-them", "Added by them"),
        _ => ("git.both-deleted", "Deleted by both"),
    };
    Label::new(id, label)
}

fn token(entries: &[(u8, String, String)], head: &str) -> String {
    let mut parts: Vec<String> = entries
        .iter()
        .map(|(s, m, o)| format!("{s}:{m}:{o}"))
        .collect();
    parts.push(head.to_owned());
    parts.join(";")
}

/// The three sides of a conflicted file.
pub(super) fn conflict(git: &Git<'_>, path: &Path) -> Result<ConflictInfo, VcsError> {
    let rel = changes::relative(git.repo, path)?;
    let entries = stages(git, &rel)?;
    if entries.is_empty() {
        return Err(VcsError::Refused(format!("{rel} has no conflict")));
    }
    let labels = labels(git);
    let present: Vec<u8> = entries.iter().map(|e| e.0).collect();
    let content = |stage: u8| -> Result<Snapshot, VcsError> {
        match entries.iter().find(|e| e.0 == stage) {
            Some((_, mode, oid)) => git.object(mode, oid),
            None => Ok(Snapshot::missing()),
        }
    };
    let side = |role, stage, (label, detail): (String, Option<String>)| {
        Ok::<_, VcsError>(ConflictSide {
            role,
            label,
            detail,
            content: content(stage)?,
        })
    };
    Ok(ConflictInfo {
        path: path.to_path_buf(),
        operation: labels.operation.clone(),
        kind: kind(&present),
        sides: vec![
            side(Role::Base, 1, labels.base.clone())?,
            side(Role::Ours, 2, labels.ours.clone())?,
            side(Role::Theirs, 3, labels.theirs.clone())?,
        ],
        token: token(&entries, &labels.head),
    })
}

/// Mark a conflict resolved: stage the working tree file (or its
/// deletion) when the sides are still the ones reviewed.
pub(super) fn resolve(git: &Git<'_>, path: &Path, reviewed: &str) -> Result<(), VcsError> {
    let rel = changes::relative(git.repo, path)?;
    let entries = stages(git, &rel)?;
    if entries.is_empty() {
        return Err(VcsError::Refused(format!("{rel} has no conflict")));
    }
    if token(&entries, &labels(git).head) != reviewed {
        return Err(VcsError::Stale(format!("the conflict in {rel}")));
    }
    git.apply(&ChangeRequest {
        action: changes::STAGE.into(),
        path: path.to_path_buf(),
        old_path: None,
        partial: None,
    })
}
