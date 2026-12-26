//! Conversation tabs (AW-008, spec 5.2): what an open conversation shows,
//! read from the core's conversation store and the AI host's runs.
//!
//! A tab reads only when it is drawn and something changed (the
//! `conversations` or `ai` invalidation). Turns are paged from the store:
//! the newest [`PAGE`] first, older pages on request, at most
//! [`MAX_LOADED`] in memory. The transcript is read-only text laid out by
//! the editor view; nothing in it is a control. Links come from the core,
//! which only names non-secret files of the open folders (W3). The
//! newest run linked to the conversation is shown with its state; what it
//! waits for is approved in first-party dialogs, never in the transcript
//! (W2). Closing a tab drops this state and nothing else: runs belong to
//! the AI host.

use std::collections::BTreeMap;

use ide_core::Ide;
use ide_core::ai::run::RunId;
use ide_core::conversation_store::{ConversationId, StoredTurn, TurnKind};

use super::ai::{self, AgentView, AnswerLink, Look, MAX_LINKS, MAX_TURN_BYTES, Transcript, cut};

/// Turns read at a time.
pub const PAGE: usize = 64;
/// Most turns a tab keeps in memory; older ones are read again on request.
pub const MAX_LOADED: usize = 512;
/// Most tabs with state (the tab type allows at most 32 a window).
pub const MAX_TABS: usize = ide_core::ai_workbench::MAX_CONVERSATION_TABS as usize;
/// Longest prompt, as the agent's objective allows.
pub const MAX_PROMPT_CHARS: usize = ide_core::ai::agent::MAX_OBJECTIVE_CHARS;

/// What the person is writing in a conversation (or a new one).
#[derive(Debug, Clone, Default)]
pub struct Composer {
    pub input: String,
    /// The run may propose changes to files (else it may only look).
    pub writes: bool,
    pub accept_unknown_cost: bool,
    /// A path to reference, resolved by the core before it is inserted.
    pub reference: String,
    /// Ask the model (the chat, AW-009) instead of starting an agent run.
    pub ask: bool,
    /// Project files ticked for the next run (AW-015). Never kept for a
    /// later one.
    pub files: Vec<std::path::PathBuf>,
}

impl Composer {
    /// The prompt to send, if there is one within bounds.
    pub fn prompt(&self) -> Option<String> {
        let text = self.input.trim();
        (!text.is_empty() && text.chars().count() <= MAX_PROMPT_CHARS).then(|| text.to_owned())
    }

    /// Insert `@path` for a file the core names as a link (a non-secret
    /// file of an open folder); refuse anything else.
    pub fn insert_reference(&mut self, ide: &Ide) -> Result<(), String> {
        let wanted = self.reference.trim();
        if wanted.is_empty() {
            return Err("type a path in the folder first".into());
        }
        let link = ide
            .ai_answer_links(wanted)
            .into_iter()
            .find_map(|l| match l {
                ide_core::ai_links::AnswerLink::File { text, .. } if text == wanted => Some(text),
                _ => None,
            })
            .ok_or_else(|| format!("`{wanted}` is not a file the AI may see in this folder"))?;
        if !self.input.is_empty() && !self.input.ends_with(char::is_whitespace) {
            self.input.push(' ');
        }
        self.input.push('@');
        self.input.push_str(&link);
        self.input.push(' ');
        self.reference.clear();
        Ok(())
    }
}

/// One open conversation.
#[derive(Debug, Default)]
pub struct ConversationTab {
    pub title: String,
    /// The conversation's model (`provider/model`), or the agent route.
    pub model: Option<String>,
    /// Turns in the conversation.
    pub total: u32,
    /// Index of the first loaded turn.
    pub loaded_from: u32,
    turns: Vec<StoredTurn>,
    pub transcript: Transcript,
    pub links: Vec<AnswerLink>,
    /// References to Sorite's results in the model's text (AW-011): test
    /// runs, profiles, changes, evidence of this conversation's agent
    /// sessions, views. The core resolves them.
    pub references: Vec<ide_core::ai_references::AnswerReference>,
    /// The newest run linked to the conversation, and what it shows.
    pub run: Option<RunId>,
    pub agent: Option<AgentView>,
    pub live: bool,
    /// The chat's answer being written in this conversation, if any.
    pub chat_live: Option<String>,
    pub problem: Option<String>,
    /// The conversation no longer exists.
    pub gone: bool,
    pub composer: Composer,
    /// Store reads, for tests (nothing is read while nothing changed).
    pub reads: u64,
    stale: bool,
    built: bool,
    /// Names in the model's text being resolved across the workspace
    /// (P4-011): the text they were asked for and the lookup.
    symbols: Option<(String, ide_core::ai_links::SymbolLinkLookup)>,
    /// Links from that lookup, kept apart from the outline's and files'.
    symbol_links: Vec<AnswerLink>,
    /// When a stale lookup was last asked again (at most every 2 s).
    asked: Option<std::time::Instant>,
}

