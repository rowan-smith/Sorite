//! The shell of the native workbench (NF-011): the per-window state the
//! frame around the views is drawn from. Docks and their layout (stored
//! per workspace), editor groups and tabs, recently closed files, focus,
//! lazily built views and the open picker live here; the host draws them
//! and forwards input, and keeps none of it.
//!
//! The layout commands of the WebView workbench that the core does not
//! carry out (`view.toggleLeftSideBar`, `view.splitEditor`, ...) are
//! registered under [`super::commands::FRONTEND`] with the same ids, so
//! key bindings and menus carry over between the two workbenches.

use std::path::PathBuf;

use ide_core::Ide;
use ide_core::artifacts::ArtifactId;
use ide_core::commands::{CommandContext, CommandDescriptor, RegisterError, ids};
use ide_core::config::WorkbenchLayout;
use ide_core::documents::DocumentId;
use ide_core::presentation::ViewCondition;

use super::commands::FRONTEND;
use super::contributed_tabs::ContributedTab;
use super::focus::{Focus, Region};
use super::layouts::Layouts;
use super::palette::Palette;
use super::tabs::{Groups, remember_closed, take_closed};
use super::views::{
    ActivityBars, Dock, ViewSet, activity_bars, dock_visible, hide_view, move_view, reorder_view,
    reset_layout, show_view, toggle_dock, toggle_view,
};

