//! The AI workbench's contributions and its lazy activation (AW-004,
//! ADR 0082, agentic workbench spec 7.1).
//!
//! The AI host registers the Sessions and Agents views, the conversation
//! tab type, the AI workbench commands, the agent activity status item and
//! the AI settings section, with the ids `sorite.ai` keeps when it becomes
//! a bundled extension at EM-011, **only while AI is enabled**: with AI
//! off none of them exists (the registry is the one a build without AI
//! has). The safety indicator is reserved core chrome, never contributed.
//!
//! Registering is metadata only. The workbench is **activated** on first
//! use (an AI workbench command, showing one of its views, or showing a
//! conversation tab), never by restoring a layout: restored views and tabs
//! are placeholders until shown. Activation is where the conversation
//! store opens (AW-005); it is recorded with its cause and how long it
//! took. Switching AI off unregisters everything and forgets activation.

use std::time::{Duration, Instant};

use ide_contracts::Origin;

use crate::Ide;
use crate::commands::{CommandDescriptor, CommandSource};
use crate::presentation::{
    Dock, Presentation, SettingsSectionDescriptor, Side, StatusItemDescriptor, StatusText,
    TabInstances, TabTypeDescriptor, ViewContent, ViewDescriptor,
};

/// The Sessions tool window (left bar): conversations of the workspace.
pub const SESSIONS_VIEW: &str = "sorite.ai.sessions";
/// The Agents tool window (right bar): agent runs and their controls.
pub const AGENTS_VIEW: &str = "sorite.ai.agents";
/// The conversation workspace tab type.
pub const CONVERSATION_TAB: &str = "sorite.ai.conversation";
/// The status item counting active agent runs (not the safety indicator).
pub const ACTIVITY_STATUS: &str = "sorite.ai.activity";
/// The AI settings section.
pub const SETTINGS_SECTION: &str = "sorite.ai";
/// Who carries out the AI workbench commands: the window (they show views
/// and open tabs); the core lists them only while AI is on.
pub const COMMAND_OWNER: &str = "sorite.ai";
/// The AI workbench commands: id and title.
pub const COMMANDS: &[(&str, &str)] = &[
    ("sorite.ai.newConversation", "New Conversation"),
    ("sorite.ai.showSessions", "Show Sessions"),
    ("sorite.ai.showAgents", "Show Agents"),
];
/// Most conversation tabs open at once in one window.
pub const MAX_CONVERSATION_TABS: u32 = 32;

/// What first used the AI workbench.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivationCause {
    Command(String),
    View(String),
    ConversationTab,
}

/// The first use, and how long activation took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activation {
    pub cause: ActivationCause,
    pub took: Duration,
}

/// Whether the contributions are registered and the workbench active.
#[derive(Debug, Default)]
pub(crate) struct AiWorkbench {
    registered: bool,
    activation: Option<Activation>,
}

fn entries() -> Vec<Presentation> {
    let view = |id: &str, title: &str, dock: Dock| {
        Presentation::View(ViewDescriptor {
            id: id.into(),
            title: title.into(),
            icon: Some("ai".into()),
            default_dock: dock,
            when: Vec::new(),
            content: ViewContent::BuiltIn,
            refresh_on: Vec::new(),
            badge: None,
            origin: Origin::BuiltIn,
        })
    };
    vec![
        view(SESSIONS_VIEW, "Sessions", Dock::Left),
        view(AGENTS_VIEW, "Agents", Dock::Right),
        Presentation::TabType(TabTypeDescriptor {
            id: CONVERSATION_TAB.into(),
            title: "Conversation".into(),
            icon: Some("ai".into()),
            content: ViewContent::BuiltIn,
            instances: TabInstances::Many {
                max: MAX_CONVERSATION_TABS,
            },
            describe: None,
            restore: true,
            confirm_close: false,
            origin: Origin::BuiltIn,
        }),
        Presentation::StatusItem(StatusItemDescriptor {
            id: ACTIVITY_STATUS.into(),
            side: Side::Right,
            priority: 50,
            command: Some("sorite.ai.showAgents".into()),
            text: StatusText::BuiltIn,
            tooltip: Some("Active agent runs".into()),
            origin: Origin::BuiltIn,
        }),
        Presentation::SettingsSection(SettingsSectionDescriptor {
            id: SETTINGS_SECTION.into(),
            title: "AI".into(),
            origin: Origin::BuiltIn,
        }),
    ]
}

/// Ids of every presentation entry the AI workbench registers.
pub fn presentation_ids() -> Vec<String> {
    entries().iter().map(|e| e.id().to_owned()).collect()
}

fn commands() -> Vec<CommandDescriptor> {
    COMMANDS
        .iter()
        .map(|(id, title)| CommandDescriptor::frontend(COMMAND_OWNER, id, title, "AI", &[]))
        .collect()
}

impl Ide {
    /// Register the AI workbench's contributions when AI is on and remove
    /// them when it is off. Called where the AI setting can change; does
    /// nothing when they already match.
    pub(crate) fn ai_workbench_sync(&mut self) {
        let want = self.ai_enabled();
        if want == self.ai_workbench.registered {
            return;
        }
        if want {
            // Commands first: the status item names one.
            for err in self.register_commands(commands()) {
                debug_assert!(false, "AI workbench command: {err}");
            }
            for entry in entries() {
                if let Err(err) = self.register_presentation(entry) {
                    debug_assert!(false, "AI workbench contribution: {err}");
                }
            }
        } else {
            for id in presentation_ids() {
                self.unregister_first_party_presentation(&id);
            }
            let owner = CommandSource::Frontend(COMMAND_OWNER.into());
            for (id, _) in COMMANDS {
                self.unregister_command(id, &owner);
            }
            self.ai_workbench.activation = None;
        }
        self.ai_workbench.registered = want;
    }

    /// Activate the AI workbench on its first use (the window calls this
    /// when an AI workbench command runs, one of its views is shown or a
    /// conversation tab is shown; never when a layout is restored).
    /// Refused while AI is off. Later calls return the first activation.
    pub fn activate_ai_workbench(&mut self, cause: ActivationCause) -> Result<Activation, String> {
        if !self.ai_enabled() || !self.ai_workbench.registered {
            return Err("AI is turned off".into());
        }
        if let Some(done) = &self.ai_workbench.activation {
            return Ok(done.clone());
        }
        let started = Instant::now();
        // AW-005 opens the conversation store here.
        let activation = Activation {
            cause,
            took: started.elapsed(),
        };
        self.ai_workbench.activation = Some(activation.clone());
        self.mark(crate::invalidations::Invalidation::Ai);
        Ok(activation)
    }

    /// The AI workbench's first use, if it has been used since AI was
    /// last switched on.
    pub fn ai_workbench_activation(&self) -> Option<&Activation> {
        self.ai_workbench.activation.as_ref()
    }
}
