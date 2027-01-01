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
                C(ids::REDO_TRANSACTION),
                C(ids::SAVE_TRANSACTION),
                S,
                C(ids::FIND),
                C(ids::REPLACE),
                C(ids::FIND_IN_FILES),
                S,
                C(ids::SELECT_ALL),
                S,
                C("editor.moveLineUp"),
                C("editor.moveLineDown"),
                C("editor.copyLineUp"),
                C("editor.duplicateLine"),
                C("editor.deleteLine"),
                C("editor.surroundWith"),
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
                C(ids::GO_TO_TEST),
                C(ids::SWITCH_SOURCE_HEADER),
                C(ids::SHOW_INCLUDES),
                C(ids::INCOMING_CALLS),
                C(ids::SUBTYPES),
                C(ids::RELATED_SYMBOLS),
                C(ids::CROSS_LANGUAGE),
                C(ids::GO_BACK),
                C(ids::GO_FORWARD),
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
                C("view.customizeToolbar"),
                S,
                C("view.splitEditor"),
                C("view.togglePinEditor"),
                C("view.reopenClosedEditor"),
                C("markdown.preview"),
                S,
                C("view.toggleStickyScroll"),
                M(
                    "Folding",
                    vec![
                        C("editor.fold"),
                        C("editor.unfold"),
                        C("editor.foldAll"),
                        C("editor.unfoldAll"),
                        C("editor.foldComments"),
                        C("editor.foldImports"),
                        C("editor.foldRegions"),
                    ],
                ),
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
                C(ids::CHOOSE_BUILD_TASK),
                C(ids::CHOOSE_TEST_TASK),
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
                C("sorite.ai.newConversation"),
                C("sorite.ai.showSessions"),
                C("sorite.ai.showAgents"),
                S,
                C("sorite.ai.manageGuidance"),
                C("sorite.ai.showCapabilities"),
                C("sorite.ai.showConnections"),
            ],
        ),
        S,
        C("app.keyboardShortcuts"),
        C("app.openSettings"),
        S,
        C("app.togglePowerSave"),
        C("app.invalidateCaches"),
        C("app.createProblemReport"),
        C("app.restart"),
        C("app.exit"),
    ]
}

/// The editor's context menu (NF-014): every registered command listed in
/// the `editorContext` menu (built-ins, extensions' contributions and the
/// native shell's), as the WebView workbench lists them. Grouped by
/// category in the order the registry first lists each; `None` is a
/// separator between groups. Shown like the application menu's entries
/// (`shown`).
pub fn editor_context(ide: &Ide) -> Vec<Option<String>> {
    use ide_core::commands::MenuLocation;
    let mut groups: Vec<(&str, Vec<String>)> = Vec::new();
    for c in ide.commands().iter() {
        if !c.meta.menus.contains(&MenuLocation::EditorContext) {
            continue;
        }
        let category = c.meta.category.as_str();
        match groups.iter_mut().find(|(g, _)| *g == category) {
            Some((_, ids)) => ids.push(c.id.clone()),
            None => groups.push((category, vec![c.id.clone()])),
        }
    }
    let mut out = Vec::new();
    for (i, (_, ids)) in groups.into_iter().enumerate() {
        if i > 0 {
            out.push(None);
        }
        out.extend(ids.into_iter().map(Some));
    }
    out
}