/// Commands of the native shell the core does not carry out: (id,
/// title, category, when). The ids are the WebView workbench's.
pub const SHELL_COMMANDS: &[(&str, &str, &str, &[CommandContext])] = {
    use CommandContext::{Editor, Workspace};
    &[
        ("view.splitEditor", "Split Editor", "View", &[Editor]),
        ("editor.moveLineUp", "Move Line Up", "Edit", &[Editor]),
        ("editor.moveLineDown", "Move Line Down", "Edit", &[Editor]),
        ("schema.download", "Download Schema", "Language", &[Editor]),
        (
            "file.compareWithSaved",
            "Compare with Saved",
            "File",
            &[Editor],
        ),
        (
            "file.compareWithClipboard",
            "Compare with Clipboard",
            "File",
            &[Editor],
        ),
        // Cut, Copy and Paste are the core's since Phase 3 035 (it lists
        // them in the editor's menu); the shell carries them out.
        ("editor.copyLineUp", "Copy Line Up", "Edit", &[Editor]),
        ("editor.duplicateLine", "Duplicate Line", "Edit", &[Editor]),
        ("editor.deleteLine", "Delete Line", "Edit", &[Editor]),
        (
            "editor.toggleLineComment",
            "Toggle Line Comment",
            "Edit",
            &[Editor],
        ),
        (
            "editor.toggleBlockComment",
            "Toggle Block Comment",
            "Edit",
            &[Editor],
        ),
        (
            "editor.surroundWith",
            "Surround With Template…",
            "Edit",
            &[Editor],
        ),
        (
            "editor.codeLensActions",
            "Code Lens Actions…",
            "Edit",
            &[Editor],
        ),
        ("editor.changeColour", "Change Colour…", "Edit", &[Editor]),
        ("editor.explainNumber", "Explain Number", "Edit", &[Editor]),
        (
            "editor.inspectCharacters",
            "Inspect Characters",
            "Edit",
            &[Editor],
        ),
        (
            "view.toggleStickyScroll",
            "Toggle Sticky Scroll",
            "View",
            &[Editor],
        ),
        ("editor.fold", "Fold", "View", &[Editor]),
        ("editor.unfold", "Unfold", "View", &[Editor]),
        ("editor.foldAll", "Fold All", "View", &[Editor]),
        ("editor.unfoldAll", "Unfold All", "View", &[Editor]),
        (
            "editor.foldComments",
            "Fold All Comments",
            "View",
            &[Editor],
        ),
        ("editor.foldImports", "Fold Imports", "View", &[Editor]),
        ("editor.foldRegions", "Fold All Regions", "View", &[Editor]),
        (
            "workspace.addFolder",
            "Add Folder to Workspace…",
            "Workspace",
            &[Workspace],
        ),
        ("workspace.openFile", "Open Workspace…", "Workspace", &[]),
        (
            "workspace.saveAs",
            "Save Workspace As…",
            "Workspace",
            &[Workspace],
        ),
        (
            "go.workspaceSymbol",
            "Go to Symbol in Workspace…",
            "Go",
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
        ("view.customizeToolbar", "Customize Toolbar…", "View", &[]),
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
        ("view.showOutput", "Show Output", "View", &[]),
        ("view.showExplorer", "Show Project", "View", &[Workspace]),
        ("view.outline", "Show Structure", "View", &[Editor]),
        // One command per tool window (U4), so each can have a key
        // (UI-005 key map). The core's own toggles cover Problems, Run
        // (`view.toggleTasks`), Debug and the AI assistant.
        ("view.toggleProject", "Toggle Project", "View", &[Workspace]),
        ("view.toggleSearch", "Toggle Search", "View", &[Workspace]),
        (
            "view.toggleTerminal",
            "Toggle Terminal",
            "View",
            &[Workspace],
        ),
        (
            "view.toggleHistory",
            "Toggle Local History",
            "View",
            &[Workspace],
        ),
        (
            "view.toggleReferences",
            "Toggle References",
            "View",
            &[Workspace],
        ),
        ("view.toggleOutput", "Toggle Output", "View", &[]),
        (
            "view.toggleNotifications",
            "Toggle Notifications",
            "View",
            &[],
        ),
        // The toolbar (UI-005). Run, Stop and Rerun are the core's
        // `run.run`, `run.stop` and `run.rerun`; until the native run
        // configurations the app runs the selected target with them.
        (
            "run.selectTarget",
            "Select Run Configuration…",
            "Run",
            &[Workspace],
        ),
        ("search.everywhere", "Search Everywhere", "Go", &[]),
        ("app.menu", "Application Menu", "View", &[]),
        (
            "workspace.selectProject",
            "Switch Project…",
            "Workspace",
            &[],
        ),
        ("vcs.branches", "Branches…", "Version Control", &[Workspace]),
        // NF-021: the Markdown preview, a tab beside the document.
        (
            "markdown.preview",
            "Open Markdown Preview",
            "View",
            &[Editor],
        ),
        // NF-019: history and line annotations.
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
        // P4-035: a native file picker, then the install prompt.
        (
            "extensions.installPackage",
            "Install Extension from File",
            "Extensions",
            &[],
        ),
        // P4-035: what suits the workspace, and every profile.
        (
            "extensions.showProfiles",
            "Show Extension Profiles",
            "Extensions",
            &[],
        ),
        // P4E-034: the last change of the caret's line.
        (
            "vcs.lineChange",
            "Show Who Changed the Line",
            "Version Control",
            &[Editor],
        ),
        // P4E-041: what is known of the package at the caret's line.
        (
            "dependencies.atCaret",
            "Show Dependency at Caret",
            "Workspace",
            &[Editor],
        ),
        // P4E-049: what the tests ran at the caret's line.
        (
            "coverage.atCaret",
            "Show Coverage at Caret",
            "Test",
            &[Editor],
        ),
        (
            "coverage.next",
            "Go to Next Line the Tests Missed",
            "Test",
            &[Editor],
        ),
        (
            "coverage.previous",
            "Go to Previous Line the Tests Missed",
            "Test",
            &[Editor],
        ),
        // P4E-032: the SVG that the caret's line names or writes.
        (
            "editor.pictureAtCaret",
            "Show Icon at Caret",
            "Editor",
            &[Editor],
        ),
        // P4-032: the revisions that changed the symbol at the caret.
        (
            "vcs.symbolHistory",
            "Show History of Symbol at Caret",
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
            "vcs.annotate",
            "Toggle Line Annotations (Blame)",
            "Version Control",
            &[Editor],
        ),
        (
            "vcs.refresh",
            "Refresh Version Control",
            "Version Control",
            &[Workspace],
        ),
        (
            "vcs.operations",
            "Version Control Operations…",
            "Version Control",
            &[Workspace],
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
        ("app.settings", "Settings…", "Preferences", &[]),
        (
            "view.selectTheme",
            "Select Colour Theme…",
            "Preferences",
            &[],
        ),
        (
            "view.toolchains",
            "Development Environment",
            "Preferences",
            &[],
        ),
        (
            "app.keyboardShortcuts",
            "Keyboard Shortcuts",
            "Preferences",
            &[],
        ),
        ("app.openSettings", "Open Settings File", "Preferences", &[]),
        (
            "app.invalidateCaches",
            "Invalidate Caches…",
            "File",
            &[Workspace],
        ),
        (
            "services.removeLeftovers",
            "Remove What Earlier Runs Left in Services",
            "Run",
            &[],
        ),
        (
            "services.keepLeftovers",
            "Keep What Earlier Runs Left in Services",
            "Run",
            &[],
        ),
        (
            "app.createProblemReport",
            "Create Problem Report",
            "File",
            &[],
        ),
        ("app.restart", "Restart Sorite", "File", &[]),
        ("app.exit", "Exit", "File", &[]),
    ]
};

/// The editor view's line operation for a line command (NF-013): the app
/// hands it to the focused editor, which computes the edit from its text.
pub fn line_command(id: &str) -> Option<ide_editor_view::LineOp> {
    use ide_editor_view::LineOp;
    Some(match id {
        "editor.moveLineUp" => LineOp::Move(true),
        "editor.moveLineDown" => LineOp::Move(false),
        "editor.copyLineUp" => LineOp::Copy(true),
        "editor.duplicateLine" => LineOp::Copy(false),
        "editor.deleteLine" => LineOp::Delete,
        _ => return None,
    })
}

/// The comment toggle for a command id (P4-023): the app hands it to the
/// focused editor with the document language's tokens.
pub fn comment_command(id: &str) -> Option<ide_editor_view::CommentKind> {
    use ide_editor_view::CommentKind;
    Some(match id {
        "editor.toggleLineComment" => CommentKind::Line,
        "editor.toggleBlockComment" => CommentKind::Block,
        _ => return None,
    })
}

/// Register [`SHELL_COMMANDS`] in the core's registry (frontend kind).
/// Shell commands also listed in the editor's context menu (NF-014).
pub const EDITOR_CONTEXT: &[&str] = &[
    "editor.codeLensActions",
    "editor.changeColour",
    "editor.explainNumber",
    "editor.inspectCharacters",
    "editor.surroundWith",
    "vcs.annotate",
    "vcs.lineChange",
    "dependencies.atCaret",
    "coverage.atCaret",
    "editor.pictureAtCaret",
    "vcs.fileHistory",
    "vcs.symbolHistory",
    "vcs.revertChange",
];

pub fn register_commands(ide: &mut Ide) -> Vec<RegisterError> {
    use crate::model::keymap::FRONTEND_DEFAULTS;
    ide.register_commands(SHELL_COMMANDS.iter().map(|(id, title, category, when)| {
        let mut command = CommandDescriptor::frontend(FRONTEND, id, title, category, when);
        if EDITOR_CONTEXT.contains(id) {
            command
                .meta
                .menus
                .push(ide_core::commands::MenuLocation::EditorContext);
        }
        match FRONTEND_DEFAULTS.iter().find(|(c, _)| c == id) {
            Some((_, chord)) => command.with_default_shortcut(chord),
            None => command,
        }
    }))
}

/// The Refactoring Preview tool window (P4-013).
pub const REFACTORING_VIEW: &str = "refactoring";

/// Whether the core offers view `id` now: it is listed in the
/// presentation registry and its conditions hold. `capability` answers
/// for frontend capabilities (`localHistory`, `ai`, ...).
pub fn offered(ide: &Ide, id: &str, capability: &dyn Fn(&str) -> bool) -> bool {
    if super::views::WINDOW_VIEWS.contains(&id) {
        return true;
    }
    if super::views::WORKSPACE_WINDOW_VIEWS.contains(&id) {
        return ide.workspace().is_some();
    }
    // Contextual (U11): offered while a hierarchy is open.
    if id == super::hierarchy::HIERARCHY_VIEW {
        return ide.hierarchy().is_some();
    }
    // Contextual: offered while the model has a reference between units,
    // a boundary check found something (P4-031) or a graph was asked for.
    if id == super::architecture::ARCHITECTURE_VIEW {
        return ide.workspace().is_some()
            && ide.architecture_on()
            && (ide.architecture_offered() || ide.architecture_shown());
    }
    // Contextual: offered while a framework report exists (P4-020).
    if id == super::frameworks::FRAMEWORKS_VIEW {
        return ide.framework_report().is_some();
    }
    // Contextual: offered while queries are inspected (ADR 0108).
    if id == super::queries::QUERIES_VIEW {
        return ide.query_report().is_some();
    }
    // Contextual: offered while an extension declares a service (DS-002).
    if id == super::services::SERVICES_VIEW {
        return ide.services_offered();
    }
    // Contextual: offered while a refactoring is previewed (P4-013).
    if id == REFACTORING_VIEW {
        return ide.refactoring().is_some();
    }
    let Some(view) = ide.presentation().view(id) else {
        return false;
    };
    view.when.iter().all(|c| match c {
        ViewCondition::Workspace => ide.workspace().is_some(),
        ViewCondition::Capability(name) => capability(name),
    })
}

/// What a shell command asks of the host beyond the model's own change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellRun {
    /// Done in the model; the host only redraws (and saves the layout).
    Done,
    /// Open this file again (Reopen Closed Editor).
    Reopen(PathBuf),
    /// Show view `id` and give it the keyboard.
    FocusView(&'static str),
    /// Open the workspace symbol picker.
    SymbolPicker,
    /// Reopen a closed contributed tab (the host opens it again by type
    /// and token).
    ReopenTab { tab_type: String, token: String },
    /// Nothing to do (no editor, nothing closed, ...).
    Nothing,
    /// Not a shell command: the host carries it out.
    NotShell,
}

/// What an editor tab shows: a document of the core, an inspected
/// artifact (read-only, Phase 3 021 to 025) or a version control
/// comparison (the core's comparison id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabKey {
    Document(DocumentId),
    Artifact(ArtifactId),
    Comparison(u64),
    /// A version control history view (the core's view id).
    History(u64),
    /// The Markdown preview of a document (NF-021).
    Preview(DocumentId),
    /// A documentation page (Phase 3 034; the window's tab key).
    Documentation(u64),
    /// A tab of a type the presentation registry lists (AW-002, ADR 0080).
    Contributed(ContributedTab),
    /// A file tab restored with the session and not opened yet (P4-010):
    /// the key into [`Shell::restored`]. It becomes a document when it is
    /// first shown.
    Restored(u64),
    /// The architecture diagram (P4-031): one per window.
    Architecture,
    /// A file shown as bytes (P4E-058; the core's id).
    Bytes(u64),
}

impl TabKey {
    pub fn document(self) -> Option<DocumentId> {
        match self {
            Self::Document(doc) => Some(doc),
            Self::Artifact(_)
            | Self::Comparison(_)
            | Self::History(_)
            | Self::Preview(_)
            | Self::Documentation(_)
            | Self::Contributed(_)
            | Self::Restored(_)
            | Self::Architecture
            | Self::Bytes(_) => None,
        }
    }

    pub fn artifact(self) -> Option<ArtifactId> {
        match self {
            Self::Artifact(id) => Some(id),
            Self::Document(_)
            | Self::Comparison(_)
            | Self::History(_)
            | Self::Preview(_)
            | Self::Documentation(_)
            | Self::Contributed(_)
            | Self::Restored(_)
            | Self::Architecture
            | Self::Bytes(_) => None,
        }
    }

    pub fn comparison(self) -> Option<u64> {
        match self {
            Self::Comparison(id) => Some(id),
            Self::Document(_)
            | Self::Artifact(_)
            | Self::History(_)
            | Self::Preview(_)
            | Self::Documentation(_)
            | Self::Contributed(_)
            | Self::Restored(_)
            | Self::Architecture
            | Self::Bytes(_) => None,
        }
    }
}

impl TabKey {
    pub fn contributed(self) -> Option<ContributedTab> {
        match self {
            Self::Contributed(tab) => Some(tab),
            _ => None,
        }
    }
}

/// A closed editor that Reopen Closed Editor can bring back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closed {
    File(PathBuf),
    /// A contributed tab: its type id and instance token.
    Tab {
        tab_type: String,
        token: String,
    },
}

