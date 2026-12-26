//! The Sessions tool window's read model (AW-007, agentic workbench spec
//! 5.1): the conversations of the workspace (or of all), newest activity
//! first, with an indicator derived from the AI host's runs, never stored.
//! Read only while the view is shown and only after the core said
//! conversations or AI state changed; opening an item never starts a run.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ide_core::Ide;
use ide_core::conversation_store::{ConversationId, ConversationSummary};

/// Rows the list holds (the store keeps at most 2,000 conversations; the
/// list is drawn virtualised).
pub const MAX_ROWS: usize = 2_000;

/// A conversation's indicator, derived from its runs (spec 4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indicator {
    /// No run yet.
    Idle,
    /// A run is working.
    Active,
    /// A run waits for the person.
    NeedsApproval,
    /// The last run was stopped, revoked or lost at shutdown.
    Interrupted,
    Failed,
    Completed,
}

impl Indicator {
    pub fn label(self) -> &'static str {
        match self {
            Indicator::Idle => "No runs",
            Indicator::Active => "Working",
            Indicator::NeedsApproval => "Needs approval",
            Indicator::Interrupted => "Interrupted",
            Indicator::Failed => "Failed",
            Indicator::Completed => "Completed",
        }
    }
}

/// One row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub id: ConversationId,
    pub title: String,
    pub indicator: Indicator,
    /// "5 min ago".
    pub activity: String,
    /// Branch or revision, and "worktree" for a linked worktree, from the
    /// newest run's association.
    pub branch: Option<String>,
    pub turns: u32,
    pub archived: bool,
    /// Created in another workspace (shown with "all workspaces").
    pub elsewhere: bool,
}

/// The list's filters and rows.
#[derive(Debug, Default)]
pub struct Sessions {
    pub rows: Vec<SessionRow>,
    pub query: String,
    /// Search turn text too, not only titles.
    pub search_text: bool,
    pub all_workspaces: bool,
    pub archived: bool,
    /// The text search stopped at its budget.
    pub partial: bool,
    /// The text is still being searched; the rows are what is known.
    pub searching: bool,
    /// The store did not open (AI off or not active) or failed to read.
    pub problem: Option<String>,
    stale: bool,
    visible: bool,
    /// Reads, for tests: nothing is read while hidden.
    pub reads: u64,
}

impl Sessions {
    pub fn stale(&mut self) {
        self.stale = true;
    }

    /// Follow whether the view is shown; read when shown and stale.
    pub fn follow(&mut self, ide: &mut Ide, shown: bool) {
        if shown && !self.visible {
            self.stale = true;
        }
        self.visible = shown;
        if shown && self.stale {
            self.stale = false;
            self.read(ide);
        }
    }

    /// Change a filter and read again.
    pub fn set_filters(
        &mut self,
        ide: &mut Ide,
        query: String,
        search_text: bool,
        all_workspaces: bool,
        archived: bool,
    ) {
        self.query = query;
        self.search_text = search_text;
        self.all_workspaces = all_workspaces;
        self.archived = archived;
        self.read(ide);
    }

    fn read(&mut self, ide: &mut Ide) {
        self.reads += 1;
        self.partial = false;
        self.searching = false;
        self.problem = None;
        if ide.conversations_open().is_none() {
            self.rows.clear();
            self.problem = Some("Sorite AI is not active".into());
            return;
        }
        let list = if self.query.trim().is_empty() {
            ide.conversation_list(self.archived, self.all_workspaces)
        } else {
            match ide.conversation_search(&self.query, self.search_text, self.all_workspaces) {
                Ok(found) => {
                    self.partial = found.partial;
                    self.searching = found.searching;
                    found
                        .hits
                        .into_iter()
                        .filter(|c| c.archived == self.archived)
                        .collect()
                }
                Err(err) => {
                    self.problem = Some(err);
                    Vec::new()
                }
            }
        };
        let here = ide.conversation_workspace();
        let now = SystemTime::now();
        self.rows = list
            .into_iter()
            .take(MAX_ROWS)
            .map(|c| row(ide, &c, &here, now))
            .collect();
        // What may still be lost comes before what is lost already.
        if let Some(unsaved) = ide.conversations_unsaved().first()
            && self.problem.is_none()
        {
            self.problem = Some(format!(
                "{unsaved}. Sorite tries again with your next message"
            ));
        }
        let damaged = ide.conversation_problems().len();
        if damaged > 0 && self.problem.is_none() {
            self.problem = Some(format!(
                "{damaged} damaged conversation{} could not be read",
                if damaged == 1 { "" } else { "s" }
            ));
        }
    }

