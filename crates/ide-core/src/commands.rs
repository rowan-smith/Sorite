//! Command registry. Commands are identified by string ids so built-in,
//! UI and extension commands share one namespace and one palette.

use ide_extensions::{ActiveContributions, CommandAction};

/// Built-in command ids. UI-only commands (dialogs, palette) are listed so
/// they appear in the palette; the UI executes them.
pub mod ids {
    pub const OPEN_FOLDER: &str = "file.openFolder";
    pub const SAVE: &str = "file.save";
    pub const SAVE_ALL: &str = "file.saveAll";
    pub const SAVE_AS: &str = "file.saveAs";
    pub const CLOSE: &str = "file.close";
    pub const UNDO: &str = "edit.undo";
    pub const REDO: &str = "edit.redo";
    pub const SELECT_ALL: &str = "edit.selectAll";
    pub const TOGGLE_THEME: &str = "view.toggleTheme";
    pub const COMMAND_PALETTE: &str = "view.commandPalette";
    pub const TOGGLE_PROBLEMS: &str = "view.toggleProblems";
    pub const TRUST_WORKSPACE: &str = "workspace.trust";
    pub const RESTRICT_WORKSPACE: &str = "workspace.restrict";
    pub const ALLOW_SHARING: &str = "workspace.allowSharing";
    pub const DENY_SHARING: &str = "workspace.denySharing";
    pub const GOTO_DEFINITION: &str = "language.gotoDefinition";
    pub const RESTART_SERVERS: &str = "language.restartServers";
    pub const EXPLAIN_SELECTION: &str = "ai.explainSelection";
    pub const AI_CHAT: &str = "ai.toggleChat";
    pub const AI_INLINE_SUGGEST: &str = "ai.inlineSuggest";
    pub const AI_ALLOW_INLINE: &str = "ai.allowInline";
    pub const AI_STOP_INLINE: &str = "ai.stopInline";
    pub const AI_EDIT_SELECTION: &str = "ai.editSelection";
    pub const AI_EXPLAIN_SYMBOL: &str = "ai.explainSymbol";
    pub const AI_EXPLAIN_DIAGNOSTIC: &str = "ai.explainDiagnostic";
    pub const AI_SUGGEST_FIX: &str = "ai.suggestFix";
    pub const AI_GENERATE_TESTS: &str = "ai.generateTests";
    pub const AI_REVIEW_CHANGES: &str = "ai.reviewChanges";
    pub const AI_EXPLAIN_BUILD_FAILURE: &str = "ai.explainBuildFailure";
    pub const AI_EXPLAIN_TEST_FAILURE: &str = "ai.explainTestFailure";
    pub const AI_EXPLAIN_DEBUGGER: &str = "ai.explainDebuggerState";
    pub const AI_EXPLAIN_PREDICTION: &str = "ai.explainPrediction";
    pub const AI_DEBUG_FIX: &str = "ai.suggestDebugFix";
    pub const AI_ALLOW_DEBUGGER: &str = "ai.allowDebuggerSharing";
    pub const AI_STOP_DEBUGGER: &str = "ai.stopDebuggerSharing";
    pub const AI_AGENT: &str = "ai.toggleAgent";
    pub const MANAGE_EXTENSIONS: &str = "extensions.manage";
    pub const NEW_FILE: &str = "file.new";
    pub const RENAME_FILE: &str = "file.rename";
    pub const DELETE_FILE: &str = "file.delete";
    pub const RECOVER: &str = "file.recover";
    pub const FIND: &str = "edit.find";
    pub const REPLACE: &str = "edit.replace";
    pub const FIND_IN_FILES: &str = "search.findInFiles";
    pub const QUICK_OPEN: &str = "go.quickOpen";
    pub const GO_TO_LINE: &str = "go.toLine";
    pub const UNDO_TRANSACTION: &str = "edit.undoLastChangeSet";
    pub const NEXT_TAB: &str = "app.nextTab";
    pub const PREVIOUS_TAB: &str = "app.previousTab";
    pub const TRIGGER_SUGGEST: &str = "editor.triggerSuggest";
    pub const SIGNATURE_HELP: &str = "editor.signatureHelp";
    pub const SHOW_HOVER: &str = "editor.showHover";
    pub const FIND_REFERENCES: &str = "language.findReferences";
    pub const RENAME_SYMBOL: &str = "language.renameSymbol";
    pub const FORMAT_DOCUMENT: &str = "language.formatDocument";
    pub const QUICK_FIX: &str = "language.quickFix";
    pub const RUN_TASK: &str = "tasks.runTask";
    pub const BUILD_TASK: &str = "tasks.build";
    pub const TEST_TASK: &str = "tasks.test";
    pub const CONFIGURE_TASKS: &str = "tasks.configure";
    pub const TOGGLE_TASKS: &str = "view.toggleTasks";
    pub const NEW_TERMINAL: &str = "terminal.new";
    pub const FOCUS_EDITOR: &str = "view.focusEditor";
    pub const DEBUG_START: &str = "debug.startOrContinue";
    pub const DEBUG_STOP: &str = "debug.stop";
    pub const DEBUG_PAUSE: &str = "debug.pause";
    pub const DEBUG_STEP_OVER: &str = "debug.stepOver";
    pub const DEBUG_STEP_INTO: &str = "debug.stepInto";
    pub const DEBUG_STEP_OUT: &str = "debug.stepOut";
    pub const TOGGLE_BREAKPOINT: &str = "debug.toggleBreakpoint";
    pub const TOGGLE_DEBUG: &str = "view.toggleDebug";
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandSource {
    BuiltIn,
    Extension(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandHandler {
    /// Implemented by the core or the UI, dispatched by id.
    BuiltIn,
    /// A declarative extension action, executed by the core.
    Action(CommandAction),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandDescriptor {
    pub id: String,
    pub title: String,
    /// The effective shortcut, for display (see [`crate::keybindings`]).
    pub shortcut: Option<String>,
    pub source: CommandSource,
    pub handler: CommandHandler,
}

#[derive(Debug, Clone, Default)]
pub struct CommandRegistry {
    commands: Vec<CommandDescriptor>,
}

impl CommandRegistry {
    pub fn with_builtins() -> Self {
        let builtins: &[(&str, &str)] = &[
            (ids::NEW_FILE, "New File"),
            (ids::OPEN_FOLDER, "Open Folder…"),
            (ids::SAVE, "Save"),
            (ids::SAVE_ALL, "Save All"),
            (ids::SAVE_AS, "Save As…"),
            (ids::CLOSE, "Close Editor"),
            (ids::RENAME_FILE, "Rename File…"),
            (ids::DELETE_FILE, "Delete File…"),
            (ids::RECOVER, "Recover Unsaved Changes…"),
            (ids::UNDO, "Undo"),
            (ids::REDO, "Redo"),
            (ids::UNDO_TRANSACTION, "Undo Last Multi-File Change"),
            (ids::SELECT_ALL, "Select All"),
            (ids::FIND, "Find"),
            (ids::REPLACE, "Replace"),
            (ids::FIND_IN_FILES, "Find in Files"),
            (ids::QUICK_OPEN, "Go to File…"),
            (ids::GO_TO_LINE, "Go to Line…"),
            (ids::NEXT_TAB, "Next Editor"),
            (ids::PREVIOUS_TAB, "Previous Editor"),
            (ids::TOGGLE_THEME, "Toggle Light/Dark Theme"),
            (ids::COMMAND_PALETTE, "Command Palette"),
            (ids::TOGGLE_PROBLEMS, "Toggle Problems Panel"),
            (ids::TRUST_WORKSPACE, "Trust This Workspace"),
            (ids::RESTRICT_WORKSPACE, "Restrict This Workspace"),
            (ids::ALLOW_SHARING, "Allow Sharing This Folder with AI"),
            (ids::DENY_SHARING, "Turn Off Sharing This Folder with AI"),
            (ids::TRIGGER_SUGGEST, "Trigger Suggestions"),
            (ids::SIGNATURE_HELP, "Show Parameter Hints"),
            (ids::SHOW_HOVER, "Show Hover"),
            (ids::GOTO_DEFINITION, "Go to Definition"),
            (ids::FIND_REFERENCES, "Find References"),
            (ids::RENAME_SYMBOL, "Rename Symbol…"),
            (ids::FORMAT_DOCUMENT, "Format Document"),
            (ids::QUICK_FIX, "Quick Fix…"),
            (ids::RESTART_SERVERS, "Restart Language Servers"),
            (ids::RUN_TASK, "Run Task…"),
            (ids::BUILD_TASK, "Run Build Task"),
            (ids::TEST_TASK, "Run Test Task"),
            (ids::CONFIGURE_TASKS, "Configure Tasks…"),
            (ids::TOGGLE_TASKS, "Toggle Tasks Panel"),
            (ids::NEW_TERMINAL, "New Terminal"),
            (ids::DEBUG_START, "Start or Continue Debugging"),
            (ids::DEBUG_STOP, "Stop Debugging"),
            (ids::DEBUG_PAUSE, "Pause"),
            (ids::DEBUG_STEP_OVER, "Step Over"),
            (ids::DEBUG_STEP_INTO, "Step Into"),
            (ids::DEBUG_STEP_OUT, "Step Out"),
            (ids::TOGGLE_BREAKPOINT, "Toggle Breakpoint"),
            (ids::TOGGLE_DEBUG, "Toggle Debug Panel"),
            (ids::FOCUS_EDITOR, "Focus Editor"),
            (ids::EXPLAIN_SELECTION, "AI: Explain Selection"),
            (ids::AI_CHAT, "AI: Toggle Chat"),
            (ids::AI_INLINE_SUGGEST, "AI: Inline Suggestion"),
            (
                ids::AI_ALLOW_INLINE,
                "AI: Allow Inline Suggestions in This Folder…",
            ),
            (ids::AI_STOP_INLINE, "AI: Stop Inline Suggestions"),
            (ids::AI_EDIT_SELECTION, "AI: Edit Selection…"),
            (ids::AI_EXPLAIN_SYMBOL, "AI: Explain Symbol"),
            (ids::AI_EXPLAIN_DIAGNOSTIC, "AI: Explain Diagnostics"),
            (ids::AI_SUGGEST_FIX, "AI: Suggest Fix"),
            (ids::AI_GENERATE_TESTS, "AI: Generate Tests"),
            (ids::AI_REVIEW_CHANGES, "AI: Review Changes"),
            (ids::AI_EXPLAIN_BUILD_FAILURE, "AI: Explain Build Failure"),
            (ids::AI_EXPLAIN_TEST_FAILURE, "AI: Explain Test Failure"),
            (ids::AI_EXPLAIN_DEBUGGER, "AI: Explain Debugger State"),
            (ids::AI_EXPLAIN_PREDICTION, "AI: Explain Prediction"),
            (ids::AI_DEBUG_FIX, "AI: Suggest Fix from Debugger"),
            (ids::AI_ALLOW_DEBUGGER, "AI: Allow Sharing Debugger State…"),
            (ids::AI_STOP_DEBUGGER, "AI: Stop Sharing Debugger State"),
            (ids::AI_AGENT, "AI: Toggle Agent"),
            (ids::MANAGE_EXTENSIONS, "Manage Extensions"),
        ];
        Self {
            commands: builtins
                .iter()
                .map(|(id, title)| CommandDescriptor {
                    id: (*id).into(),
                    title: (*title).into(),
                    shortcut: None,
                    source: CommandSource::BuiltIn,
                    handler: CommandHandler::BuiltIn,
                })
                .collect(),
        }
    }

    /// Show the effective shortcuts.
    pub fn apply_keymap(&mut self, keymap: &crate::keybindings::Keymap) {
        for command in &mut self.commands {
            command.shortcut = keymap.chord_for(&command.id).map(ToString::to_string);
        }
    }

    /// Replace extension commands with those from `contributions`.
    pub fn set_extension_commands(&mut self, contributions: &ActiveContributions) {
        self.commands.retain(|c| c.source == CommandSource::BuiltIn);
        for contributed in &contributions.commands {
            self.commands.push(CommandDescriptor {
                id: contributed.qualified_id(&contributed.item.id),
                title: contributed.item.title.clone(),
                shortcut: None,
                source: CommandSource::Extension(contributed.extension_id.clone()),
                handler: CommandHandler::Action(contributed.item.action.clone()),
            });
        }
    }

    pub fn get(&self, id: &str) -> Option<&CommandDescriptor> {
        self.commands.iter().find(|c| c.id == id)
    }

    pub fn iter(&self) -> impl Iterator<Item = &CommandDescriptor> {
        self.commands.iter()
    }

    /// Case-insensitive subsequence match on titles, for the palette.
    pub fn search(&self, query: &str) -> Vec<&CommandDescriptor> {
        let query = query.to_lowercase();
        self.commands
            .iter()
            .filter(|c| is_subsequence(&query, &c.title.to_lowercase()))
            .collect()
    }
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    needle.chars().all(|n| chars.any(|h| h == n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_extensions::{CommandContribution, Contributed};

    #[test]
    fn extension_commands_are_namespaced_and_replaceable() {
        let mut registry = CommandRegistry::with_builtins();
        let contributions = ActiveContributions {
            commands: vec![Contributed {
                extension_id: "ex.one".into(),
                item: CommandContribution {
                    id: "hi".into(),
                    title: "Say Hi".into(),
                    action: CommandAction::InsertText("hi".into()),
                },
            }],
            ..Default::default()
        };
        registry.set_extension_commands(&contributions);
        let command = registry.get("ex.one/hi").unwrap();
        assert_eq!(command.source, CommandSource::Extension("ex.one".into()));
        assert_eq!(registry.search("sayhi").len(), 1);
        registry.set_extension_commands(&ActiveContributions::default());
        assert!(registry.get("ex.one/hi").is_none());
        assert!(registry.get(ids::SAVE).is_some());
    }
}