impl From<DocumentId> for TabKey {
    fn from(doc: DocumentId) -> Self {
        Self::Document(doc)
    }
}

/// The window's shell state.
#[derive(Debug)]
pub struct Shell {
    pub layouts: Layouts,
    pub groups: Groups<TabKey>,
    /// Recently closed files and contributed tabs, most recent last
    /// (bounded by [`super::tabs::MAX_CLOSED`]).
    pub closed: Vec<Closed>,
    pub focus: Focus,
    pub views: ViewSet,
    /// The open picker (palette, quick open, a chooser), one at a time.
    pub palette: Option<Palette>,
    /// Layout changes not yet written (sizes while dragging a splitter
    /// are written when the drag ends).
    pub layout_dirty: bool,
    /// File tabs restored with the session and not opened yet (P4-010).
    pub restored: super::session::RestoredFiles,
    /// Back and forward through the places navigated to (P4-011).
    pub navigation: super::navigation::NavigationHistory,
}

impl Shell {
    pub fn new(layouts: Layouts) -> Self {
        Self {
            layouts,
            groups: Groups::default(),
            closed: Vec::new(),
            focus: Focus::default(),
            views: ViewSet::default(),
            palette: None,
            layout_dirty: false,
            restored: Default::default(),
            navigation: Default::default(),
        }
    }

