//! The core's command registry for the workbench: palette, menus and
//! shortcuts come from here, so the WebView and the egui app list the same
//! commands with the same (user-overridable) keys.
//!
//! Most built-in commands are carried out by the workbench itself (they act
//! on its views, dialogs or panels). The core carries out only the ones on
//! [`CORE_EXECUTABLE`] and extension actions. The workbench's own commands
//! ([`WEB_COMMANDS`]) are registered in the core's registry with the
//! frontend handler kind (PF-007), so one list drives the palette, keys and
//! menus. Trust and sharing are never
//! executable here: they go through `set_workspace_permission`, which needs
//! the user's native confirmation for a grant.

use ide_core::commands::{
    CommandContext, CommandDescriptor, CommandHandler, CommandPermission, CommandSource,
    CommandState, MenuLocation, ids,
};
use ide_core::keybindings::KeyChord;
use serde::{Deserialize, Serialize};

use crate::owner::Owner;
use crate::protocol::BridgeError;

/// Built-in commands the core may run for the WebView: they do not touch a
/// replica's text behind its back or change permissions.
pub const CORE_EXECUTABLE: &[&str] = &[ids::RESTART_SERVERS];

/// The origin name of the WebView workbench's own commands.
pub const WEB_FRONTEND: &str = "web";

/// Commands of this workbench that the core does not carry out (the egui
/// app has no split editor or diff view yet): (id, title, category, when).
pub const WEB_COMMANDS: &[(&str, &str, &str, &[CommandContext])] = {
    use CommandContext::{Editor, Selection, Workspace};
    &[
        ("view.splitEditor", "Split Editor", "View", &[Editor]),
        (
            "file.compareWithSaved",
            "Compare with Saved",
            "File",
            &[Editor],
        ),
        ("view.selectTheme", "Select Color Theme", "View", &[]),
        (
            "go.workspaceSymbol",
            "Go to Symbol in Workspace…",
            "Go",
            &[Workspace],
        ),
        (
            "workspace.addFolder",
            "Add Folder to Workspace…",
            "Workspace",
            &[],
        ),
        ("workspace.openFile", "Open Workspace…", "Workspace", &[]),
        (
            "workspace.saveAs",
            "Save Workspace As…",
            "Workspace",
            &[Workspace],
        ),
        ("view.localHistory", "Show Local History", "View", &[]),
        (
            "view.toolchains",
            "Show Development Environment",
            "View",
            &[],
        ),
        ("view.outline", "Show Outline", "View", &[]),
        (
            "markdown.preview",
            "Open Markdown Preview",
            "View",
            &[Editor],
        ),
        (
            "view.toggleStickyScroll",
            "Toggle Sticky Scroll",
            "View",
            &[Editor],
        ),
        (
            "schema.download",
            "Download Schema for This File",
            "File",
            &[Editor],
        ),
        (
            "editor.surroundWith",
            "Surround With Template…",
            "Edit",
            &[Selection],
        ),
        (
            "vcs.refresh",
            "Refresh Version Control",
            "Version Control",
            &[Workspace],
        ),
        (
            "view.toggleLeftSideBar",
            "Toggle Left Side Bar",
            "View",
            &[],
        ),
        (
            "view.toggleRightSideBar",
            "Toggle Right Side Bar",
            "View",
            &[],
        ),
        ("view.togglePanel", "Toggle Bottom Panel", "View", &[]),
        (
            "view.distractionFree",
            "Toggle Distraction-Free Mode",
            "View",
            &[],
        ),
        ("view.resetLayout", "Reset Layout", "View", &[]),
        (
            "view.reopenClosedEditor",
            "Reopen Closed Editor",
            "View",
            &[],
        ),
        (
            "view.togglePinEditor",
            "Pin or Unpin Editor",
            "View",
            &[Editor],
        ),
        ("editor.duplicateLine", "Duplicate Line", "Edit", &[Editor]),
        ("editor.moveLineUp", "Move Line Up", "Edit", &[Editor]),
        ("editor.moveLineDown", "Move Line Down", "Edit", &[Editor]),
        ("editor.deleteLine", "Delete Line", "Edit", &[Editor]),
        (
            "vcs.operations",
            "Version Control Operations…",
            "Version Control",
            &[Workspace],
        ),
        (
            "vcs.history",
            "Show Repository History",
            "Version Control",
            &[Workspace],
        ),
        (
            "vcs.fileHistory",
            "Show File History",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.annotate",
            "Toggle Line Annotations (Blame)",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.merge",
            "Open in Merge Editor",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.nextConflict",
            "Go to Next Conflict",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.previousConflict",
            "Go to Previous Conflict",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.openChanges",
            "Open Changes",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.compareWithRevision",
            "Compare with Revision…",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.nextChange",
            "Go to Next Change",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.previousChange",
            "Go to Previous Change",
            "Version Control",
            &[Editor],
        ),
    ]
};