    /// How many conversations wait for the person (the view's badge).
    pub fn needing_approval(&self) -> usize {
        self.rows
            .iter()
            .filter(|r| r.indicator == Indicator::NeedsApproval)
            .count()
    }
}

/// The indicator of conversation `id`, from the runs the AI host holds:
/// the newest run linked to it decides.
pub fn indicator(ide: &Ide, id: &ConversationId) -> Indicator {
    let Some((_, slot)) = ide
        .ai()
        .agent_runs()
        .filter(|(_, s)| s.conversation.as_ref() == Some(id))
        .max_by_key(|(run, _)| *run)
    else {
        return Indicator::Idle;
    };
    slot.agent
        .run
        .as_ref()
        .map_or(Indicator::Idle, |r| indicator_of(r.state()))
}

/// The indicator of a run in `state`.
pub fn indicator_of(state: &ide_core::ai::agent::AgentState) -> Indicator {
    use ide_core::ai::agent::AgentState;
    match state {
        AgentState::PlanReady { .. }
        | AgentState::NeedsApproval { .. }
        | AgentState::ReviewingProposal { .. }
        | AgentState::Paused { .. } => Indicator::NeedsApproval,
        AgentState::Planning | AgentState::Working | AgentState::RunningTool { .. } => {
            Indicator::Active
        }
        AgentState::Stopped { .. } => Indicator::Interrupted,
        AgentState::Failed { .. } => Indicator::Failed,
        AgentState::Finished { .. } => Indicator::Completed,
    }
}

fn row(ide: &Ide, c: &ConversationSummary, here: &str, now: SystemTime) -> SessionRow {
    let at = UNIX_EPOCH + Duration::from_secs(c.last_activity);
    let branch = c.association.as_ref().and_then(|a| {
        let repo = a.repositories.first()?;
        let mut text = repo.revision.clone()?;
        if repo.linked_worktree {
            text.push_str(" (worktree)");
        }
        Some(text)
    });
    SessionRow {
        id: c.id.clone(),
        title: c.title.clone(),
        indicator: indicator(ide, &c.id),
        activity: super::history::age(at, now),
        branch,
        turns: c.turns,
        archived: c.archived,
        elsewhere: c.workspace != here,
    }
}

/// The second line of a row: activity, branch, turns.
pub fn detail(row: &SessionRow) -> String {
    let mut parts = vec![row.activity.clone()];
    if let Some(branch) = &row.branch {
        parts.push(branch.clone());
    }
    parts.push(format!(
        "{} message{}",
        row.turns,
        if row.turns == 1 { "" } else { "s" }
    ));
    if row.elsewhere {
        parts.push("other workspace".into());
    }
    parts.join(" · ")
}

/// A file name for an export of `title` (letters, digits, `-`).
pub fn export_name(title: &str, extension: &str) -> String {
    let mut name: String = title
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    while name.contains("--") {
        name = name.replace("--", "-");
    }
    let name = name.trim_matches('-');
    let name: String = name.chars().take(60).collect();
    let name = if name.is_empty() {
        "conversation".to_owned()
    } else {
        name
    };
    format!("{name}.{extension}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_names_are_plain() {
        assert_eq!(export_name("Fix the build!", "md"), "Fix-the-build.md");
        assert_eq!(export_name("../..", "json"), "conversation.json");
        assert_eq!(export_name(&"x".repeat(200), "md").len(), 63);
    }

    #[test]
    fn details_name_what_is_known() {
        let row = SessionRow {
            id: ConversationId::parse("a1").unwrap(),
            title: "t".into(),
            indicator: Indicator::Idle,
            activity: "just now".into(),
            branch: Some("main".into()),
            turns: 1,
            archived: false,
            elsewhere: true,
        };
        assert_eq!(
            detail(&row),
            "just now · main · 1 message · other workspace"
        );
    }
}