    pub fn layout(&self) -> &WorkbenchLayout {
        &self.layouts.layout
    }

    /// Change the layout through `f`; it is written at the next
    /// [`Shell::save_layout`].
    pub fn change_layout(&mut self, f: impl FnOnce(&mut WorkbenchLayout)) {
        let before = self.layouts.layout.clone();
        f(&mut self.layouts.layout);
        if self.layouts.layout != before {
            self.layout_dirty = true;
            let groups = self.groups.groups.len();
            self.focus.reconcile(&self.layouts.layout, groups);
        }
    }

    /// Write the layout if it changed. Errors are for a notice; the
    /// layout stays in use.
    pub fn save_layout(&mut self) -> std::io::Result<bool> {
        if !self.layout_dirty {
            return Ok(false);
        }
        self.layout_dirty = false;
        self.layouts.save()
    }

    /// The active document of the active group.
    pub fn active(&self) -> Option<DocumentId> {
        self.active_tab().and_then(TabKey::document)
    }

    /// The active tab of the active group.
    pub fn active_tab(&self) -> Option<TabKey> {
        self.groups.active_doc().copied()
    }

    /// Show `doc` in the active group.
    pub fn open(&mut self, doc: impl Into<TabKey>) {
        self.groups.open(doc.into());
        self.focus.focus(Region::Editors(self.groups.active));
    }