/// Register [`WEB_COMMANDS`] in the core's registry (frontend kind).
pub fn register_web_commands(ide: &mut ide_core::Ide) {
    let refused = ide.register_commands(WEB_COMMANDS.iter().map(|(id, title, category, when)| {
        CommandDescriptor::frontend(WEB_FRONTEND, id, title, category, when)
    }));
    // A static table: a refusal is a programming error (a clash with a
    // built-in); the tests catch it, a release build reports it.
    debug_assert!(refused.is_empty(), "{refused:?}");
    for err in refused {
        eprintln!("sorite: workbench command not registered: {err}");
    }
}

/// A key chord: `primary` is Command on macOS and Control elsewhere.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WireChord {
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
    /// `A`–`Z`, a digit, or a named key (`Tab`, `F5`, `Slash`, ...).
    pub key: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommandInfo {
    pub id: String,
    pub title: String,
    /// The effective shortcut after the user's overrides.
    pub chord: Option<WireChord>,
    /// Shown as typed in settings (`Ctrl+Shift+P`).
    pub shortcut: Option<String>,
    /// From an extension (always run by the core).
    pub extension: Option<String>,
    /// The core can run it (`execute_command`); otherwise the workbench must.
    pub core: bool,
    pub description: String,
    /// Palette and menu group.
    pub category: String,
    pub icon: Option<String>,
    /// The shortcut before the user's overrides.
    pub default_shortcut: Option<String>,
    /// All must hold for the command to be available.
    pub when: Vec<WireCommandContext>,
    /// Where it is listed besides key bindings.
    pub menus: Vec<WireMenu>,
    /// It runs or starts tools: the folder must be trusted.
    pub needs_trust: bool,
    /// Capability contracts it relies on.
    pub capabilities: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireCommandContext {
    Workspace,
    Trusted,
    Editor,
    Selection,
    ExplorerFile,
    ExplorerFolder,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WireMenu {
    Palette,
    MainMenu,
    Toolbar,
    EditorContext,
    ExplorerContext,
    TabContext,
}

/// Where the page invoked a command. Workspace, trust and the active editor
/// are the core's own facts and cannot be claimed here.
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WireInvocation {
    /// The active editor has a non-empty selection.
    pub selection: bool,
    /// Invoked on a file (or folder) in the Explorer.
    pub explorer_file: bool,
    pub explorer_folder: bool,
}

fn wire_context(c: CommandContext) -> WireCommandContext {
    match c {
        CommandContext::Workspace => WireCommandContext::Workspace,
        CommandContext::Trusted => WireCommandContext::Trusted,
        CommandContext::Editor => WireCommandContext::Editor,
        CommandContext::Selection => WireCommandContext::Selection,
        CommandContext::ExplorerFile => WireCommandContext::ExplorerFile,
        CommandContext::ExplorerFolder => WireCommandContext::ExplorerFolder,
    }
}

/// The page's menus; the recent projects context menu (Phase 3 035) is
/// native only (the WebView is frozen).
fn wire_menu(m: MenuLocation) -> Option<WireMenu> {
    Some(match m {
        MenuLocation::Palette => WireMenu::Palette,
        MenuLocation::MainMenu => WireMenu::MainMenu,
        MenuLocation::Toolbar => WireMenu::Toolbar,
        MenuLocation::EditorContext => WireMenu::EditorContext,
        MenuLocation::ExplorerContext => WireMenu::ExplorerContext,
        MenuLocation::TabContext => WireMenu::TabContext,
        // Recent projects (Phase 3 035) and subject menus (AW-003).
        _ => return None,
    })
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum CommandRun {
    Done,
}

impl Owner {
    pub fn list_commands(&self) -> Vec<CommandInfo> {
        self.ide
            .commands()
            .iter()
            .map(|c| CommandInfo {
                id: c.id.clone(),
                title: c.title.clone(),
                chord: c
                    .shortcut
                    .as_deref()
                    .and_then(|s| KeyChord::parse(s).ok())
                    .map(|k| WireChord {
                        primary: k.primary,
                        shift: k.shift,
                        alt: k.alt,
                        key: k.key,
                    }),
                shortcut: c.shortcut.clone(),
                extension: match &c.source {
                    CommandSource::Extension(e) => Some(e.clone()),
                    CommandSource::BuiltIn | CommandSource::Frontend(_) => None,
                },
                core: core_executable(&c.handler, &c.id),
                description: c.meta.description.clone(),
                category: c.meta.category.clone(),
                icon: c.meta.icon.clone(),
                default_shortcut: c.meta.default_shortcut.clone(),
                when: c.meta.when.iter().copied().map(wire_context).collect(),
                menus: c.meta.menus.iter().copied().filter_map(wire_menu).collect(),
                needs_trust: c.meta.permission == CommandPermission::Trusted,
                capabilities: c
                    .meta
                    .capabilities
                    .iter()
                    .map(|s| (*s).to_owned())
                    .collect(),
            })
            .collect()
    }

    /// Run a command the core carries out, for the document `doc` (the
    /// active view's) if it needs one. Anything else is refused.
    pub fn execute_command(
        &mut self,
        id: &str,
        doc: Option<&str>,
    ) -> Result<CommandRun, BridgeError> {
        self.execute_command_in(id, doc, WireInvocation::default())
    }

    /// [`Owner::execute_command`] with where the page invoked it; the core
    /// checks the command's contexts and permission first.
    pub fn execute_command_in(
        &mut self,
        id: &str,
        doc: Option<&str>,
        invocation: WireInvocation,
    ) -> Result<CommandRun, BridgeError> {
        if invocation.explorer_file && invocation.explorer_folder {
            return Err(BridgeError::invalid("explorer file and folder at once"));
        }
        if id.is_empty() || id.len() > 256 {
            return Err(BridgeError::invalid("command id length"));
        }
        let descriptor = self
            .ide
            .commands()
            .get(id)
            .ok_or_else(|| BridgeError::NotFound(format!("command {id}")))?;
        if !core_executable(&descriptor.handler, id) {
            return Err(BridgeError::Refused(format!(
                "{id} is carried out by the workbench, not the core"
            )));
        }
        let active = doc.map(|d| self.document_id(d)).transpose()?;
        let reported = CommandState {
            selection: invocation.selection,
            explorer_file: invocation.explorer_file,
            explorer_folder: invocation.explorer_folder,
            ..CommandState::default()
        };
        self.ide
            .execute_command_in(id, active, reported)
            .map_err(BridgeError::Refused)?;
        Ok(CommandRun::Done)
    }
}

fn core_executable(handler: &CommandHandler, id: &str) -> bool {
    match handler {
        CommandHandler::Declarative(_) => true,
        CommandHandler::Native(_) => CORE_EXECUTABLE.contains(&id),
        CommandHandler::Frontend | CommandHandler::Endpoint => false,
    }
}
