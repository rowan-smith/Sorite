//! The application menu's structure (UI-005), shared by every surface that
//! shows it: the toolbar's in-window menu on every platform and the native
//! macOS menu bar (UI-008 owner decision, `muda`). Both take titles from
//! the command registry, shortcuts from the key map and enablement from
//! the command's contexts, and run the chosen command through the one
//! command path; neither keeps a list of its own.

use ide_core::Ide;
use ide_core::commands::ids;
use ide_core::keybindings::Keymap;

use super::commands::{Scene, enabled_in};
use super::keymap::shortcut_label;
use crate::keys::Platform;

/// One entry of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    /// A registered command; left out when the registry lacks it.
    Command(&'static str),
    Separator,
    Submenu(&'static str, Vec<Node>),
    /// Recently opened folders (the layouts' list).
    RecentProjects,
    /// Every view this window can show, as a check item each.
    Views,
    /// The themes, as radio items.
    Themes,
    /// The Development Environment dialog (a frontend surface).
    DevEnvironment,
    /// AI on or off, when AI is configured.
    AiEnabled,
    /// Read the workspace folders again.
    RefreshExplorer,
}

use Node::{Command as C, Separator as S, Submenu as M};

/// The application menu: the everyday file and project commands first,
/// then every menu of the workbench, then shortcuts, settings and exit.
pub fn structure() -> Vec<Node> {
    vec![
        C(ids::NEW_FILE),
        C(ids::OPEN_FOLDER),
        C("workspace.openFile"),
        M("Recent Projects", vec![Node::RecentProjects]),
        S,
        C(ids::SAVE),
        C(ids::SAVE_ALL),
        S,
        M(
            "File",
            vec![
                C(ids::NEW_FILE),
                C(ids::OPEN_FOLDER),
                S,
                C(ids::SAVE),
                C(ids::SAVE_AS),
                C(ids::SAVE_ALL),
                S,
                C(ids::RENAME_FILE),
                C(ids::DELETE_FILE),
                C(ids::RECOVER),
                S,
                C(ids::CLOSE),
            ],
        ),
        M(
            "Edit",
            vec![
                C(ids::UNDO),
                C(ids::REDO),
                C(ids::UNDO_TRANSACTION),
                S,
                C(ids::FIND),
                C(ids::REPLACE),
                C(ids::FIND_IN_FILES),
                S,
                C(ids::SELECT_ALL),
            ],
        ),
        M(
            "Go",
            vec![
                C(ids::QUICK_OPEN),
                C("go.workspaceSymbol"),
                C(ids::GO_TO_LINE),
                C(ids::GOTO_DEFINITION),
                C(ids::FIND_REFERENCES),
                C(ids::NEXT_TAB),
                C(ids::PREVIOUS_TAB),
            ],
        ),
        M(
            "View",
            vec![
                C(ids::COMMAND_PALETTE),
                S,
                Node::Views,
                S,
                C("view.toggleLeftSideBar"),
                C("view.toggleRightSideBar"),
                C("view.togglePanel"),
                C("view.distractionFree"),
                C("view.resetLayout"),
                S,
                C("view.splitEditor"),
                C("view.togglePinEditor"),
                C("view.reopenClosedEditor"),
                S,
                C(ids::TOGGLE_THEME),
                M("Theme", vec![Node::Themes]),
                C(ids::MANAGE_EXTENSIONS),
                Node::DevEnvironment,
                Node::AiEnabled,
            ],
        ),
        M(
            "Workspace",
            vec![
                C(ids::TRUST_WORKSPACE),
                C(ids::RESTRICT_WORKSPACE),
                C(ids::ALLOW_SHARING),
                C(ids::DENY_SHARING),
                C(ids::RESTART_SERVERS),
                Node::RefreshExplorer,
            ],
        ),
        M(
            "Run",
            vec![
                C(ids::RUN_SELECTED),
                C(ids::RUN_RERUN),
                C(ids::RUN_STOP),
                S,
                C(ids::RUN_TASK),
                C(ids::BUILD_TASK),
                C(ids::TEST_TASK),
                C(ids::CONFIGURE_TASKS),
                C(ids::TOGGLE_TASKS),
                S,
                C(ids::DEBUG_START),
                C(ids::DEBUG_PAUSE),
                C(ids::DEBUG_STEP_OVER),
                C(ids::DEBUG_STEP_INTO),
                C(ids::DEBUG_STEP_OUT),
                C(ids::DEBUG_STOP),
                C(ids::TOGGLE_BREAKPOINT),
                C(ids::TOGGLE_DEBUG),
                S,
                C(ids::NEW_TERMINAL),
            ],
        ),
        M(
            "Code",
            vec![
                C(ids::TRIGGER_SUGGEST),
                C(ids::SIGNATURE_HELP),
                C(ids::SHOW_HOVER),
                S,
                C(ids::GOTO_DEFINITION),
                C(ids::FIND_REFERENCES),
                C(ids::RENAME_SYMBOL),
                C(ids::QUICK_FIX),
                C(ids::FORMAT_DOCUMENT),
            ],
        ),
        M(
            "AI",
            vec![
                C(ids::AI_CHAT),
                C(ids::AI_EDIT_SELECTION),
                C(ids::AI_INLINE_SUGGEST),
                C(ids::AI_ALLOW_INLINE),
                C(ids::AI_STOP_INLINE),
                S,
                C(ids::EXPLAIN_SELECTION),
                C(ids::AI_EXPLAIN_SYMBOL),
                C(ids::AI_EXPLAIN_DIAGNOSTIC),
                C(ids::AI_SUGGEST_FIX),
                C(ids::AI_GENERATE_TESTS),
                C(ids::AI_REVIEW_CHANGES),
                C(ids::AI_EXPLAIN_BUILD_FAILURE),
                C(ids::AI_EXPLAIN_TEST_FAILURE),
                S,
                C(ids::AI_EXPLAIN_DEBUGGER),
                C(ids::AI_EXPLAIN_PREDICTION),
                C(ids::AI_DEBUG_FIX),
                C(ids::AI_ALLOW_DEBUGGER),
                C(ids::AI_STOP_DEBUGGER),
                S,
                C(ids::AI_AGENT),
            ],
        ),
        S,
        C("app.keyboardShortcuts"),
        C("app.openSettings"),
        S,
        C("app.restart"),
        C("app.exit"),
    ]
}

/// A command entry as a surface shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub title: String,
    /// The key map's chord for this platform, written as it writes it.
    pub shortcut: Option<String>,
    /// The command's contexts hold here (trust is judged by the core when
    /// it runs, with a reason).
    pub enabled: bool,
}

/// How `id` is shown, or `None` when no such command is registered (the
/// entry is left out).
pub fn shown(
    ide: &Ide,
    keymap: &Keymap,
    platform: Platform,
    scene: &Scene,
    id: &str,
) -> Option<Shown> {
    let command = ide.commands().get(id)?;
    Some(Shown {
        title: command.title.clone(),
        shortcut: shortcut_label(keymap, id, platform),
        enabled: enabled_in(command, scene),
    })
}

/// Every command id the menu names, once each, in order.
pub fn command_ids() -> Vec<&'static str> {
    fn walk(nodes: &[Node], out: &mut Vec<&'static str>) {
        for n in nodes {
            match n {
                Node::Command(id) if !out.contains(id) => out.push(id),
                Node::Submenu(_, items) => walk(items, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&structure(), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_a_registered_command_or_a_frontend_surface() {
        let dir = std::env::temp_dir().join(format!("nf-app-menu-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(dir.join("config")),
        ));
        crate::model::shell::register_commands(&mut ide);
        let missing: Vec<_> = command_ids()
            .into_iter()
            .filter(|id| ide.commands().get(id).is_none())
            .collect();
        assert!(missing.is_empty(), "not registered: {missing:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
