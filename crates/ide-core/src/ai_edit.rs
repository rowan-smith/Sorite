//! Turning a model's edit plan into a reviewable proposal.
//!
//! The plan was parsed strictly by `ide-ai`; here every path is resolved
//! inside the workspace, must be one of the files actually shared with the
//! model, must not be ignored or secret, and must still be at the revision
//! that was shared. Line ranges become char ranges with the expected old
//! text attached, so the common transaction preflight rejects anything
//! that no longer matches. Nothing is applied here.

use std::path::{Path, PathBuf};

use ide_ai::context::{fingerprint, ignored_reason};
use ide_ai::edit::{EditPlan, LineEdit, check_relative};

use crate::Ide;
use crate::text::Revision;
use crate::transaction::{ChangeTarget, EditProposal, FileChange, ProposalSource, TextChange};

impl Ide {
    /// A proposal for review from `plan`. `shared` lists the files shared
    /// with the model and their revisions (see
    /// `ide_ai::service::Prepared::shared_files`). Every problem is
    /// reported; nothing partial is returned.
    pub fn proposal_from_plan(
        &self,
        title: &str,
        model: &str,
        plan: &EditPlan,
        shared: &[(PathBuf, u64)],
    ) -> Result<EditProposal, Vec<String>> {
        let Some(root) = self.workspace().map(|w| w.root().to_path_buf()) else {
            return Err(vec!["no folder is open".into()]);
        };
        let canonical_root = std::fs::canonicalize(&root).unwrap_or_else(|_| root.clone());
        let shared: Vec<(PathBuf, u64)> = shared
            .iter()
            .filter_map(|(p, r)| Some((std::fs::canonicalize(p).ok()?, *r)))
            .collect();
        let mut problems = Vec::new();
        let mut changes = Vec::new();
        for file in &plan.changes {
            match self.planned_change(&root, &canonical_root, &shared, file) {
                Ok(change) => changes.push(change),
                Err(problem) => problems.push(format!("{}: {problem}", file.path)),
            }
        }
        for new_file in &plan.new_files {
            let path = &new_file.path;
            if let Err(e) = check_relative(path) {
                problems.push(e.to_string());
                continue;
            }
            if let Some(reason) = ignored_reason(path) {
                problems.push(format!("{path}: refused ({reason})"));
                continue;
            }
            let full = root.join(path);
            // The parent, where it exists, must resolve inside the folder.
            if let Some(parent) = nearest_existing(&full)
                && !std::fs::canonicalize(&parent).is_ok_and(|p| p.starts_with(&canonical_root))
            {
                problems.push(format!("{path}: outside the folder"));
                continue;
            }
            if full.exists() {
                problems.push(format!("{path}: already exists"));
                continue;
            }
            if !full.parent().is_some_and(Path::is_dir) {
                problems.push(format!(
                    "{path}: its folder does not exist (create the folder first)"
                ));
                continue;
            }
            changes.push(FileChange {
                target: ChangeTarget::NewFile { path: full },
                edits: vec![TextChange::chars(0..0, new_file.text.clone())],
            });
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        let mut evidence = plan.evidence.clone();
        evidence.extend(
            plan.conflicts
                .iter()
                .map(|c| format!("The model reports: {c}")),
        );
        Ok(EditProposal {
            title: title.to_owned(),
            source: ProposalSource::Ai(model.to_owned()),
            explanation: plan.explanation.clone(),
            evidence,
            changes,
        })
    }

    fn planned_change(
        &self,
        root: &Path,
        canonical_root: &Path,
        shared: &[(PathBuf, u64)],
        file: &ide_ai::edit::PlannedFile,
    ) -> Result<FileChange, String> {
        check_relative(&file.path).map_err(|e| e.to_string())?;
        if let Some(reason) = ignored_reason(&file.path) {
            return Err(format!("refused ({reason})"));
        }
        let requested = root.join(&file.path);
        let canonical = std::fs::canonicalize(&requested)
            .map_err(|_| "does not exist (use new_files for new files)".to_owned())?;
        if !canonical.starts_with(canonical_root) {
            return Err("outside the folder (or a link that leads outside it)".into());
        }
        let shown = canonical
            .strip_prefix(canonical_root)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        if let Some(reason) = ignored_reason(&shown) {
            return Err(format!("refused ({reason})"));
        }
        let Some(&(_, shared_revision)) = shared.iter().find(|(p, _)| *p == canonical) else {
            return Err("was not shared with the model, so it cannot be changed".into());
        };
        if file.revision.trim() != shared_revision.to_string() {
            return Err(format!(
                "the proposal names revision {} but revision {shared_revision} was shared",
                file.revision
            ));
        }
        let open = self.documents().find(|d| {
            std::fs::canonicalize(&d.path)
                .ok()
                .is_some_and(|p| p == canonical)
        });
        let (target, text) = match open {
            Some(doc) => {
                if doc.revision().0 != shared_revision {
                    return Err("changed since it was shared; ask again".into());
                }
                (
                    ChangeTarget::Document {
                        id: doc.id,
                        revision: Revision(shared_revision),
                    },
                    doc.text.text(),
                )
            }
            None => {
                let text = std::fs::read_to_string(&canonical)
                    .map_err(|e| format!("cannot be read: {e}"))?;
                if fingerprint(&text) != shared_revision {
                    return Err("changed on disk since it was shared; ask again".into());
                }
                (
                    ChangeTarget::File {
                        path: requested,
                        version: None,
                    },
                    text,
                )
            }
        };
        let starts = line_starts(&text);
        let mut edits = Vec::new();
        for edit in &file.edits {
            edits.push(line_edit(&starts, edit)?);
        }
        Ok(FileChange { target, edits })
    }
}

/// Char offsets of each line start, plus the end of the text.
fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    let mut chars = 0;
    for c in text.chars() {
        chars += 1;
        if c == '\n' {
            starts.push(chars);
        }
    }
    if *starts.last().expect("non-empty") != chars {
        starts.push(chars);
    }
    starts
}