    /// Close the tab of `doc` in `group`, remembering `path` for Reopen
    /// Closed Editor. Returns whether the document is still open in
    /// another group (the host closes it in the core only when not).
    pub fn close_tab(
        &mut self,
        group: usize,
        doc: impl Into<TabKey>,
        path: Option<PathBuf>,
    ) -> bool {
        let still_open = self.groups.close(group, &doc.into());
        if !still_open && let Some(path) = path {
            remember_closed(&mut self.closed, Closed::File(path));
        }
        self.focus
            .reconcile(&self.layouts.layout, self.groups.groups.len());
        still_open
    }

    /// Close contributed `tab` in `group`. When no other group shows it,
    /// `closed` (its type id and token, from
    /// [`super::contributed_tabs::ContributedTabs::close`]) is remembered
    /// for Reopen Closed Editor. Returns whether it is still open.
    pub fn close_contributed(
        &mut self,
        group: usize,
        tab: ContributedTab,
        closed: Option<(String, String)>,
    ) -> bool {
        let still_open = self.groups.close(group, &TabKey::Contributed(tab));
        if !still_open && let Some((tab_type, token)) = closed {
            remember_closed(&mut self.closed, Closed::Tab { tab_type, token });
        }
        self.focus
            .reconcile(&self.layouts.layout, self.groups.groups.len());
        still_open
    }

    /// The core closed `doc`: drop its tabs everywhere.
    pub fn forget(&mut self, doc: impl Into<TabKey>) {
        self.groups.forget(&doc.into());
        self.focus
            .reconcile(&self.layouts.layout, self.groups.groups.len());
    }

    /// Show view `id`, in its dock.
    pub fn show_view(&mut self, id: &str) {
        self.change_layout(|l| show_view(l, id));
        let dock = super::views::dock_of(self.layout(), id);
        self.focus.focus(Region::Dock(dock));
    }

    pub fn toggle_view(&mut self, id: &str, available: &dyn Fn(&str) -> bool) {
        self.change_layout(|l| toggle_view(l, id, available));
    }