impl ConversationTab {
    /// The strip title: the conversation's, marked while a run works.
    pub fn strip_title(&self) -> String {
        if self.live {
            format!("{} (working)", self.title)
        } else {
            self.title.clone()
        }
    }

    /// Read again if something changed since the last read.
    pub fn refresh(&mut self, ide: &mut Ide, id: &ConversationId) {
        self.poll_symbol_links(ide);
        if self.built && !self.stale {
            return;
        }
        self.stale = false;
        self.built = true;
        self.problem = None;
        let Some(summary) = ide.conversation(id) else {
            self.gone = true;
            self.live = false;
            return;
        };
        self.gone = false;
        self.title = summary.title;
        self.model = summary.model;
        let total = summary.turns;
        if total < self.total || self.turns.is_empty() {
            // First read, or turns went away: the newest page.
            self.turns.clear();
            self.loaded_from = total.saturating_sub(PAGE as u32);
            self.read(ide, id, self.loaded_from, total);
        } else if total > self.total {
            let end = self.loaded_from + self.turns.len() as u32;
            self.read(ide, id, end, total);
        }
        self.total = total;
        self.trim();
        self.follow_run(ide, id);
        self.build(ide, id);
    }

    /// Read the page before the loaded turns.
    pub fn earlier(&mut self, ide: &mut Ide, id: &ConversationId) {
        if self.loaded_from == 0 {
            return;
        }
        if self.turns.len() + PAGE > MAX_LOADED {
            self.problem = Some(format!(
                "A tab shows at most {MAX_LOADED} messages; export the conversation to read all of it"
            ));
            return;
        }
        let from = self.loaded_from.saturating_sub(PAGE as u32);
        let mut older = Vec::new();
        self.reads += 1;
        match ide.conversation_turns(id, from, (self.loaded_from - from) as usize) {
            Ok(page) => older = page.turns,
            Err(err) => self.problem = Some(err),
        }
        older.append(&mut self.turns);
        self.turns = older;
        self.loaded_from = from;
        self.build(ide, id);
    }

    fn read(&mut self, ide: &mut Ide, id: &ConversationId, mut from: u32, to: u32) {
        while from < to {
            self.reads += 1;
            let count = ((to - from) as usize).min(256);
            match ide.conversation_turns(id, from, count) {
                Ok(page) if !page.turns.is_empty() => {
                    from += page.turns.len() as u32;
                    self.turns.extend(page.turns);
                }
                Ok(_) => break,
                Err(err) => {
                    self.problem = Some(err);
                    break;
                }
            }
        }
    }

    /// Keep at most [`MAX_LOADED`] turns, the newest.
    fn trim(&mut self) {
        let extra = self.turns.len().saturating_sub(MAX_LOADED);
        if extra > 0 {
            self.turns.drain(..extra);
            self.loaded_from += extra as u32;
        }
    }

    fn follow_run(&mut self, ide: &Ide, id: &ConversationId) {
        let newest = ide
            .ai()
            .agent_runs()
            .filter(|(_, s)| s.conversation.as_ref() == Some(id))
            .max_by_key(|(run, _)| *run);
        self.run = newest.map(|(run, _)| run);
        self.live = newest.is_some_and(|(_, s)| s.live());
        self.agent = newest.and_then(|(_, s)| s.agent.run.as_ref().map(ai::agent_view));
        let chat = &ide.ai().chat;
        self.chat_live =
            (chat.job.is_some() && chat.conversation.as_ref() == Some(id)).then(|| {
                chat.turns
                    .last()
                    .filter(|t| t.role == ide_core::ai_session::Role::Assistant)
                    .map(|t| t.text.clone())
                    .unwrap_or_default()
            });
    }

