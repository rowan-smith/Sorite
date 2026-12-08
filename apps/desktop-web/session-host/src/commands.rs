//! The core's command registry for the workbench: palette, menus and
//! shortcuts come from here, so the WebView and the egui app list the same
//! commands with the same (user-overridable) keys.
//!
//! Most built-in commands are carried out by the workbench itself (they act
//! on its views, dialogs or panels). The core carries out only the ones on
//! [`CORE_EXECUTABLE`] and extension actions. Trust and sharing are never
//! executable here: they go through `set_workspace_permission`, which needs
//! the user's native confirmation for a grant.

use ide_core::commands::{CommandHandler, CommandSource, ids};
use ide_core::keybindings::KeyChord;
use serde::Serialize;

use crate::owner::Owner;
use crate::protocol::BridgeError;

/// Built-in commands the core may run for the WebView: they do not touch a
/// replica's text behind its back or change permissions.
pub const CORE_EXECUTABLE: &[&str] = &[ids::RESTART_SERVERS];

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
                    CommandSource::BuiltIn => None,
                },
                core: core_executable(&c.handler, &c.id),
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
        self.ide
            .execute_command(id, active)
            .map_err(BridgeError::Refused)?;
        Ok(CommandRun::Done)
    }
}

fn core_executable(handler: &CommandHandler, id: &str) -> bool {
    match handler {
        CommandHandler::Action(_) => true,
        CommandHandler::BuiltIn => CORE_EXECUTABLE.contains(&id),
    }
}