    pub fn hide_view(&mut self, id: &str) {
        self.change_layout(|l| hide_view(l, id));
    }

    pub fn move_view(&mut self, id: &str, dock: Dock) {
        self.change_layout(|l| move_view(l, id, dock));
    }

    pub fn reorder_view(&mut self, id: &str, delta: isize, available: &dyn Fn(&str) -> bool) {
        self.change_layout(|l| {
            reorder_view(l, id, delta, available);
        });
    }

    /// The entries of the activity bars now.
    pub fn activity_bars(&self, available: &dyn Fn(&str) -> bool) -> ActivityBars {
        activity_bars(self.layout(), available)
    }

    /// Put `id` on its activity bar or take it off. Taking off the view a
    /// tool window shows leaves it there until another is chosen.
    pub fn set_on_bar(&mut self, id: &str, on: bool) {
        self.change_layout(|l| super::views::set_on_bar(l, id, on));
    }

    pub fn dock_visible(&self, dock: Dock) -> bool {
        dock_visible(self.layout(), dock)
    }

    /// Carry out a shell command. `available` says which views the
    /// window can show; `is_open` whether a path is open now.
    pub fn run(
        &mut self,
        id: &str,
        available: &dyn Fn(&str) -> bool,
        is_open: &dyn Fn(&PathBuf) -> bool,
    ) -> ShellRun {
        let view = |shell: &mut Self, view: &'static str| {
            if !available(view) {
                return ShellRun::Nothing;
            }
            shell.toggle_view(view, available);
            ShellRun::Done
        };
        match id {
            "view.toggleLeftSideBar" => self.change_layout(|l| toggle_dock(l, Dock::Left)),
            "view.toggleRightSideBar" => self.change_layout(|l| toggle_dock(l, Dock::Right)),
            "view.togglePanel" => self.change_layout(|l| toggle_dock(l, Dock::Bottom)),
            "view.distractionFree" => self.change_layout(|l| l.zen = !l.zen),
            "view.resetLayout" => self.change_layout(reset_layout),
            "view.splitEditor" => {
                let Some(doc) = self.active_tab() else {
                    return ShellRun::Nothing;
                };
                if !self.groups.split(doc) {
                    return ShellRun::Nothing;
                }
                self.focus.focus(Region::Editors(self.groups.active));
            }
            "view.togglePinEditor" => {
                let Some(doc) = self.active_tab() else {
                    return ShellRun::Nothing;
                };
                let group = self.groups.active;
                let pinned = self.groups.groups[group].pinned.contains(&doc);
                self.groups.pin(group, &doc, !pinned);
            }
            "view.reopenClosedEditor" => {
                let open = |c: &Closed| match c {
                    Closed::File(path) => is_open(path),
                    Closed::Tab { .. } => false,
                };
                return match take_closed(&mut self.closed, &open) {
                    Some(Closed::File(path)) => ShellRun::Reopen(path),
                    Some(Closed::Tab { tab_type, token }) => {
                        ShellRun::ReopenTab { tab_type, token }
                    }
                    None => ShellRun::Nothing,
                };
            }
            ids::NEXT_TAB => self.groups.cycle(1),
            ids::PREVIOUS_TAB => self.groups.cycle(-1),
            ids::TOGGLE_PROBLEMS => return view(self, "problems"),
            ids::TOGGLE_TASKS => return view(self, "tasks"),
            ids::TOGGLE_DEBUG => return view(self, "debug"),
            "view.toggleProject" => return view(self, "explorer"),
            "view.toggleSearch" => return view(self, "search"),
            "view.toggleTerminal" => return view(self, "terminal"),
            "view.toggleHistory" => return view(self, "history"),
            "view.toggleReferences" => return view(self, "locations"),
            "view.toggleOutput" => return view(self, "output"),
            "view.toggleNotifications" => return view(self, "notifications"),
            "view.showOutput" | "view.showExplorer" | "view.outline" | ids::FIND_IN_FILES => {
                let target = match id {
                    "view.showOutput" => "output",
                    "view.showExplorer" => "explorer",
                    "view.outline" => "outline",
                    _ => "search",
                };
                if !available(target) {
                    return ShellRun::Nothing;
                }
                self.show_view(target);
                return ShellRun::FocusView(target);
            }
            "go.workspaceSymbol" => return ShellRun::SymbolPicker,
            _ => return ShellRun::NotShell,
        }
        ShellRun::Done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::views::{dock_of, is_shown};

