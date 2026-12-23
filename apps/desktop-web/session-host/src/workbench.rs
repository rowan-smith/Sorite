//! Workbench state between sessions: the layout of the panels and the
//! recently opened folders (`ide_core::config::WorkbenchState`, stored in
//! `workbench.toml` next to the user's settings).
//!
//! The frontend reads and saves the layout. It can reopen a recent folder
//! only by its place in the host's own list, never by naming a path: a
//! folder the core reads is either chosen in the native chooser or one
//! the user opened before.

use std::collections::BTreeMap;
use std::path::Path;

use ide_core::config::WorkbenchLayout;
use serde::{Deserialize, Serialize};

use crate::owner::{Owner, WorkspaceSwitch};
use crate::protocol::BridgeError;

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireLayout {
    pub sidebar_visible: bool,
    pub sidebar_width: u32,
    pub panel_visible: bool,
    pub panel_height: u32,
    /// The left sidebar's view.
    pub activity: String,
    pub right_visible: bool,
    pub right_width: u32,
    pub right_activity: String,
    pub panel_activity: String,
    /// Views moved from their default place: id → `left`, `right`, `bottom`.
    pub docks: BTreeMap<String, String>,
    /// View ids in the user's order.
    pub order: Vec<String>,
    /// Distraction-free.
    pub zen: bool,
}

impl From<WorkbenchLayout> for WireLayout {
    fn from(l: WorkbenchLayout) -> Self {
        Self {
            sidebar_visible: l.sidebar_visible,
            sidebar_width: l.sidebar_width,
            panel_visible: l.panel_visible,
            panel_height: l.panel_height,
            activity: l.activity,
            right_visible: l.right_visible,
            right_width: l.right_width,
            right_activity: l.right_activity,
            panel_activity: l.panel_activity,
            docks: l.docks,
            order: l.order,
            zen: l.zen,
        }
    }
}

impl From<WireLayout> for WorkbenchLayout {
    fn from(l: WireLayout) -> Self {
        Self {
            sidebar_visible: l.sidebar_visible,
            sidebar_width: l.sidebar_width,
            panel_visible: l.panel_visible,
            panel_height: l.panel_height,
            activity: l.activity,
            right_visible: l.right_visible,
            right_width: l.right_width,
            right_activity: l.right_activity,
            panel_activity: l.panel_activity,
            docks: l.docks,
            order: l.order,
            // The WebView does not edit activity-bar choices; save_layout
            // keeps the stored ones.
            bar: Default::default(),
            options: Default::default(),
            zen: l.zen,
            // Nor the native toolbar's own items: kept the same way.
            toolbar: Default::default(),
        }
    }
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RecentFolder {
    pub name: String,
    /// For display only; reopen with the index.
    pub path: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkbenchInfo {
    pub layout: WireLayout,
    /// Most recent first.
    pub recent: Vec<RecentFolder>,
    /// The user's `[editor]` settings.
    pub editor: WireEditorSettings,
}

/// Typing and completion settings (`ide_core::config::EditorSettings`).
/// The core owns the typing rules; the editor applies them locally.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireEditorSettings {
    pub auto_indent: bool,
    pub auto_close: bool,
    pub auto_completion: bool,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub completion_delay_ms: u64,
    pub indent_guides: bool,
}

impl Owner {
    pub fn workbench_info(&self) -> WorkbenchInfo {
        WorkbenchInfo {
            layout: self
                .workbench
                .layout_for(self.workspace_root().as_deref())
                .into(),
            recent: self
                .workbench
                .recent
                .iter()
                .map(|p| RecentFolder {
                    name: p.file_name().map_or_else(
                        || p.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    ),
                    path: p.display().to_string(),
                })
                .collect(),
            editor: {
                let e = self.ide.settings().editor;
                WireEditorSettings {
                    auto_indent: e.auto_indent,
                    auto_close: e.auto_close_brackets,
                    auto_completion: e.auto_completion,
                    completion_delay_ms: e.completion_delay_ms.min(2000),
                    indent_guides: e.indent_guides,
                }
            },
        }
    }

    /// Store the layout (sizes are clamped to usable bounds) as the global
    /// one and as the open workspace's own.
    pub fn save_layout(&mut self, layout: WireLayout) -> Result<WireLayout, BridgeError> {
        let root = self.workspace_root();
        let mut layout = WorkbenchLayout::from(layout);
        // Keep the activity-bar choices and view options the native
        // workbench stored.
        let stored = self.workbench.layout_for(root.as_deref());
        layout.bar = stored.bar;
        layout.options = stored.options;
        layout.toolbar = stored.toolbar;
        self.workbench.set_layout(root.as_deref(), layout);
        self.save_workbench()?;
        Ok(self.workbench.layout.clone().into())
    }

    /// Reopen the `index`th recent folder (as listed by `workbench_info`).
    pub fn open_recent(
        &mut self,
        index: usize,
        force: bool,
    ) -> Result<WorkspaceSwitch, BridgeError> {
        let folder = self
            .workbench
            .recent
            .get(index)
            .cloned()
            .ok_or_else(|| BridgeError::NotFound("recent folder".into()))?;
        self.switch_workspace(&folder, force)
    }

    /// Note a folder that was opened (startup or switch).
    pub(crate) fn remember_folder(&mut self, root: &Path) {
        self.workbench.remember_folder(root);
        if let Err(err) = self.save_workbench() {
            self.emit(crate::protocol::Event::Notice {
                level: crate::protocol::NoticeLevel::Warning,
                text: format!("could not remember the folder: {err}"),
            });
        }
    }

    fn save_workbench(&self) -> Result<(), BridgeError> {
        self.workbench
            .save(&self.config.workbench_state())
            .map_err(|e| BridgeError::Refused(e.to_string()))
    }
}