    /// Take the workspace symbol links when they have arrived; ask again
    /// (at most every 2 s) when the index or the documents changed.
    fn poll_symbol_links(&mut self, ide: &Ide) {
        use ide_core::ai_links::SymbolLinks;
        let Some((text, lookup)) = &self.symbols else {
            return;
        };
        match ide.answer_symbol_links(lookup) {
            SymbolLinks::Pending => {}
            SymbolLinks::Ready(found) => {
                self.symbol_links = symbol_answer_links(ide, found);
                self.symbols = None;
                self.merge_symbol_links();
            }
            SymbolLinks::Stale => {
                let now = std::time::Instant::now();
                if self
                    .asked
                    .is_none_or(|t| now.duration_since(t) >= std::time::Duration::from_secs(2))
                {
                    let text = text.clone();
                    self.asked = Some(now);
                    self.symbols = ide
                        .request_answer_symbol_links(&text)
                        .map(|lookup| (text, lookup));
                }
            }
            SymbolLinks::Failed(_) => self.symbols = None,
        }
    }

    fn merge_symbol_links(&mut self) {
        for link in &self.symbol_links {
            if self.links.len() >= MAX_LINKS * 4 {
                break;
            }
            if !self.links.iter().any(|l| l.label == link.label) {
                self.links.push(link.clone());
            }
        }
    }

    fn build(&mut self, ide: &Ide, id: &ConversationId) {
        let mut text = Transcript::default();
        let mut links = Vec::new();
        let mut model_text = String::new();
        if self.loaded_from > 0 {
            text.push(
                &format!("{} earlier messages not shown", self.loaded_from),
                Look::Muted,
            );
            text.push("", Look::Plain);
        }
        for (i, turn) in self.turns.iter().enumerate() {
            if i > 0 {
                text.push("", Look::Plain);
            }
            let (who, model) = match turn.kind {
                TurnKind::Prompt => ("You", false),
                TurnKind::Answer => ("AI", true),
                TurnKind::Plan => ("Plan (the model's words)", true),
                TurnKind::RunSummary => ("Agent run", true),
                TurnKind::Note => ("Note", false),
            };
            text.push(who, Look::Heading);
            let body = cut(&turn.text, MAX_TURN_BYTES);
            match turn.kind {
                TurnKind::Note => text.push(&body, Look::Muted),
                TurnKind::Prompt => text.push(&body, Look::Plain),
                _ => text.push_answer(&body),
            }
            if model {
                collect_links(ide, &body, &mut links);
                if model_text.len() < MAX_TURN_BYTES {
                    model_text.push_str(&body);
                    model_text.push('\n');
                }
            }
        }
        if let Some(agent) = self.agent.as_ref().filter(|_| self.live) {
            text.push("", Look::Plain);
            text.push("Agent run (working)", Look::Heading);
            for line in 0..agent.log.lines() {
                text.push(agent.log.line(line), agent.log.look(line));
            }
            collect_links(ide, agent.log.text(), &mut links);
            if model_text.len() < MAX_TURN_BYTES {
                model_text.push_str(&cut(agent.log.text(), MAX_TURN_BYTES));
            }
        }
        self.references =
            ide.ai_answer_references(&model_text, &ide.conversation_agent_sessions(id));
        if let Some(answer) = &self.chat_live {
            text.push("", Look::Plain);
            text.push("AI (writing)", Look::Heading);
            text.push_answer(&cut(answer, MAX_TURN_BYTES));
        }
        let version = u64::from(self.loaded_from)
            ^ ((self.turns.len() as u64) << 20)
            ^ (u64::from(self.total) << 40)
            ^ self
                .agent
                .as_ref()
                .map_or(0, |a| a.log.version().rotate_left(7))
            ^ u64::from(self.live)
            ^ self
                .chat_live
                .as_ref()
                .map_or(0, |a| (a.len() as u64).rotate_left(13) | 1);
        self.transcript = text.stamped(self.transcript.version().wrapping_add(1) ^ version);
        self.links = links;
        // Names the outline does not know are looked up workspace-wide.
        if self.symbols.as_ref().is_none_or(|(t, _)| *t != model_text) {
            self.symbols = ide
                .request_answer_symbol_links(&model_text)
                .map(|lookup| (model_text, lookup));
            self.asked = Some(std::time::Instant::now());
        }
        self.merge_symbol_links();
    }

    pub fn loaded(&self) -> usize {
        self.turns.len()
    }
}

