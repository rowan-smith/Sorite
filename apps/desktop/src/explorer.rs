//! Workspace explorer.
//!
//! Expansion state is UI state and lives here, keyed by path so it survives
//! a tree reload. The tree is flattened into rows each frame (only through
//! expanded directories, which are read on first expansion) and only rows in
//! view are drawn, so large expanded trees stay cheap.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use eframe::egui::{self, RichText};
use ide_core::workspace::{FileTree, NodeId, NodeKind};

#[derive(Debug, Default)]
pub struct ExplorerState {
    pub expanded: HashSet<PathBuf>,
}

pub enum ExplorerAction {
    Open(PathBuf),
}

struct Row {
    id: NodeId,
    depth: usize,
}

fn flatten(tree: &mut FileTree, expanded: &HashSet<PathBuf>) -> Vec<Row> {
    let mut rows = Vec::new();
    let root_children = tree.node(tree.root()).children.clone().unwrap_or_default();
    let mut pending: Vec<Row> = root_children
        .into_iter()
        .rev()
        .map(|id| Row { id, depth: 0 })
        .collect();
    while let Some(row) = pending.pop() {
        let node = tree.node(row.id);
        if node.kind == NodeKind::Directory && expanded.contains(&node.path) {
            if node.children.is_none() {
                let _ = tree.expand(row.id); // errors are stored on the node
            }
            if let Some(children) = &tree.node(row.id).children {
                pending.extend(children.iter().rev().map(|id| Row {
                    id: *id,
                    depth: row.depth + 1,
                }));
            }
        }
        rows.push(row);
    }
    rows
}

pub fn show(
    ui: &mut egui::Ui,
    tree: &mut FileTree,
    state: &mut ExplorerState,
    active: Option<&Path>,
    dirty: &HashSet<PathBuf>,
) -> Vec<ExplorerAction> {
    let mut actions = Vec::new();
    let rows = flatten(tree, &state.expanded);
    let row_height = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
    let mut toggle = None;
    egui::ScrollArea::vertical()
        .id_salt("explorer")
        .auto_shrink(false)
        .show_rows(ui, row_height, rows.len(), |ui, range| {
            for row in &rows[range] {
                let node = tree.node(row.id);
                ui.horizontal(|ui| {
                    ui.add_space(row.depth as f32 * 14.0);
                    match node.kind {
                        NodeKind::Directory => {
                            let open = state.expanded.contains(&node.path);
                            let arrow = if open { "▾" } else { "▸" };
                            let mut label = format!("{arrow} {}", node.name);
                            if node.is_symlink {
                                label.push_str(" ↪");
                            }
                            if ui.selectable_label(false, label).clicked() {
                                toggle = Some(node.path.clone());
                            }
                            if let Some(error) = &node.error {
                                ui.label(
                                    RichText::new(error)
                                        .small()
                                        .color(ui.visuals().warn_fg_color),
                                );
                            } else if node.omitted > 0 && open {
                                ui.label(
                                    RichText::new(format!("{} entries not shown", node.omitted))
                                        .small()
                                        .weak(),
                                );
                            }
                        }
                        NodeKind::File => {
                            let is_active = active == Some(node.path.as_path());
                            let mut label = format!("  {}", node.name);
                            if dirty.contains(&node.path) {
                                label.push_str(" ●");
                            }
                            if ui.selectable_label(is_active, label).clicked() {
                                actions.push(ExplorerAction::Open(node.path.clone()));
                            }
                        }
                    }
                });
            }
        });
    if let Some(path) = toggle
        && !state.expanded.remove(&path)
    {
        state.expanded.insert(path);
    }
    actions
}
