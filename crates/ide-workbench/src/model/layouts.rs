//! The layout of the open workspace, stored per workspace through the
//! core's `WorkbenchState` (bounded, clamped, damaged files give
//! defaults). The native app passes the core's `workbench.toml`
//! (`ConfigPaths::workbench_state`), the same file and view ids the WebView
//! workbench uses, so a layout carries over between the two.

use std::path::{Path, PathBuf};

use ide_core::config::{WorkbenchLayout, WorkbenchState};

#[derive(Debug)]
pub struct Layouts {
    file: PathBuf,
    state: WorkbenchState,
    root: Option<PathBuf>,
    /// The layout in use; change it freely, then [`Layouts::save`].
    pub layout: WorkbenchLayout,
    /// What is on disk for this workspace.
    stored: WorkbenchLayout,
    /// Times written to disk.
    pub saves: u64,
    /// Why the stored layouts were not used (a damaged or unreadable
    /// file): the host shows it once. Defaults are in use.
    pub damaged: Option<String>,
}

impl Layouts {
    /// Load the stored state and the layout of `root` (or the global one).
    pub fn load(file: &Path, root: Option<&Path>) -> Self {
        let (state, damaged) = WorkbenchState::load_checked(file);
        let layout = native_first(state.layout_for(root));
        Self {
            file: file.to_owned(),
            state,
            root: root.map(Path::to_owned),
            stored: layout.clone(),
            layout,
            saves: 0,
            damaged,
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Folders opened recently, most recent first (bounded by the core),
    /// shared with the WebView workbench.
    pub fn recent(&self) -> &[PathBuf] {
        &self.state.recent
    }

    /// Write the layout if it changed since it was loaded or saved. Errors
    /// are returned for a notice; the layout stays in use.
    pub fn save(&mut self) -> std::io::Result<bool> {
        let layout = self.layout.clone().clamped();
        if layout == self.stored {
            self.layout = layout;
            return Ok(false);
        }
        self.layout = layout.clone();
        self.stored = layout.clone();
        let root = self.root.as_deref();
        self.state
            .change(&self.file, |state| state.set_layout(root, layout))
            .map_err(|e| std::io::Error::other(e.to_string()))?;
        self.saves += 1;
        Ok(true)
    }

    /// Another workspace opened: keep this one's layout, then use the new
    /// one's own (or the global one).
    pub fn switch(&mut self, root: Option<&Path>) -> std::io::Result<()> {
        self.save()?;
        self.root = root.map(Path::to_owned);
        self.layout = native_first(self.state.layout_for(root));
        self.stored = self.layout.clone();
        if let Some(root) = root
            && self.state.recent.first().map(PathBuf::as_path) != Some(root)
        {
            self.state
                .change(&self.file, |state| state.remember_folder(root))
                .map_err(|e| std::io::Error::other(e.to_string()))?;
        }
        Ok(())
    }
}

/// A layout nobody has changed yet (still the core's default) starts as
/// the native shell's default; any other is kept as stored.
fn native_first(mut layout: WorkbenchLayout) -> WorkbenchLayout {
    if layout == WorkbenchLayout::default() {
        crate::model::views::native_default()
    } else {
        crate::model::views::migrate_retired_views(&mut layout);
        layout
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::views::{Dock, dock_of, move_view};

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nf-layouts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn layout_survives_a_restart_and_is_kept_per_workspace() {
        let dir = temp("restart");
        let file = dir.join("workbench.toml");
        let a = dir.join("a");
        let b = dir.join("b");
        let mut l = Layouts::load(&file, Some(&a));
        move_view(&mut l.layout, "explorer", Dock::Right);
        l.layout.sidebar_width = 5;
        assert!(l.save().unwrap());
        assert_eq!(l.layout.sidebar_width, 120, "clamped");
        assert!(!l.save().unwrap(), "unchanged: not written again");
        l.switch(Some(&b)).unwrap();
        assert_eq!(
            dock_of(&l.layout, "explorer"),
            Dock::Right,
            "new folder starts from the last layout"
        );
        move_view(&mut l.layout, "explorer", Dock::Left);
        l.save().unwrap();

        let again = Layouts::load(&file, Some(&a));
        assert_eq!(dock_of(&again.layout, "explorer"), Dock::Right);
        let other = Layouts::load(&file, Some(&b));
        assert_eq!(dock_of(&other.layout, "explorer"), Dock::Left);
        assert_eq!(
            other.recent(),
            std::slice::from_ref(&b),
            "the opened folder is recent"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P4-040: a window that started earlier wrote its whole copy of the
    /// file, without what another window had stored since.
    #[test]
    fn two_windows_keep_each_others_layouts() {
        let dir = temp("windows");
        let file = dir.join("workbench.toml");
        let (a, b) = (dir.join("a"), dir.join("b"));
        let mut first = Layouts::load(&file, Some(&a));
        let mut second = Layouts::load(&file, Some(&b));
        second.layout.sidebar_width = 400;
        assert!(second.save().unwrap());
        first.layout.sidebar_width = 300;
        assert!(first.save().unwrap());

        let width = |root: &Path| Layouts::load(&file, Some(root)).layout.sidebar_width;
        assert_eq!((width(&a), width(&b)), (300, 400));
        assert!(!file.with_extension("lock").exists());

        // The recent folders of both are kept as well.
        first.switch(Some(&dir.join("c"))).unwrap();
        second.switch(Some(&dir.join("d"))).unwrap();
        let recent = Layouts::load(&file, None);
        assert_eq!(recent.recent(), [dir.join("d"), dir.join("c")]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_file_gives_defaults() {
        let dir = temp("damaged");
        let file = dir.join("workbench.toml");
        std::fs::write(&file, "sidebar_visible = [[[").unwrap();
        let l = Layouts::load(&file, None);
        assert_eq!(l.layout, crate::model::views::native_default());
        assert!(l.damaged.is_some(), "the host says so");
        let fresh = Layouts::load(&dir.join("missing.toml"), None);
        assert_eq!(fresh.damaged, None, "a missing file is not damage");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
