//! The global toolbar (UI-005, unified UI U5): which items it has, the
//! command behind each, and which give way first in a narrow window.
//!
//! Left to right: the Sorite mark, the application menu, the project
//! selector, the branch selector, Search Everywhere, the run target
//! selector, Run, Debug, Stop and Restart while something runs, and
//! Settings. An item is present only when what it acts on exists: no
//! project selector without a workspace, no branch selector without a
//! repository, no run controls without a workspace.

/// A toolbar item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Mark,
    Menu,
    Project,
    Branch,
    Search,
    Target,
    Run,
    Debug,
    Stop,
    Restart,
    Settings,
}

/// One item: its slot, the registered command it runs (popups open from
/// their command too, so a key or the palette opens them), and its
/// priority (higher stays longer when the toolbar is narrow).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Entry {
    pub slot: Slot,
    pub command: &'static str,
    pub priority: u8,
}

/// What decides which items exist.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    pub workspace: bool,
    pub repository: bool,
    /// A task run or a debug session is live: Stop is shown.
    pub running: bool,
    /// What runs can be restarted (a task run).
    pub restartable: bool,
    /// The workspace has run configurations: the selector picks one and
    /// Run and Debug start it (Phase 3 018); without any, the selector
    /// lists the tasks the language modules found (UI-005).
    pub configurations: bool,
}

/// Commands that open the toolbar's popups.
pub const MENU: &str = "app.menu";
pub const PROJECTS: &str = "workspace.selectProject";
pub const BRANCHES: &str = "vcs.branches";
pub const SETTINGS: &str = "app.settings";

/// The items, left to right.
pub fn entries(state: State) -> Vec<Entry> {
    let e = |slot, command, priority| Entry {
        slot,
        command,
        priority,
    };
    let mut out = vec![e(Slot::Mark, MENU, 2), e(Slot::Menu, MENU, 10)];
    if state.workspace {
        out.push(e(Slot::Project, PROJECTS, 6));
    }
    if state.repository {
        out.push(e(Slot::Branch, BRANCHES, 4));
    }
    out.push(e(Slot::Search, "search.everywhere", 7));
    if state.workspace {
        use ide_core::commands::ids;
        let (select, debug) = if state.configurations {
            (ids::SELECT_CONFIGURATION, ids::DEBUG_SELECTED)
        } else {
            ("run.selectTarget", ids::DEBUG_START)
        };
        out.push(e(Slot::Target, select, 5));
        out.push(e(Slot::Run, ids::RUN_SELECTED, 9));
        out.push(e(Slot::Debug, debug, 9));
        if state.running {
            out.push(e(Slot::Stop, ide_core::commands::ids::RUN_STOP, 9));
        }
        if state.restartable {
            out.push(e(Slot::Restart, ide_core::commands::ids::RUN_RERUN, 3));
        }
    }
    out.push(e(Slot::Settings, SETTINGS, 8));
    out
}

/// The person's own toolbar items (P4-023): registered commands kept in
/// the layout (`WorkbenchLayout::toolbar`), after the toolbar's own items.
pub mod custom {
    use ide_core::config::{MAX_TOOLBAR_ITEMS, WorkbenchLayout};

    /// Add `id` at the end; false when it is there already or the list is
    /// full.
    pub fn add(layout: &mut WorkbenchLayout, id: &str) -> bool {
        if layout.toolbar.iter().any(|c| c == id) || layout.toolbar.len() >= MAX_TOOLBAR_ITEMS {
            return false;
        }
        layout.toolbar.push(id.to_owned());
        true
    }

    pub fn remove(layout: &mut WorkbenchLayout, index: usize) {
        if index < layout.toolbar.len() {
            layout.toolbar.remove(index);
        }
    }

    /// Move item `index` one place earlier (`-1`) or later (`1`).
    pub fn shift(layout: &mut WorkbenchLayout, index: usize, by: isize) {
        let to = index as isize + by;
        if index < layout.toolbar.len() && (0..layout.toolbar.len() as isize).contains(&to) {
            layout.toolbar.swap(index, to as usize);
        }
    }

    /// Back to no items of the person's own.
    pub fn reset(layout: &mut WorkbenchLayout) {
        layout.toolbar.clear();
    }