/// Links the core finds in model text: files of the open folders (not
/// ignored or secret) and symbols of the current outline. Model text is
/// never trusted to name anything else.
fn collect_links(ide: &Ide, text: &str, links: &mut Vec<AnswerLink>) {
    for link in ide.ai_answer_links(text) {
        let (label, path, line) = match link {
            ide_core::ai_links::AnswerLink::File { text, path, line } => {
                (text, path, line.map(|l| l as usize))
            }
            ide_core::ai_links::AnswerLink::Symbol { text, path, line } => {
                (text, path, Some(line as usize))
            }
            // Only the workspace lookup offers choices.
            ide_core::ai_links::AnswerLink::Choice { .. } => continue,
        };
        if links.len() >= MAX_LINKS * 4 {
            return;
        }
        if !links.iter().any(|l: &AnswerLink| l.label == label) {
            links.push(AnswerLink { label, path, line });
        }
    }
}

/// Workspace symbol links as the tab lists them: one declaration is a
/// link with the name; a name declared in several places is one link per
/// place, each saying where, so the person chooses (nothing is guessed).
fn symbol_answer_links(ide: &Ide, found: Vec<ide_core::ai_links::AnswerLink>) -> Vec<AnswerLink> {
    let shown = |path: &std::path::Path| match ide.owner_root(path) {
        Some(r) => path
            .strip_prefix(r.root())
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned(),
        None => path.display().to_string(),
    };
    let mut out = Vec::new();
    for link in found {
        match link {
            ide_core::ai_links::AnswerLink::Symbol { text, path, line } => out.push(AnswerLink {
                label: text,
                path,
                line: Some(line as usize),
            }),
            ide_core::ai_links::AnswerLink::Choice {
                text,
                places,
                truncated,
            } => {
                for place in places {
                    let mut label = format!("{text} in {}:{}", shown(&place.path), place.line);
                    if let Some(container) = &place.container {
                        label.push_str(&format!(" ({container})"));
                    }
                    out.push(AnswerLink {
                        label,
                        path: place.path,
                        line: Some(place.line as usize),
                    });
                }
                if truncated && let Some(last) = out.last_mut() {
                    last.label.push_str(" (more declarations are not listed)");
                }
            }
            ide_core::ai_links::AnswerLink::File { .. } => {}
        }
        if out.len() >= MAX_LINKS * 2 {
            break;
        }
    }
    out
}

/// The open tabs' state, by conversation, and the new-conversation draft.
#[derive(Debug, Default)]
pub struct ConversationTabs {
    tabs: BTreeMap<ConversationId, ConversationTab>,
    pub draft: Composer,
}

impl ConversationTabs {
    /// Something the tabs show changed.
    pub fn stale(&mut self) {
        for tab in self.tabs.values_mut() {
            tab.stale = true;
        }
    }

    /// The state of `id`'s tab, made when first drawn. Past [`MAX_TABS`]
    /// the state of another tab is dropped (it is read again when drawn).
    pub fn tab(&mut self, id: &ConversationId) -> &mut ConversationTab {
        if !self.tabs.contains_key(id) && self.tabs.len() >= MAX_TABS {
            let other = self.tabs.keys().next().cloned();
            if let Some(other) = other {
                self.tabs.remove(&other);
            }
        }
        self.tabs.entry(id.clone()).or_default()
    }

    pub fn get(&self, id: &ConversationId) -> Option<&ConversationTab> {
        self.tabs.get(id)
    }

    /// The tab closed: forget its state (and only that).
    pub fn close(&mut self, id: &ConversationId) {
        self.tabs.remove(id);
    }

    pub fn len(&self) -> usize {
        self.tabs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_trimmed_and_bounded() {
        let mut c = Composer::default();
        assert_eq!(c.prompt(), None);
        c.input = "  look at the parser \n".into();
        assert_eq!(c.prompt().as_deref(), Some("look at the parser"));
        c.input = "x".repeat(MAX_PROMPT_CHARS + 1);
        assert_eq!(c.prompt(), None);
    }

    #[test]
    fn a_working_run_marks_the_title() {
        let mut tab = ConversationTab {
            title: "Parser crash".into(),
            ..ConversationTab::default()
        };
        assert_eq!(tab.strip_title(), "Parser crash");
        tab.live = true;
        assert_eq!(tab.strip_title(), "Parser crash (working)");
    }
}