/// [`editor_context`] for document `doc`: the refactoring catalogue's
/// commands form their own Refactor group and appear only where the
/// document's language provider can perform them (P4-014; U19).
pub fn editor_context_for(
    ide: &Ide,
    doc: Option<ide_core::documents::DocumentId>,
) -> Vec<Option<String>> {
    // Rename Symbol and Organize Imports keep their places and are judged
    // by the core when run (they work with any server that offers them);
    // the operations added with the catalogue are listed only when available.
    let filtered = |id: &str| {
        id != ide_core::commands::ids::RENAME_SYMBOL
            && id != ide_core::commands::ids::ORGANIZE_IMPORTS
            && ide_core::commands::refactor_op_of(id).is_some()
    };
    let offered = |id: &str| match (ide_core::commands::refactor_op_of(id), doc) {
        (None, _) => true,
        (Some(ide_core::languages::refactoring::RefactorOp::MoveFile), Some(doc)) => ide
            .document(doc)
            .is_some_and(|d| !d.untitled && ide.file_move_availability(&d.path).is_ok()),
        (Some(op), Some(doc)) => ide.refactor_availability(doc, op).available(),
        (Some(_), None) => false,
    };
    let mut plain: Vec<Option<String>> = Vec::new();
    let mut refactor: Vec<Option<String>> = Vec::new();
    // Server-specific requests are listed only where the server answers them.
    let extension = |id: &str| {
        matches!(
            id,
            ide_core::commands::ids::EXPAND_MACRO
                | ide_core::commands::ids::INSPECT_QUERIES
                | ide_core::commands::ids::SWITCH_SOURCE_HEADER
                | ide_core::commands::ids::SHOW_INCLUDES
        )
    };
    for entry in editor_context(ide) {
        match entry {
            Some(id) if extension(&id) => {
                if doc.is_some_and(|d| ide.server_extension_available(d, &id)) {
                    plain.push(Some(id));
                }
            }
            // Only where there is something to open.
            Some(id) if id == ide_core::regex_play::OPEN => {
                let at = doc.and_then(|d| Some((d, ide.document(d)?.selection.head)));
                if at.is_some_and(|(doc, at)| ide.may_be_regex(doc, at)) {
                    plain.push(Some(id));
                }
            }
            Some(id) if id == ide_core::schedules::OPEN => {
                if doc.is_some_and(|d| ide.has_schedule(d)) {
                    plain.push(Some(id));
                }
            }
            Some(id) if filtered(&id) => {
                if offered(&id) {
                    refactor.push(Some(id));
                }
            }
            other => plain.push(other),
        }
    }
    // Drop separators left doubled or at the ends.
    let mut out: Vec<Option<String>> = Vec::new();
    for entry in plain {
        if entry.is_none() && out.last().is_none_or(|l: &Option<String>| l.is_none()) {
            continue;
        }
        out.push(entry);
    }
    while out.last().is_some_and(|l| l.is_none()) {
        out.pop();
    }
    if !refactor.is_empty() {
        out.push(None);
        out.extend(refactor);
    }
    out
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
    /// A check item's state (Power Save Mode).
    pub checked: Option<bool>,
}

/// The state of a command shown as a check item, or `None`.
pub fn checked(ide: &Ide, id: &str) -> Option<bool> {
    (id == ide_core::commands::ids::TOGGLE_POWER_SAVE).then(|| ide.power_save())
}

/// How `id` is shown, or `None` when no such command is registered (the
/// entry is left out).
/// Entries left out of both menus while they could do nothing: only a
/// workspace with an index store has caches to invalidate (P4-003).
pub fn hidden(ide: &Ide, id: &str) -> bool {
    id == "app.invalidateCaches" && !ide.index_store_exists()
}

