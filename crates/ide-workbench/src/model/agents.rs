//! The Agents tool window's read model (AW-009, agentic workbench spec
//! 5.3): the AI host's agent runs, newest first, each with its state,
//! objective, conversation, current step, folders, files, what waits for
//! the person and its budget use, and the agent sessions (ADR 0076) that
//! act under a charter for a run. Read only while the window is shown and
//! after the core said AI state changed; hiding it stops reading, never a
//! run. Every figure is the host's; nothing is estimated.

use std::collections::BTreeMap;

use ide_core::Ide;
use ide_core::agent_sessions::{AgentSessionState, AgentSessionView};
use ide_core::ai::run::RunId;
use ide_core::contracts::wire::AgentSessionId;
use ide_core::conversation_store::ConversationId;

use super::ai::{AgentView, Waiting, agent_view};
use super::sessions::{Indicator, indicator_of};

/// Rows the window shows (the AI host keeps at most 8 live and 16 ended
/// runs).
pub const MAX_ROWS: usize = 50;

/// Which runs the window lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Filter {
    /// Every run of this workspace.
    #[default]
    Workspace,
    /// Runs of the conversation whose tab is focused (none: no runs).
    Conversation(Option<ConversationId>),
}

/// An agent session acting for a run, as the person sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub id: AgentSessionId,
    pub state: String,
    pub live: bool,
    pub paused: bool,
    /// "operations 3/40 · state-changing 1/10 · …".
    pub budget: String,
    /// Debug sessions, test runs, breakpoints and folders it owns.
    pub resources: Vec<String>,
    /// Operations dispatched whose effect may still arrive.
    pub in_flight: usize,
    pub minutes_left: u64,
}

/// One run.
#[derive(Debug, Clone, PartialEq)]
pub struct RunRow {
    pub run: RunId,
    pub indicator: Indicator,
    pub agent: AgentView,
    pub conversation: Option<(ConversationId, String)>,
    /// The newest activity entry: what it does now.
    pub current: Option<String>,
    pub roots: Vec<String>,
    pub writes: bool,
    pub live: bool,
    pub focused: bool,
    pub session: Option<SessionRow>,
}

impl RunRow {
    /// Whether it waits for the person.
    pub fn waiting(&self) -> bool {
        !matches!(self.agent.waiting, Waiting::Nothing | Waiting::Working)
    }
}

/// The window's state.
#[derive(Debug, Default)]
pub struct Agents {
    pub rows: Vec<RunRow>,
    pub filter: Filter,
    stale: bool,
    visible: bool,
    /// Reads, for tests: nothing is read while hidden.
    pub reads: u64,
}

impl Agents {
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Follow whether the window is shown; read when shown and stale.
    pub fn follow(&mut self, ide: &Ide, shown: bool) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        if shown && self.stale {
            self.stale = false;
            self.read(ide);
        }
    }

    pub fn set_filter(&mut self, ide: &Ide, filter: Filter) {
        if self.filter != filter {
            self.filter = filter;
            self.read(ide);
        }
    }

    fn read(&mut self, ide: &Ide) {
        self.reads += 1;
        let ai = ide.ai();
        let focused = ai.focused_agent_run();
        let workspace = ide.conversation_workspace();
        let sessions: BTreeMap<u64, AgentSessionView> = ide
            .agent_sessions()
            .into_iter()
            .map(|s| (s.charter.run(), s))
            .collect();
        let mut rows: Vec<RunRow> = ai
            .agent_runs()
            .filter(|(_, s)| s.workspace == workspace)
            .filter(|(_, s)| match &self.filter {
                Filter::Workspace => true,
                Filter::Conversation(id) => id.is_some() && s.conversation == *id,
            })
            .filter_map(|(run, slot)| {
                let agent_run = slot.agent.run.as_ref()?;
                let conversation = slot.conversation.as_ref().map(|id| {
                    let title = ide
                        .conversation(id)
                        .map_or_else(|| "Deleted conversation".into(), |c| c.title);
                    (id.clone(), title)
                });
                Some(RunRow {
                    run,
                    indicator: indicator_of(agent_run.state()),
                    agent: agent_view(agent_run),
                    conversation,
                    current: agent_run.activity().last().map(|a| a.text.clone()),
                    roots: slot
                        .roots
                        .iter()
                        .map(|(p, _)| p.display().to_string())
                        .collect(),
                    writes: slot.writes,
                    live: slot.live(),
                    focused: focused == Some(run),
                    session: sessions.get(&run.0).map(session_row),
                })
            })
            .collect();
        rows.sort_by_key(|r| (!r.live, std::cmp::Reverse(r.run)));
        rows.truncate(MAX_ROWS);
        self.rows = rows;
    }

    /// Runs waiting for the person (the window's badge).
    pub fn waiting(ide: &Ide) -> u32 {
        ide.ai()
            .agent_runs()
            .filter(|(_, s)| s.live())
            .filter(|(_, s)| {
                s.agent
                    .run
                    .as_ref()
                    .is_some_and(|r| indicator_of(r.state()) == Indicator::NeedsApproval)
            })
            .count() as u32
    }
}

fn session_row(s: &AgentSessionView) -> SessionRow {
    let b = s.charter.budgets();
    let c = &s.counters;
    let budget = format!(
        "operations {}/{} · state-changing {}/{} · launches {}/{} · output {} KiB",
        c.operations,
        b.operations,
        c.state_changing,
        b.state_changing,
        c.launches,
        b.launches,
        c.output_bytes / 1024
    );
    let resources = s
        .ledger
        .iter()
        .map(|r| {
            use ide_core::agent_sessions::OwnedResource as R;
            match r {
                R::DebugSession(id) => format!("debug session {id}"),
                R::Breakpoint(id) => format!("breakpoint {id}"),
                R::TestRun(id) => format!("test run {id}"),
                R::Capture(id) => format!("capture {id}"),
                R::TempFolder(p) => format!("temporary folder {}", p.display()),
                R::LanguageServerHold(l) => format!("language server {l}"),
            }
        })
        .collect();
    SessionRow {
        id: s.id,
        state: session_state(&s.state),
        live: !matches!(
            s.state,
            AgentSessionState::Draining(_) | AgentSessionState::Closed(_)
        ),
        paused: matches!(s.state, AgentSessionState::Paused { .. }),
        budget,
        resources,
        in_flight: s.in_flight.len(),
        minutes_left: s.remaining.as_secs() / 60,
    }
}

pub fn session_state(state: &AgentSessionState) -> String {
    match state {
        AgentSessionState::Requested => "Waiting for its charter".into(),
        AgentSessionState::Active => "Active".into(),
        AgentSessionState::Paused { keep_reading, why } => {
            if *keep_reading {
                format!("Interrupted ({why}); may still read")
            } else {
                format!("Interrupted ({why})")
            }
        }
        AgentSessionState::TakenOver => "Taken over by you".into(),
        AgentSessionState::Draining(why) => format!("Ending: {why:?}"),
        AgentSessionState::Closed(why) => format!("Ended: {why:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_states_read_as_words() {
        assert_eq!(session_state(&AgentSessionState::Active), "Active");
        assert_eq!(
            session_state(&AgentSessionState::Paused {
                keep_reading: true,
                why: "interrupted by you".into()
            }),
            "Interrupted (interrupted by you); may still read"
        );
    }
}
