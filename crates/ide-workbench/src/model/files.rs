//! File operations from the Explorer: duplicate, move to, copy to, with a
//! preview of the core's checked steps before anything runs, and the list
//! of recent operations with undo. The core plans, checks and runs every
//! operation (`Ide::preview_resources`, `apply_resources`,
//! `undo_resources`); this names places by [`Key`] and words what the core
//! reports with workspace-relative paths. A port of the WebView's
//! `fileOperation` calls and session-host `history.rs` (`file_operations`).

use std::path::Path;

use ide_core::Ide;
use ide_core::resources::{ResourceOp, ResourceTxnId, duplicate_name};
use ide_core::transaction::Conflict;

use super::explorer::Key;

/// Operations listed at most (newest first), as in the WebView.
pub const MAX_LISTED: usize = 20;
/// Steps of one operation shown at most.
pub const MAX_STEPS_SHOWN: usize = 50;
/// Conflicts shown at most.
pub const MAX_CONFLICTS_SHOWN: usize = 10;

/// What the user asked for: a title for the record and the core's steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub title: String,
    pub ops: Vec<ResourceOp>,
}

/// The place a user typed: `label/rel` when several folders are open,
/// else a path in the folder. `None` when it names no open folder or is
/// empty.
pub fn parse_place(ide: &Ide, text: &str) -> Option<Key> {
    let text = text.trim().trim_matches('/');
    if text.is_empty() {
        return None;
    }
    if ide.roots().len() > 1 {
        let (label, rel) = text.split_once('/').unwrap_or((text, ""));
        let root = ide.roots().iter().find(|r| r.label() == label)?;
        return Some(Key::new(root.id(), rel));
    }
    let root = ide.roots().first()?;
    Some(Key::new(root.id(), text))
}

/// How a place is shown and typed: `label/rel` with several folders.
pub fn place_text(ide: &Ide, key: &Key) -> String {
    if ide.roots().len() > 1
        && let Some(root) = ide.roots().iter().find(|r| r.id() == key.root)
    {
        return if key.rel.is_empty() {
            root.label().to_string()
        } else {
            format!("{}/{}", root.label(), key.rel)
        };
    }
    key.rel.clone()
}

fn name_of(key: &Key) -> &str {
    key.rel.rsplit('/').next().unwrap_or(&key.rel)
}

/// Duplicate a file or folder beside itself (`name copy.ext`).
pub fn duplicate(ide: &Ide, key: &Key) -> Result<Plan, String> {
    let from = key.to_local(ide).ok_or("that folder is no longer open")?;
    let to = duplicate_name(&from).ok_or("no free name for a copy")?;
    Ok(Plan {
        title: format!("Duplicate {}", name_of(key)),
        ops: vec![ResourceOp::Copy { from, to }],
    })
}

/// Move or copy a file or folder to the place the user typed.
pub fn transfer(ide: &Ide, key: &Key, target: &str, copy: bool) -> Result<Plan, String> {
    let from = key.to_local(ide).ok_or("that folder is no longer open")?;
    let to = parse_place(ide, target)
        .and_then(|k| k.to_local(ide))
        .ok_or("type a path in an open folder")?;
    Ok(Plan {
        title: format!(
            "{} {}",
            if copy { "Copy" } else { "Move" },
            place_text(ide, key)
        ),
        ops: vec![if copy {
            ResourceOp::Copy { from, to }
        } else {
            ResourceOp::Move { from, to }
        }],
    })
}

/// A local path the core reports, as the workbench shows it.
pub fn shown_path(ide: &Ide, path: &Path) -> String {
    Key::from_local(ide, path)
        .map(|k| place_text(ide, &k))
        .unwrap_or_else(|| path.display().to_string())
}