fn line_edit(starts: &[usize], edit: &LineEdit) -> Result<TextChange, String> {
    // `starts` has one entry per line plus the end; lines are 1-based.
    let lines = starts.len() - 1;
    let first = usize::try_from(edit.start_line).unwrap_or(usize::MAX) - 1;
    let last = usize::try_from(edit.end_line).unwrap_or(usize::MAX);
    if first > lines || last > lines {
        return Err(format!(
            "lines {}..={} are outside the file ({lines} lines)",
            edit.start_line, edit.end_line
        ));
    }
    let range = starts[first]..starts[last.max(first)];
    Ok(TextChange::chars(range, edit.new_text.clone()).expecting(edit.old_text.clone()))
}

fn nearest_existing(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .skip(1)
        .find(|p| p.exists())
        .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_ranges_map_to_chars() {
        let text = "a\nbé\nc";
        let starts = line_starts(text);
        assert_eq!(starts, vec![0, 2, 5, 6]);
        let edit = |s, e, old: &str| LineEdit {
            start_line: s,
            end_line: e,
            old_text: old.into(),
            new_text: "x\n".into(),
        };
        let change = line_edit(&starts, &edit(2, 2, "bé\n")).unwrap();
        assert_eq!(change.range, crate::transaction::ChangeRange::Chars(2..5));
        assert_eq!(change.expected.as_deref(), Some("bé\n"));
        let insert = line_edit(&starts, &edit(2, 1, "")).unwrap();
        assert_eq!(insert.range, crate::transaction::ChangeRange::Chars(2..2));
        let last = line_edit(&starts, &edit(3, 3, "c")).unwrap();
        assert_eq!(last.range, crate::transaction::ChangeRange::Chars(5..6));
        assert!(line_edit(&starts, &edit(4, 9, "")).is_err());
    }
}
