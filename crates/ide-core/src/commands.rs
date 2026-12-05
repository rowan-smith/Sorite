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
    pub const MANAGE_EXTENSIONS: &str = "extensions.manage";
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
    pub shortcut: Option<&'static str>,
    pub source: CommandSource,
    pub handler: CommandHandler,
}

#[derive(Debug, Clone, Default)]
pub struct CommandRegistry {
    commands: Vec<CommandDescriptor>,
}

impl CommandRegistry {
    pub fn with_builtins() -> Self {
        let builtins: [(&str, &str, Option<&'static str>); 19] = [
            (ids::OPEN_FOLDER, "Open Folder…", Some("Ctrl+O")),
            (ids::SAVE, "Save", Some("Ctrl+S")),
            (ids::SAVE_ALL, "Save All", Some("Ctrl+Alt+S")),
            (ids::SAVE_AS, "Save As…", Some("Ctrl+Shift+S")),
            (ids::CLOSE, "Close Editor", Some("Ctrl+W")),
            (ids::UNDO, "Undo", Some("Ctrl+Z")),
            (ids::REDO, "Redo", Some("Ctrl+Shift+Z")),
            (ids::SELECT_ALL, "Select All", Some("Ctrl+A")),
            (ids::TOGGLE_THEME, "Toggle Light/Dark Theme", None),
            (
                ids::COMMAND_PALETTE,
                "Command Palette",
                Some("Ctrl+Shift+P"),
            ),
            (
                ids::TOGGLE_PROBLEMS,
                "Toggle Problems Panel",
                Some("Ctrl+Shift+M"),
            ),
            (ids::TRUST_WORKSPACE, "Trust This Workspace", None),
            (ids::RESTRICT_WORKSPACE, "Restrict This Workspace", None),
            (
                ids::ALLOW_SHARING,
                "Allow Sharing This Folder with AI",
                None,
            ),
            (
                ids::DENY_SHARING,
                "Turn Off Sharing This Folder with AI",
                None,
            ),
            (ids::GOTO_DEFINITION, "Go to Definition", Some("F12")),
            (ids::RESTART_SERVERS, "Restart Language Servers", None),
            (ids::EXPLAIN_SELECTION, "AI: Explain Selection", None),
            (ids::MANAGE_EXTENSIONS, "Manage Extensions", None),
        ];
        Self {
            commands: builtins
                .into_iter()
                .map(|(id, title, shortcut)| CommandDescriptor {
                    id: id.into(),
                    title: title.into(),
                    shortcut,
                    source: CommandSource::BuiltIn,
                    handler: CommandHandler::BuiltIn,
                })
                .collect(),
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