/// A step for display, with workspace-relative paths.
pub fn describe(ide: &Ide, op: &ResourceOp) -> String {
    let p = |path: &Path| shown_path(ide, path);
    match op {
        ResourceOp::CreateFile { path } => format!("Create file {}", p(path)),
        ResourceOp::CreateFolder { path } => format!("Create folder {}", p(path)),
        ResourceOp::Write { path, .. } => format!("Write {}", p(path)),
        ResourceOp::Move { from, to } => format!("Move {} to {}", p(from), p(to)),
        ResourceOp::Copy { from, to } => format!("Copy {} to {}", p(from), p(to)),
        ResourceOp::Delete { path, .. } => format!("Delete {}", p(path)),
    }
}

/// A core message with the folders' absolute paths made relative.
pub fn relative_message(ide: &Ide, message: &str) -> String {
    let mut out = message.to_owned();
    let multi = ide.roots().len() > 1;
    for root in ide.roots() {
        // `join("")` ends the folder's path with the system's separator.
        let prefix = root.root().join("").display().to_string();
        let replacement = if multi {
            format!("{}/", root.label())
        } else {
            String::new()
        };
        out = out.replace(&prefix, &replacement);
    }
    out
}

/// What the core will do, checked now, or why it refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Preview {
    Steps(Vec<String>),
    /// Unsaved changes in the way: the user may discard them (deletes).
    Unsaved(String),
    Refused(Vec<String>),
}

pub fn preview(ide: &Ide, plan: &Plan) -> Preview {
    match ide.preview_resources(&plan.ops) {
        Ok(steps) => Preview::Steps(
            steps
                .iter()
                .take(MAX_STEPS_SHOWN)
                .map(|s| {
                    let mut text = describe(ide, &s.op);
                    if s.documents > 0 {
                        text.push_str(&format!(
                            " ({} open document{})",
                            s.documents,
                            if s.documents == 1 { "" } else { "s" }
                        ));
                    }
                    text
                })
                .collect(),
        ),
        Err(conflicts) => conflict_preview(ide, &conflicts),
    }
}

fn conflict_preview(ide: &Ide, conflicts: &[Conflict]) -> Preview {
    if let [Conflict::Unsaved(name)] = conflicts {
        return Preview::Unsaved(name.clone());
    }
    Preview::Refused(
        conflicts
            .iter()
            .take(MAX_CONFLICTS_SHOWN)
            .map(|c| relative_message(ide, &c.to_string()))
            .collect(),
    )
}

/// Run a plan in the background. `Err` holds what the core refused.
pub fn run(ide: &mut Ide, plan: &Plan) -> Result<ResourceTxnId, Preview> {
    ide.apply_resources(&plan.title, &plan.ops, None)
        .map_err(|conflicts| conflict_preview(ide, &conflicts))
}

/// One recent operation, for the History view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub id: ResourceTxnId,
    pub title: String,
    pub steps: Vec<String>,
    pub completed: usize,
    /// "Step 2 of 3 failed: …" (partial failure).
    pub failed: Option<String>,
    pub running: bool,
    pub undone: bool,
    pub undoable: bool,
}

/// Recent file operations, newest first.
pub fn operations(ide: &Ide) -> Vec<Operation> {
    ide.resource_transactions()
        .iter()
        .rev()
        .take(MAX_LISTED)
        .map(|r| Operation {
            id: r.id,
            title: r.title.clone(),
            steps: r
                .ops
                .iter()
                .take(MAX_STEPS_SHOWN)
                .map(|op| describe(ide, op))
                .collect(),
            completed: r.completed,
            failed: r.failed.as_ref().map(|(index, message)| {
                format!(
                    "Step {} of {} failed: {}",
                    index + 1,
                    r.ops.len(),
                    relative_message(ide, message)
                )
            }),
            running: r.running,
            undone: r.undone,
            undoable: r.undoable(),
        })
        .collect()
}

/// Undo an operation; `Err` says why the core refused.
pub fn undo(ide: &mut Ide, id: ResourceTxnId) -> Result<(), String> {
    ide.undo_resources(id).map_err(|conflicts| {
        conflicts
            .iter()
            .take(MAX_CONFLICTS_SHOWN)
            .map(|c| relative_message(ide, &c.to_string()))
            .collect::<Vec<_>>()
            .join("; ")
    })
}