    /// Split the kept items into those `known` accepts and those it does
    /// not (removed, or their extension is off), in order.
    pub fn resolve(
        layout: &WorkbenchLayout,
        known: impl Fn(&str) -> bool,
    ) -> (Vec<String>, Vec<String>) {
        layout.toolbar.iter().cloned().partition(|id| known(id))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_persons_items_add_move_remove_and_reset() {
        use ide_core::config::{MAX_TOOLBAR_ITEMS, WorkbenchLayout};
        let mut l = WorkbenchLayout::default();
        assert!(custom::add(&mut l, "file.save"));
        assert!(custom::add(&mut l, "edit.format"));
        assert!(!custom::add(&mut l, "file.save"), "no duplicates");
        custom::shift(&mut l, 1, -1);
        assert_eq!(l.toolbar, ["edit.format", "file.save"]);
        custom::shift(&mut l, 0, -1);
        custom::shift(&mut l, 1, 1);
        assert_eq!(l.toolbar, ["edit.format", "file.save"], "ends stay put");
        let (ok, gone) = custom::resolve(&l, |id| id == "file.save");
        assert_eq!(
            (ok, gone),
            (vec!["file.save".to_owned()], vec!["edit.format".to_owned()])
        );
        custom::remove(&mut l, 0);
        assert_eq!(l.toolbar, ["file.save"]);
        for i in 0..20 {
            custom::add(&mut l, &format!("c.{i}"));
        }
        assert_eq!(l.toolbar.len(), MAX_TOOLBAR_ITEMS);
        custom::reset(&mut l);
        assert!(l.toolbar.is_empty());
        // Reset Layout clears them too.
        custom::add(&mut l, "file.save");
        crate::model::views::reset_layout(&mut l);
        assert!(l.toolbar.is_empty());
    }

    use super::*;
    use crate::model::components::{Fit, overflow};

    fn slots(state: State) -> Vec<Slot> {
        entries(state).iter().map(|e| e.slot).collect()
    }

    #[test]
    fn items_exist_only_for_what_they_act_on() {
        use Slot::*;
        assert_eq!(slots(State::default()), [Mark, Menu, Search, Settings]);
        let ws = State {
            workspace: true,
            ..State::default()
        };
        assert_eq!(
            slots(ws),
            [Mark, Menu, Project, Search, Target, Run, Debug, Settings]
        );
        let all = State {
            workspace: true,
            repository: true,
            running: true,
            restartable: true,
            configurations: false,
        };
        assert_eq!(
            slots(all),
            [
                Mark, Menu, Project, Branch, Search, Target, Run, Debug, Stop, Restart, Settings
            ]
        );
    }

    #[test]
    fn with_configurations_the_selector_and_debug_act_on_them() {
        use ide_core::commands::ids;
        let command = |configurations, slot| {
            entries(State {
                workspace: true,
                configurations,
                ..State::default()
            })
            .into_iter()
            .find(|e| e.slot == slot)
            .unwrap()
            .command
        };
        assert_eq!(command(false, Slot::Target), "run.selectTarget");
        assert_eq!(command(false, Slot::Debug), ids::DEBUG_START);
        assert_eq!(command(true, Slot::Target), ids::SELECT_CONFIGURATION);
        assert_eq!(command(true, Slot::Debug), ids::DEBUG_SELECTED);
        assert_eq!(command(true, Slot::Run), ids::RUN_SELECTED);
    }

    #[test]
    fn a_narrow_toolbar_keeps_the_menu_and_run_controls_longest() {
        let items = entries(State {
            workspace: true,
            repository: true,
            running: true,
            restartable: true,
            configurations: false,
        });
        let fits: Vec<Fit> = items
            .iter()
            .map(|e| Fit {
                width: 40.0,
                priority: e.priority,
            })
            .collect();
        let shown = |w: f32| -> Vec<Slot> {
            overflow(&fits, w, 4.0, 40.0)
                .shown
                .into_iter()
                .map(|i| items[i].slot)
                .collect()
        };
        assert_eq!(shown(1000.0).len(), items.len());
        assert_eq!(
            shown(4.0 * 44.0 + 40.0 + 4.0),
            [Slot::Menu, Slot::Run, Slot::Debug, Slot::Stop]
        );
    }

    #[test]
    fn every_command_is_registered() {
        let mut ide = ide_core::Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(
                std::env::temp_dir().join(format!("nf-toolbar-{}", std::process::id())),
            ),
        ));
        crate::model::shell::register_commands(&mut ide);
        for configurations in [false, true] {
            for e in entries(State {
                workspace: true,
                repository: true,
                running: true,
                restartable: true,
                configurations,
            }) {
                assert!(ide.commands().get(e.command).is_some(), "{}", e.command);
            }
        }
    }
}