    fn shell(name: &str) -> (Shell, PathBuf) {
        let dir = std::env::temp_dir().join(format!("nf-shell-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let layouts = Layouts::load(&dir.join("workbench.toml"), Some(&dir));
        (Shell::new(layouts), dir)
    }

    fn all(_: &str) -> bool {
        true
    }

    fn none(_: &PathBuf) -> bool {
        false
    }

    #[test]
    fn dock_commands_change_and_store_the_layout() {
        let (mut s, dir) = shell("docks");
        assert!(s.dock_visible(Dock::Left));
        assert_eq!(s.run("view.toggleLeftSideBar", &all, &none), ShellRun::Done);
        assert!(!s.dock_visible(Dock::Left));
        s.run("view.togglePanel", &all, &none);
        assert!(s.dock_visible(Dock::Bottom));
        s.run("view.distractionFree", &all, &none);
        assert!(!s.dock_visible(Dock::Bottom), "zen hides every dock");
        assert!(s.save_layout().unwrap(), "written once");
        assert!(!s.save_layout().unwrap(), "nothing new to write");
        s.run("view.resetLayout", &all, &none);
        assert!(s.dock_visible(Dock::Left));
        assert!(!s.dock_visible(Dock::Bottom));
        s.save_layout().unwrap();

        let again = Layouts::load(&dir.join("workbench.toml"), Some(&dir));
        assert_eq!(again.layout, *s.layout(), "kept per workspace");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn view_commands_toggle_their_view_and_skip_unavailable_ones() {
        let (mut s, dir) = shell("views");
        s.run(ids::TOGGLE_PROBLEMS, &all, &none);
        assert!(is_shown(s.layout(), "problems", &all));
        s.run(ids::TOGGLE_PROBLEMS, &all, &none);
        assert!(!is_shown(s.layout(), "problems", &all));
        // The chat opens a conversation tab: the host's command.
        assert_eq!(s.run(ids::AI_CHAT, &all, &none), ShellRun::NotShell);
        assert!(!s.dock_visible(Dock::Right));
        assert_eq!(
            s.run(ids::FIND_IN_FILES, &all, &none),
            ShellRun::FocusView("search")
        );
        assert_eq!(s.layout().activity, "search");
        assert_eq!(s.focus.current(), Region::Dock(Dock::Left));
        s.move_view("search", Dock::Right);
        assert_eq!(dock_of(s.layout(), "search"), Dock::Right);
        assert_eq!(
            s.run("view.outline", &all, &none),
            ShellRun::FocusView("outline")
        );
        assert_eq!(dock_of(s.layout(), "outline"), Dock::Right);
        assert_eq!(s.focus.current(), Region::Dock(Dock::Right));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tabs_split_pin_close_and_reopen() {
        let (mut s, dir) = shell("tabs");
        let mut ide = Ide::new(ide_core::IdeOptions::new(
            ide_core::config::ConfigPaths::at(dir.join("config")),
        ));
        let a = ide.new_untitled();
        let b = ide.new_untitled();
        assert_eq!(s.run("view.splitEditor", &all, &none), ShellRun::Nothing);
        s.open(a);
        s.open(b);
        s.run("view.togglePinEditor", &all, &none);
        assert_eq!(
            s.groups.groups[0].tabs,
            [b.into(), a.into()],
            "pinned first"
        );
        s.run("view.splitEditor", &all, &none);
        assert_eq!(s.groups.groups.len(), 2);
        assert_eq!(s.focus.current(), Region::Editors(1));
        assert!(
            s.close_tab(1, b, Some("b.rs".into())),
            "still open on the left"
        );
        assert!(s.closed.is_empty(), "not closed while open elsewhere");
        assert!(!s.close_tab(0, b, Some("b.rs".into())));
        assert_eq!(
            s.run("view.reopenClosedEditor", &all, &none),
            ShellRun::Reopen("b.rs".into())
        );
        assert_eq!(
            s.run("view.reopenClosedEditor", &all, &none),
            ShellRun::Nothing
        );
        assert_eq!(s.run("file.save", &all, &none), ShellRun::NotShell);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