pub fn shown(
    ide: &Ide,
    keymap: &Keymap,
    platform: Platform,
    scene: &Scene,
    id: &str,
) -> Option<Shown> {
    let command = ide.commands().get(id)?;
    if hidden(ide, id) {
        return None;
    }
    Some(Shown {
        title: command.title.clone(),
        shortcut: shortcut_label(keymap, id, platform),
        enabled: enabled_in(command, scene),
        checked: checked(ide, id),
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

/// What a menu bar entry does when chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Command(String),
    OpenRecent(std::path::PathBuf),
    ToggleView(String),
    Theme(String),
    DevEnvironment,
    SetAi(bool),
    RefreshExplorer,
}

/// One entry of a native menu bar, resolved: what to show and what it
/// does. Built from [`structure`] by [`bar`], compared each frame, and
/// handed to the platform menu only when it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BarItem {
    Item {
        title: String,
        action: Action,
        enabled: bool,
        /// A check item's state (views, AI).
        checked: Option<bool>,
        /// The key equivalent, only where the key would run this command
        /// in the current focus ([`crate::keys::allowed`]).
        key: Option<ide_core::keybindings::KeyChord>,
    },
    Separator,
    Submenu(String, Vec<BarItem>),
}

/// The frontend's state the bar shows besides commands.
#[derive(Debug, Clone, Default)]
pub struct BarInputs {
    pub recent: Vec<std::path::PathBuf>,
    /// Views this window can show: id, title, shown.
    pub views: Vec<(String, String, bool)>,
    /// Themes: id, label, current.
    pub themes: Vec<(String, String, bool)>,
    /// AI on or off, when AI is configured.
    pub ai: Option<bool>,
}

/// The name of the application menu (macOS puts the first menu under the
/// application's name).
pub const APP_MENU: &str = "Sorite";

/// The menu bar: the application menu (shortcuts, settings, restart,
/// quit), then File (the structure's loose file entries first, then its
/// File menu), then the structure's other menus in order. Same entries as
/// the in-window menu, nothing added.
pub fn bar(
    ide: &Ide,
    keymap: &Keymap,
    scene: &Scene,
    focus: crate::keys::Focus,
    inputs: &BarInputs,
) -> Vec<BarItem> {
    let nodes = structure();
    // The everyday entries before the File menu (Recent Projects among
    // them) join File.
    let first_menu = nodes
        .iter()
        .position(|n| matches!(n, Node::Submenu("File", _)))
        .unwrap_or(nodes.len());
    let last_menu = nodes
        .iter()
        .rposition(|n| matches!(n, Node::Submenu(..)))
        .unwrap_or(0);
    let resolve = |nodes: &[Node]| resolve_all(ide, keymap, scene, focus, inputs, nodes);
    let mut file: Vec<Node> = nodes[..first_menu].to_vec();
    let mut menus = Vec::new();
    for node in &nodes[first_menu..=last_menu] {
        match node {
            Node::Submenu("File", items) => {
                // Loose entries first, then the File menu's own, each once.
                file.push(Node::Separator);
                for item in items {
                    if !matches!(item, Node::Command(_)) || !file.contains(item) {
                        file.push(item.clone());
                    }
                }
            }
            Node::Submenu(title, items) => {
                menus.push(BarItem::Submenu((*title).to_owned(), tidy(resolve(items))))
            }
            _ => {}
        }
    }
    let mut out = vec![BarItem::Submenu(
        APP_MENU.to_owned(),
        tidy(resolve(&nodes[last_menu + 1..])),
    )];
    out.push(BarItem::Submenu("File".to_owned(), tidy(resolve(&file))));
    out.extend(menus);
    out
}

fn resolve_all(
    ide: &Ide,
    keymap: &Keymap,
    scene: &Scene,
    focus: crate::keys::Focus,
    inputs: &BarInputs,
    nodes: &[Node],
) -> Vec<BarItem> {
    let item = |title: &str, action: Action, checked: Option<bool>| BarItem::Item {
        title: title.to_owned(),
        action,
        enabled: true,
        checked,
        key: None,
    };
    let mut out = Vec::new();
    for node in nodes {
        match node {
            Node::Command(id) => {
                let Some(command) = ide.commands().get(id) else {
                    continue;
                };
                if hidden(ide, id) {
                    continue;
                }
                let key = keymap
                    .chord_for(id)
                    .filter(|chord| crate::keys::allowed(id, chord, focus))
                    .cloned();
                out.push(BarItem::Item {
                    title: command.title.clone(),
                    action: Action::Command((*id).to_owned()),
                    enabled: enabled_in(command, scene),
                    checked: checked(ide, id),
                    key,
                });
            }
            Node::Separator => out.push(BarItem::Separator),
            Node::Submenu(title, items) => out.push(BarItem::Submenu(
                (*title).to_owned(),
                tidy(resolve_all(ide, keymap, scene, focus, inputs, items)),
            )),
            Node::RecentProjects => {
                if inputs.recent.is_empty() {
                    out.push(BarItem::Item {
                        title: "No Recent Projects".into(),
                        action: Action::RefreshExplorer,
                        enabled: false,
                        checked: None,
                        key: None,
                    });
                }
                for folder in &inputs.recent {
                    let name = folder.file_name().map_or_else(
                        || folder.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    out.push(item(&name, Action::OpenRecent(folder.clone()), None));
                }
            }
            Node::Views => {
                for (id, title, shown) in &inputs.views {
                    out.push(item(title, Action::ToggleView(id.clone()), Some(*shown)));
                }
            }
            Node::Themes => {
                for (id, label, current) in &inputs.themes {
                    out.push(item(label, Action::Theme(id.clone()), Some(*current)));
                }
            }
            Node::DevEnvironment => {
                out.push(item(
                    "Development Environment",
                    Action::DevEnvironment,
                    None,
                ));
            }
            Node::AiEnabled => {
                if let Some(on) = inputs.ai {
                    out.push(item("AI Enabled", Action::SetAi(!on), Some(on)));
                }
            }
            Node::RefreshExplorer => {
                out.push(item("Refresh Explorer", Action::RefreshExplorer, None));
            }
        }
    }
    out
}

/// No separator first, last or twice in a row (entries left out for a
/// missing command can leave them so).
fn tidy(items: Vec<BarItem>) -> Vec<BarItem> {
    let mut out: Vec<BarItem> = Vec::new();
    for item in items {
        if item == BarItem::Separator && out.last().is_none_or(|last| *last == BarItem::Separator) {
            continue;
        }
        out.push(item);
    }
    while out.last() == Some(&BarItem::Separator) {
        out.pop();
    }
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
        // The AI workbench's commands exist while AI is on; the menu leaves
        // them out until then.
        let of_ai = |id: &str| {
            ide_core::ai_workbench::COMMANDS
                .iter()
                .any(|(known, _)| *known == id)
        };
        assert!(
            !missing.is_empty() && missing.iter().all(|id| of_ai(id)),
            "not registered: {missing:?}"
        );
        std::fs::create_dir_all(dir.join("with-ai")).unwrap();
        std::fs::write(
            dir.join("with-ai/settings.toml"),
            "[ai]\nbase_url = \"http://127.0.0.1:9/v1\"\nmodel = \"m\"\n",
        )
        .unwrap();
        let mut with_ai = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(dir.join("with-ai")),
        ));
        crate::model::shell::register_commands(&mut with_ai);
        for id in &missing {
            assert!(with_ai.commands().get(id).is_some(), "{id} with AI on");
        }
        // The editor's context menu: the language commands and the
        // shell's clipboard, in groups.
        let context = editor_context(&ide);
        for id in [
            ids::GOTO_DEFINITION,
            ids::FIND_REFERENCES,
            "edit.cut",
            "edit.paste",
            "editor.surroundWith",
        ] {
            assert!(context.contains(&Some(id.to_owned())), "{id}: {context:?}");
        }
        assert!(context.contains(&None), "groups are separated");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_menu_bar_has_the_same_entries_and_keys_follow_the_focus() {
        use crate::keys::Focus;
        let dir = std::env::temp_dir().join(format!("nf-app-bar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(dir.join("config")),
        ));
        crate::model::shell::register_commands(&mut ide);
        let keymap = ide.keymap();
        let scene = Scene {
            workspace: true,
            editor: true,
            ..Scene::default()
        };
        let inputs = BarInputs {
            ai: Some(false),
            ..BarInputs::default()
        };
        let main = bar(&ide, keymap, &scene, Focus::Editor, &inputs);
        let titles: Vec<&str> = main
            .iter()
            .map(|b| match b {
                BarItem::Submenu(t, _) => t.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(
            titles,
            [
                APP_MENU,
                "File",
                "Edit",
                "Go",
                "View",
                "Workspace",
                "Run",
                "Code",
                "AI"
            ]
        );
        // Every command of the structure is in the bar exactly where the
        // in-window menu has it (the File menu merges the loose entries).
        fn commands(items: &[BarItem], out: &mut Vec<String>) {
            for i in items {
                match i {
                    BarItem::Item {
                        action: Action::Command(id),
                        ..
                    } => out.push(id.clone()),
                    BarItem::Submenu(_, items) => commands(items, out),
                    _ => {}
                }
            }
        }
        let mut in_bar = Vec::new();
        commands(&main, &mut in_bar);
        for id in command_ids() {
            if ide.commands().get(id).is_some() && !hidden(&ide, id) {
                assert!(in_bar.iter().any(|c| c == id), "{id} missing from the bar");
            }
        }
        let find = |bar: &[BarItem], id: &str| -> Option<BarItem> {
            fn walk(items: &[BarItem], id: &str) -> Option<BarItem> {
                items.iter().find_map(|i| match i {
                    BarItem::Item {
                        action: Action::Command(c),
                        ..
                    } if c == id => Some(i.clone()),
                    BarItem::Submenu(_, items) => walk(items, id),
                    _ => None,
                })
            }
            walk(bar, id)
        };
        let key = |item: Option<BarItem>| match item {
            Some(BarItem::Item { key, .. }) => key,
            _ => panic!("no item"),
        };
        // Run has Ctrl+F5 everywhere but in a dialog; Undo keeps its key
        // only while an editor has the focus (a field undoes itself).
        assert!(key(find(&main, ids::RUN_SELECTED)).is_some());
        assert!(key(find(&main, ids::UNDO)).is_some());
        let field = bar_in(&ide, keymap, &scene, Focus::TextField, &inputs);
        assert!(key(find(&field, ids::UNDO)).is_none());
        let dialog = bar_in(&ide, keymap, &scene, Focus::Dialog, &inputs);
        assert!(key(find(&dialog, ids::RUN_SELECTED)).is_none());
        // No folder: workspace commands are listed but disabled.
        let none = bar(&ide, keymap, &Scene::default(), Focus::Other, &inputs);
        assert!(matches!(
            find(&none, ids::RUN_SELECTED),
            Some(BarItem::Item { enabled: false, .. })
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn bar_in(
        ide: &Ide,
        keymap: &Keymap,
        scene: &Scene,
        focus: crate::keys::Focus,
        inputs: &BarInputs,
    ) -> Vec<BarItem> {
        bar(ide, keymap, scene, focus, inputs)
    }

    #[test]
    fn invalidate_caches_shows_only_with_an_index_store() {
        use crate::keys::Focus;
        let dir = std::env::temp_dir().join(format!("nf-app-caches-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("shop");
        std::fs::create_dir_all(&root).unwrap();
        let mut ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(dir.join("config")),
        ));
        crate::model::shell::register_commands(&mut ide);
        ide.open_workspace(&root).unwrap();
        let keymap = ide.keymap().clone();
        let scene = Scene {
            workspace: true,
            ..Scene::default()
        };
        let platform = Platform::Other;
        let in_bar = |ide: &Ide| {
            fn has(items: &[BarItem]) -> bool {
                items.iter().any(|i| match i {
                    BarItem::Item {
                        action: Action::Command(id),
                        ..
                    } => id == "app.invalidateCaches",
                    BarItem::Submenu(_, items) => has(items),
                    _ => false,
                })
            }
            has(&bar(
                ide,
                &keymap,
                &scene,
                Focus::Editor,
                &BarInputs::default(),
            ))
        };
        assert!(shown(&ide, &keymap, platform, &scene, "app.invalidateCaches").is_none());
        assert!(!in_bar(&ide));
        ide.request_index_store();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while ide.index_store().is_none() {
            assert!(std::time::Instant::now() < deadline);
            ide.poll(std::time::Instant::now());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let entry = shown(&ide, &keymap, platform, &scene, "app.invalidateCaches").unwrap();
        assert_eq!(entry.title, "Invalidate Caches…");
        assert!(entry.enabled);
        assert!(in_bar(&ide));
        drop(ide);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn power_save_mode_is_a_check_item_that_follows_the_core() {
        let dir = std::env::temp_dir().join(format!("nf-app-power-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(dir.join("config")),
        ));
        crate::model::shell::register_commands(&mut ide);
        let keymap = ide.keymap().clone();
        let scene = Scene::default();
        let id = ide_core::commands::ids::TOGGLE_POWER_SAVE;
        let entry = shown(&ide, &keymap, Platform::Other, &scene, id).unwrap();
        assert_eq!(
            (entry.title.as_str(), entry.checked),
            ("Power Save Mode", Some(false))
        );
        ide.set_power_save(true);
        let entry = shown(&ide, &keymap, Platform::Other, &scene, id).unwrap();
        assert_eq!(entry.checked, Some(true));
        assert!(entry.enabled, "available without a folder");
        drop(ide);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
