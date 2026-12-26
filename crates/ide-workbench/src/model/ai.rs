//! The AI tool window's model (NF-020): the chat and the agent of the
//! core's AI session (`ide_core::ai_session`) as text the window draws,
//! and the wording of every first-party confirmation.
//!
//! The core owns every request: it prepares one, the window shows the
//! exact preview, and the core sends the sealed request only after the
//! person confirms it. Edit answers and agent proposals become reviews;
//! nothing changes until they are applied. This model only reads that
//! state and keeps what the window's own fields hold (the message being
//! typed, the agent's objective, the tab).
//!
//! Text from people and models (questions, answers, plans, activity) is
//! a [`Transcript`]: a read-only document the editor view lays out, so it
//! is shaped, selectable and exposed to assistive technology like any
//! editor text. Paths in answers are never trusted: only files of the
//! core's own file list (inside the folder, not ignored) that are not
//! secret become links.

use std::ops::Range;
use std::path::{Path, PathBuf};

use ide_core::Ide;
use ide_core::ai::agent::{ActivityKind, AgentLimits, AgentRun, AgentState};
use ide_core::ai::commands::AiCommand;
use ide_core::ai::registry::Purpose;
use ide_core::ai_session::{Preview, Role, Setup};
use ide_core::commands::ids;
use ide_editor_view::{LineDeco, Rgba, Source};

/// Conversation turns shown (the newest); earlier ones are counted.
pub const MAX_TURNS: usize = 200;
/// Longest turn shown; a longer one is cut with a note.
pub const MAX_TURN_BYTES: usize = 256 * 1024;
/// Longest request text shown in the preview (the core's context budget
/// keeps real requests well below it).
pub const MAX_PREVIEW_BYTES: usize = 2 * 1024 * 1024;
/// Agent activity lines shown (the newest).
pub const MAX_ACTIVITY: usize = 300;
/// Most links offered for one answer.
pub const MAX_LINKS: usize = 20;
/// Longest message, instruction or objective the window accepts.
pub const MAX_INPUT_BYTES: usize = 32 * 1024;

/// The core's command ids that prepare an AI request (a preview opens).
pub const AI_REQUESTS: [(&str, AiCommand); 11] = [
    (ids::EXPLAIN_SELECTION, AiCommand::ExplainSelection),
    (ids::AI_EXPLAIN_SYMBOL, AiCommand::ExplainSymbol),
    (ids::AI_EXPLAIN_DIAGNOSTIC, AiCommand::ExplainDiagnostic),
    (ids::AI_SUGGEST_FIX, AiCommand::SuggestFix),
    (ids::AI_GENERATE_TESTS, AiCommand::GenerateTests),
    (ids::AI_REVIEW_CHANGES, AiCommand::ReviewChanges),
    (
        ids::AI_EXPLAIN_BUILD_FAILURE,
        AiCommand::ExplainBuildFailure,
    ),
    (ids::AI_EXPLAIN_TEST_FAILURE, AiCommand::ExplainTestFailure),
    (ids::AI_EXPLAIN_DEBUGGER, AiCommand::ExplainDebuggerState),
    (ids::AI_EXPLAIN_PREDICTION, AiCommand::ExplainPrediction),
    (ids::AI_DEBUG_FIX, AiCommand::DebugFix),
];

/// The request a command id prepares, if it is one.
pub fn request_for(id: &str) -> Option<AiCommand> {
    AI_REQUESTS.iter().find(|(i, _)| *i == id).map(|(_, c)| *c)
}

/// Commands about the debugger need the separate debugger-sharing
/// permission.
pub fn needs_debugger(command: AiCommand) -> bool {
    matches!(
        command,
        AiCommand::ExplainDebuggerState | AiCommand::ExplainPrediction | AiCommand::DebugFix
    )
}

pub fn role_label(role: Role) -> &'static str {
    match role {
        Role::User => "You",
        Role::Assistant => "AI",
        Role::Note => "Note",
    }
}

/// What the agent tab says about the run's step.
pub fn step_text(state: &AgentState) -> String {
    match state {
        AgentState::PlanReady { .. } => "Plan ready for approval".into(),
        AgentState::Paused { .. } => "Paused".into(),
        AgentState::NeedsApproval { plan, .. } => format!("Waiting for approval: {}", plan.label),
        AgentState::ReviewingProposal { .. } => "Proposed changes are ready to review".into(),
        AgentState::Finished { .. } => "Finished".into(),
        s => capitalised(&s.label()),
    }
}

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `text` at most `max` bytes, cut at a character boundary with a note.
pub fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n[… {} more bytes not shown]",
        &text[..end],
        text.len() - end
    )
}

// ---- answers ----------------------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum Block<'a> {
    Prose(&'a str),
    Code { tag: &'a str, code: &'a str },
}

/// Split Markdown-ish text into prose and fenced code blocks. An unclosed
/// fence (still streaming) is code.
pub fn split_blocks(text: &str) -> Vec<Block<'_>> {
    let mut blocks = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("```") {
        let prose = rest[..start].trim_matches('\n');
        if !prose.is_empty() {
            blocks.push(Block::Prose(prose));
        }
        let after = &rest[start + 3..];
        let (tag, body) = after.split_once('\n').unwrap_or((after, ""));
        match body.find("```") {
            Some(end) => {
                blocks.push(Block::Code {
                    tag: tag.trim(),
                    code: body[..end].trim_end_matches('\n'),
                });
                rest = &body[end + 3..];
            }
            None => {
                blocks.push(Block::Code {
                    tag: tag.trim(),
                    code: body.trim_end_matches('\n'),
                });
                rest = "";
            }
        }
    }
    let prose = rest.trim_matches('\n');
    if !prose.is_empty() {
        blocks.push(Block::Prose(prose));
    }
    blocks
}

// ---- transcripts ------------------------------------------------------------

/// How a transcript line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Who speaks, or a section's title.
    Heading,
    Plain,
    /// Notes, fences, times: secondary.
    Muted,
    /// Inside a fenced code block.
    Code,
    /// A line a proposal adds, or removes.
    Added,
    Removed,
}

/// Read-only text with a look per line: the conversation, the agent's
/// log or a request preview, laid out by the editor view.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transcript {
    text: String,
    starts: Vec<usize>,
    looks: Vec<Look>,
    /// Moves with every change, for the view's caches.
    version: u64,
}

impl Transcript {
    pub fn push(&mut self, line: &str, look: Look) {
        for part in line.split('\n') {
            self.starts.push(self.text.len());
            self.text.push_str(part.trim_end_matches('\r'));
            self.text.push('\n');
            self.looks.push(look);
        }
    }

    /// `text` with fenced code shown as code and fences muted.
    pub fn push_answer(&mut self, text: &str) {
        for block in split_blocks(text) {
            match block {
                Block::Prose(prose) => self.push(prose, Look::Plain),
                Block::Code { tag, code } => {
                    self.push(&format!("```{tag}"), Look::Muted);
                    if !code.is_empty() {
                        self.push(code, Look::Code);
                    }
                    self.push("```", Look::Muted);
                }
            }
        }
    }

    pub fn lines(&self) -> usize {
        self.starts.len().max(1)
    }

    pub fn line(&self, i: usize) -> &str {
        let Some(&start) = self.starts.get(i) else {
            return "";
        };
        let end = self.starts.get(i + 1).map_or(self.text.len(), |&e| e);
        self.text[start..end].trim_end_matches('\n')
    }

    pub fn look(&self, i: usize) -> Look {
        self.looks.get(i).copied().unwrap_or(Look::Plain)
    }

    pub fn is_empty(&self) -> bool {
        self.starts.is_empty()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn stamped(mut self, version: u64) -> Self {
        self.version = version;
        self
    }
}

/// A transcript as a document for the editor view.
#[derive(Debug)]
pub struct TranscriptSource<'a> {
    pub text: &'a Transcript,
    pub heading: Rgba,
    pub muted: Rgba,
    pub code: Rgba,
    pub added: Rgba,
    pub removed: Rgba,
}

impl Source for TranscriptSource<'_> {
    fn revision(&self) -> u64 {
        self.text.version
    }

    fn len_lines(&self) -> usize {
        self.text.lines()
    }

    fn line_len(&self, line: usize) -> usize {
        self.text.line(line).len()
    }

    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let text = self.text.line(line);
        let mut b = byte.min(text.len());
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        b
    }

    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        out.push_str(&self.text.line(line)[range]);
    }

    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco) {
        match self.text.look(line) {
            Look::Plain => {}
            Look::Heading => out.spans.push((range, self.heading)),
            Look::Muted => out.spans.push((range, self.muted)),
            Look::Code => out.spans.push((range, self.code)),
            Look::Added => out.spans.push((range, self.added)),
            Look::Removed => out.spans.push((range, self.removed)),
        }
    }
}

// ---- reviews ---------------------------------------------------------------

/// A proposal under review as one document: its explanation and evidence
/// (the model's words), then each file and each edit's lines before and
/// after. Returns the first line of each `(file, edit)` too, so the list
/// beside it can bring an edit into view.
pub fn review_text(
    explanation: &str,
    evidence: &[String],
    files: &[ide_core::transaction::FilePreview],
    shown: impl Fn(&Path) -> String,
) -> (Transcript, Vec<Vec<usize>>) {
    let mut t = Transcript::default();
    if !explanation.is_empty() {
        t.push(&cut(explanation, MAX_TURN_BYTES), Look::Plain);
    }
    for e in evidence {
        t.push(&cut(e, MAX_TURN_BYTES), Look::Muted);
    }
    t.push(
        "Changes go into editor buffers. Nothing is saved until you save.",
        Look::Muted,
    );
    let mut starts = Vec::with_capacity(files.len());
    for file in files {
        t.push("", Look::Plain);
        let name = shown(&file.path);
        t.push(
            &if file.is_new {
                format!("{name} (new file)")
            } else {
                name
            },
            Look::Heading,
        );
        let mut lines = Vec::with_capacity(file.edits.len());
        for edit in &file.edits {
            lines.push(t.starts.len());
            t.push(&format!("line {}", edit.line + 1), Look::Muted);
            for line in cut(&edit.before, MAX_TURN_BYTES).lines() {
                t.push(&format!("- {line}"), Look::Removed);
            }
            for line in cut(&edit.after, MAX_TURN_BYTES).lines() {
                t.push(&format!("+ {line}"), Look::Added);
            }
        }
        starts.push(lines);
    }
    (t, starts)
}

// ---- confirmations ------------------------------------------------------------

/// A first-party confirmation: worded here, Cancel by default, drawn by
/// the application above every view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Confirmation {
    pub title: String,
    pub body: String,
    /// The confirming button.
    pub confirm: String,
}

/// What sending preview `p` says before anything leaves the machine
/// (the WebView host's native confirmation, word for word).
pub fn send_confirmation(p: &Preview) -> Confirmation {
    let prepared = &p.prepared;
    let files: Vec<String> = prepared
        .shared_files()
        .iter()
        .filter_map(|(path, _)| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .collect();
    let mut body = format!(
        "“{}” will be sent to {}, exactly as the preview shows.",
        prepared.title,
        prepared.destination()
    );
    if !files.is_empty() {
        body.push_str(&format!("\n\nFiles shared: {}.", files.join(", ")));
    }
    let history = prepared.request.messages.len().saturating_sub(1);
    if history > 0 {
        body.push_str(&format!(
            "\nIt includes {history} earlier message(s) of this conversation."
        ));
    }
    let redactions = prepared.bundle.redactions();
    if redactions > 0 {
        body.push_str(&format!(
            "\n{redactions} secret-looking value(s) were replaced with [REDACTED]."
        ));
    }
    body.push_str(&format!(
        "\n\nInput size: {}. No file changes without your review.",
        prepared.estimated_input.label()
    ));
    Confirmation {
        title: "Send this request?".into(),
        body,
        confirm: "Send".into(),
    }
}

/// What approving the agent's plan or its task says, or None when
/// nothing waits for approval.
pub fn agent_confirmation(run: &AgentRun) -> Option<Confirmation> {
    match run.state() {
        AgentState::PlanReady { .. } => Some(Confirmation {
            title: "Approve the agent's plan?".into(),
            body: format!(
                "The agent may then read files in this folder (not ignored or secret files) and send what it reads to {}. Changes are proposals you review, and each task needs your approval.",
                run.destination()
            ),
            confirm: "Approve".into(),
        }),
        AgentState::NeedsApproval { plan, .. } => Some(Confirmation {
            title: format!("Run “{}”?", plan.label),
            body: format!(
                "{}\n\nIt runs with your workspace trust. Its actual exit status and test results are reported back.",
                plan.details
                    .iter()
                    .map(|d| format!("• {d}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
            confirm: "Run".into(),
        }),
        _ => None,
    }
}

/// The folder's opt-in for inline suggestions.
pub fn inline_confirmation(destination: &str, remote: bool) -> Confirmation {
    let mut body = format!(
        "Each suggestion sends about 50 lines around the caret of the file you are editing to {destination}. Ignored and secret files are never sent, and nothing is saved."
    );
    if remote {
        body.push_str("\n\nThis provider is not on this computer. Automatic suggestions also need `auto_remote = true` under [ai.inline].");
    }
    body.push_str("\n\nEnds when you close Sorite, switch folders, change permissions or choose AI: Stop Inline Suggestions.");
    Confirmation {
        title: "Allow inline suggestions in this folder?".into(),
        body,
        confirm: "Allow".into(),
    }
}

/// The separate permission to share the paused debugger's state.
pub fn debugger_confirmation(destinations: &[String]) -> Confirmation {
    let mut body = String::from(
        "When you ask a debugger question, the paused program's stack, the values of the selected frame that were read without running program code, and Sorite's prediction may be sent to:",
    );
    for d in destinations {
        body.push_str(&format!("\n• {d}"));
    }
    body.push_str("\n\nEach request is still previewed before it is sent. The AI cannot evaluate expressions, step, pause, resume, change variables or set breakpoints.");
    body.push_str("\n\nEnds when you close Sorite, switch folders, change permissions or choose AI: Stop Sharing Debugger State.");
    Confirmation {
        title: "Allow sharing debugger state with AI?".into(),
        body,
        confirm: "Allow".into(),
    }
}

// ---- the preview ----------------------------------------------------------------

/// The open preview as the dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewView {
    pub id: u64,
    pub title: String,
    /// "Sent to …", earlier messages and redactions in one line.
    pub summary: String,
    pub redactions: usize,
    /// The exact request, as sent.
    pub text: Transcript,
}

impl PreviewView {
    pub fn of(p: &Preview) -> Self {
        let prepared = &p.prepared;
        let history = prepared.request.messages.len().saturating_sub(1);
        let redactions = prepared.bundle.redactions();
        let mut summary = format!("Sent to {}", prepared.destination());
        if history > 0 {
            summary.push_str(&format!(
                " · {history} earlier message{} included",
                if history == 1 { "" } else { "s" }
            ));
        }
        if redactions > 0 {
            summary.push_str(&format!(
                " · {redactions} secret-looking value{} redacted",
                if redactions == 1 { "" } else { "s" }
            ));
        }
        let mut text = Transcript::default();
        text.push(&cut(&prepared.preview(), MAX_PREVIEW_BYTES), Look::Plain);
        Self {
            id: p.id,
            title: prepared.title.clone(),
            summary,
            redactions,
            text: text.stamped(p.id),
        }
    }
}

// ---- the window ---------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Chat,
    Agent,
}

/// A link an answer offers: a file of the folder, at a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerLink {
    pub label: String,
    pub path: PathBuf,
    pub line: Option<usize>,
}

/// The agent's run as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentView {
    pub objective: String,
    pub destination: String,
    pub step: String,
    pub progress: String,
    /// What waits for the person.
    pub waiting: Waiting,
    pub terminal: bool,
    /// The plan or summary (the model's words), then the activity.
    pub log: Transcript,
    pub files: Vec<String>,
    /// Project files that go with every request (AW-015).
    pub sent: Vec<super::run_files::RunFileRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Waiting {
    Nothing,
    /// Working: only Stop.
    Working,
    Plan,
    Task {
        label: String,
        details: Vec<String>,
    },
    Review,
    /// It lost a file and sends nothing until the person continues.
    Paused(String),
}

/// Everything the window draws, rebuilt when the core's AI state moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiView {
    pub setup: Setup,
    pub conversation: Transcript,
    pub turns: usize,
    pub dropped: usize,
    pub links: Vec<AnswerLink>,
    pub attachments: Vec<String>,
    pub sent_to: String,
    pub status: String,
    pub usage: Option<String>,
    pub debugger_note: Option<String>,
    pub busy: bool,
    pub can_retry: bool,
    pub inline_allowed: bool,
    pub debugger_shared: bool,
    pub agent: Option<AgentView>,
    /// None: no agent route; Some(false): its cost cannot be calculated.
    pub agent_cost_known: Option<bool>,
    pub agent_limits: String,
    /// Declarations the symbol index suggests for the question (P4-033).
    pub suggestions: Option<Suggestions>,
    /// What the answered request shared, as "source path (class)" (P4-034).
    pub evidence: Vec<String>,
    /// The last answer's citations as the core checked them: one line
    /// each, and whether it is flagged.
    pub citations: Vec<(String, bool)>,
    /// "3 citations checked, 1 flagged", or the lookup still running.
    pub citation_summary: Option<String>,
}

fn citation_lines(check: &ide_core::ai_citations::CitationCheck) -> (Vec<(String, bool)>, String) {
    use ide_core::ai_citations::Verdict;
    let lines = check
        .citations
        .iter()
        .map(|c| match &c.verdict {
            Verdict::Verified(detail) => (format!("Found {}: {detail}", c.text), false),
            Verdict::InContext => (format!("Found {}: in the shared context", c.text), false),
            Verdict::Checking => (format!("Checking {}", c.text), false),
            Verdict::Flagged(why) => (format!("Flagged {}: {why}", c.text), true),
        })
        .collect();
    let summary = if check.citations.is_empty() {
        "The answer cites no files or names.".to_owned()
    } else if check.pending() {
        format!(
            "Checking {} citation(s) against the folders…",
            check.citations.len()
        )
    } else {
        format!(
            "Citations checked by Sorite: {} of {} found; {} flagged. Found means it exists, not that the claim about it is right.",
            check.citations.len() - check.flagged(),
            check.citations.len(),
            check.flagged()
        )
    };
    (lines, summary)
}

/// What "Find Context in Index" found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suggestions {
    Looking,
    /// One line per suggestion, in the order [`ide_core::ai_session::AiSession::add_suggestion`]
    /// takes them, and the reason each was chosen.
    Ready(Vec<(String, String)>),
    Stale,
    Failed(String),
}

fn suggestions_view(s: &ide_core::ai_retrieval::ContextSuggestions) -> Suggestions {
    use ide_core::ai_retrieval::ContextSuggestions as S;
    match s {
        S::Pending => Suggestions::Looking,
        S::Ready(list) => Suggestions::Ready(
            list.iter()
                .map(|s| {
                    let container = s
                        .container
                        .as_deref()
                        .map_or(String::new(), |c| format!(" in {c}"));
                    (
                        format!("{} {}{container}  {}:{}", s.kind, s.name, s.shown, s.line),
                        format!("{} (derived from the symbol index)", s.reason),
                    )
                })
                .collect(),
        ),
        S::Stale => Suggestions::Stale,
        S::Failed(e) => Suggestions::Failed(e.clone()),
    }
}

/// Every piece of context preview `p` shares, with its source and class
/// ("declaration src/cart.rs lines 3-9 (derived)"), and what was left
/// out: listed before anything is sent (P4-033).
pub fn shared_sources(p: &Preview) -> Vec<String> {
    let bundle = &p.prepared.bundle;
    let mut lines: Vec<String> = bundle
        .pieces
        .iter()
        .map(|piece| piece.provenance.describe())
        .collect();
    lines.extend(
        bundle
            .omitted
            .iter()
            .map(|o| format!("not shared: {} ({})", o.what, o.reason)),
    );
    lines
}

impl AiView {
    pub fn build(ide: &mut Ide) -> Self {
        let setup = ide.with_ai(|ai, ide| ai.setup(ide));
        ide.with_ai(|ai, ide| ai.refresh_debugger_note(ide));
        let agent_cost_known = ide.with_ai(|ai, ide| ai.agent_cost_known(ide));
        let ai = ide.ai();
        let chat = &ai.chat;
        let skip = chat.turns.len().saturating_sub(MAX_TURNS);
        let mut conversation = Transcript::default();
        let mut links = Vec::new();
        if skip > 0 {
            conversation.push(
                &format!("{skip} earlier messages are not sent again."),
                Look::Muted,
            );
        }
        for (i, turn) in chat.turns[skip..].iter().enumerate() {
            if i > 0 || skip > 0 {
                conversation.push("", Look::Plain);
            }
            conversation.push(role_label(turn.role), Look::Heading);
            let text = cut(&turn.text, MAX_TURN_BYTES);
            match turn.role {
                Role::Assistant => {
                    conversation.push_answer(&text);
                    // The core decides which names are links: files of
                    // any open root and symbols of the current outline.
                    for link in ide.ai_answer_links(&text) {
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
                        let seen = links.iter().any(|l: &AnswerLink| l.label == label);
                        if !seen && links.len() < MAX_LINKS * 4 {
                            links.push(AnswerLink { label, path, line });
                        }
                    }
                }
                Role::User => conversation.push(&text, Look::Plain),
                Role::Note => conversation.push(&text, Look::Muted),
            }
        }
        let agent = ai.agent().and_then(|a| a.run.as_ref()).map(agent_view);
        let limits = AgentLimits::default();
        Self {
            setup,
            conversation: conversation.stamped(ai.version()),
            turns: chat.turns.len() - skip,
            dropped: skip,
            links,
            attachments: chat.attachments.iter().map(|a| a.label.clone()).collect(),
            sent_to: chat.sent_to.clone(),
            status: chat.status.clone(),
            usage: chat
                .usage
                .as_ref()
                .map(|u| u.summary(chat.pricing.as_ref())),
            debugger_note: chat.debugger_note.clone(),
            busy: chat.job.is_some(),
            can_retry: chat.job.is_none() && chat.can_retry,
            inline_allowed: ai.inline_granted(ide),
            debugger_shared: ai.debugger_shared(ide),
            agent,
            agent_cost_known,
            agent_limits: format!(
                "Limits: {} steps, {} tool calls, {} tokens, {} files, {} minutes.",
                limits.max_iterations,
                limits.max_tool_calls,
                limits.max_tokens,
                limits.max_files,
                limits.max_wall.as_secs() / 60
            ),
            suggestions: chat.suggestions.as_ref().map(suggestions_view),
            evidence: chat.evidence.clone(),
            citations: chat
                .citations
                .as_ref()
                .map(|c| citation_lines(c).0)
                .unwrap_or_default(),
            citation_summary: chat.citations.as_ref().map(|c| citation_lines(c).1),
        }
    }
}

/// What a run shows: the assistant's Agent tab and a conversation tab.
pub fn agent_view(run: &AgentRun) -> AgentView {
    let state = run.state();
    let mut log = Transcript::default();
    let waiting = match state {
        AgentState::PlanReady { plan } => {
            log.push("Proposed plan (the model's words)", Look::Heading);
            log.push(&cut(plan, MAX_TURN_BYTES), Look::Plain);
            log.push("", Look::Plain);
            Waiting::Plan
        }
        AgentState::NeedsApproval { plan, .. } => Waiting::Task {
            label: plan.label.clone(),
            details: plan.details.clone(),
        },
        AgentState::ReviewingProposal { .. } => Waiting::Review,
        AgentState::Paused { reason } => Waiting::Paused(reason.clone()),
        AgentState::Finished { summary } => {
            log.push(
                "Summary (the model's words; task results below are actual)",
                Look::Heading,
            );
            log.push(&cut(summary, MAX_TURN_BYTES), Look::Plain);
            log.push("", Look::Plain);
            Waiting::Nothing
        }
        s if s.is_terminal() => Waiting::Nothing,
        _ => Waiting::Working,
    };
    log.push("Activity", Look::Heading);
    let activity = run.activity();
    let skip = activity.len().saturating_sub(MAX_ACTIVITY);
    if skip > 0 {
        log.push(&format!("{skip} earlier entries not shown"), Look::Muted);
    }
    for entry in &activity[skip..] {
        let kind = match entry.kind {
            ActivityKind::Model => "model",
            ActivityKind::Tool => "tool",
            ActivityKind::Decision => "you",
            ActivityKind::Note => "note",
        };
        log.push(
            &format!(
                "[{:>4}s {kind}] {}",
                entry.at.as_secs(),
                cut(&entry.text, MAX_TURN_BYTES)
            ),
            Look::Plain,
        );
    }
    let limits = run.limits();
    let version = activity.len() as u64 ^ (u64::from(run.iterations()) << 32);
    AgentView {
        objective: run.objective().to_owned(),
        destination: run.destination(),
        step: step_text(state),
        progress: format!(
            "Steps {}/{} · tool calls {}/{} · files {}/{} · {}",
            run.iterations(),
            limits.max_iterations,
            run.tool_calls(),
            limits.max_tool_calls,
            run.files().count(),
            limits.max_files,
            run.usage().summary(run.pricing())
        ),
        waiting,
        terminal: state.is_terminal(),
        log: log.stamped(version),
        files: run.files().map(str::to_owned).collect(),
        sent: super::run_files::run_rows(run),
    }
}

/// What the window's fields hold.
#[derive(Debug)]
pub struct Inputs {
    pub tab: Tab,
    pub purpose: Purpose,
    pub input: String,
    pub file_input: String,
    pub objective: String,
    pub accept_unknown_cost: bool,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            tab: Tab::Chat,
            purpose: Purpose::Chat,
            input: String::new(),
            file_input: String::new(),
            objective: String::new(),
            accept_unknown_cost: false,
        }
    }
}

impl Inputs {
    /// The message to send, if it can be sent.
    pub fn message(&self) -> Option<String> {
        let text = self.input.trim();
        (!text.is_empty() && text.len() <= MAX_INPUT_BYTES).then(|| text.to_owned())
    }

    /// The objective to start the agent with, if it can start.
    pub fn agent_objective(&self, cost_known: Option<bool>) -> Option<String> {
        let text = self.objective.trim();
        let cost_ok = match cost_known {
            None => false,
            Some(true) => true,
            Some(false) => self.accept_unknown_cost,
        };
        (!text.is_empty() && text.len() <= MAX_INPUT_BYTES && cost_ok).then(|| text.to_owned())
    }
}

/// The window's own state: what is being typed, and the view of the
/// core's state, rebuilt only when that moves and only while the window
/// is shown.
#[derive(Debug, Default)]
pub struct Panel {
    pub inputs: Inputs,
    view: Option<AiView>,
    seen: Option<(u64, bool)>,
    /// Views built (a hidden window builds none).
    pub builds: u64,
}

impl Panel {
    /// Bring the view up to the core's state (call it only while shown).
    pub fn refresh(&mut self, ide: &mut Ide) {
        // Lookups that finish on a worker move the version only when taken,
        // so they are taken before it is compared: a view built while one
        // ran would otherwise say "checking" until something else changed.
        ide.with_ai(|ai, ide| {
            ai.poll_suggestions(ide);
            ai.poll_citations(ide);
        });
        let key = (ide.ai().version(), ide.file_list_ready());
        if self.view.is_some() && self.seen == Some(key) {
            return;
        }
        if ide.workspace().is_some() && !ide.file_list_ready() {
            // Links wait for the core's file list; asked once.
            let _ = ide.request_file_list();
        }
        self.view = Some(AiView::build(ide));
        self.seen = Some(key);
        self.builds += 1;
    }

    /// The view and the fields, after [`Self::refresh`].
    pub fn parts(&mut self) -> Option<(&AiView, &mut Inputs)> {
        Some((self.view.as_ref()?, &mut self.inputs))
    }

    pub fn view(&self) -> Option<&AiView> {
        self.view.as_ref()
    }

    /// Forget the view: the next [`Self::refresh`] builds it again (after
    /// a change the core's version does not count, such as settings).
    pub fn invalidate(&mut self) {
        self.seen = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_core::ai::agent::Activity;
    use std::time::Duration;

    // Ported from apps/desktop-web/tests/ai.test.ts ("AI commands").
    #[test]
    fn commands_map_the_cores_ids_to_requests() {
        assert_eq!(
            request_for("ai.explainSelection"),
            Some(AiCommand::ExplainSelection)
        );
        assert_eq!(request_for("ai.suggestDebugFix"), Some(AiCommand::DebugFix));
        assert_eq!(AI_REQUESTS.len(), 11);
        assert!(AI_REQUESTS.iter().all(|(id, _)| id.starts_with("ai.")));
        assert_eq!(request_for("ai.toggleChat"), None);
    }

    #[test]
    fn commands_know_which_need_the_debugger_permission() {
        assert!(needs_debugger(AiCommand::ExplainPrediction));
        assert!(needs_debugger(AiCommand::DebugFix));
        assert!(!needs_debugger(AiCommand::ExplainSelection));
        let gated: Vec<_> = AI_REQUESTS
            .iter()
            .filter(|(_, c)| needs_debugger(*c))
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(
            gated,
            [
                "ai.explainDebuggerState",
                "ai.explainPrediction",
                "ai.suggestDebugFix"
            ]
        );
    }

    #[test]
    fn roles_and_agent_steps_are_named() {
        assert_eq!(role_label(Role::User), "You");
        assert_eq!(role_label(Role::Assistant), "AI");
        assert_eq!(role_label(Role::Note), "Note");
        let plan = ide_core::ai::tools::ExecutionPlan {
            task_id: "test".into(),
            label: "cargo test".into(),
            details: vec![],
            fingerprint: 0,
            epoch: 0,
        };
        assert_eq!(
            step_text(&AgentState::NeedsApproval { call: 1, plan }),
            "Waiting for approval: cargo test"
        );
        assert_eq!(
            step_text(&AgentState::Stopped {
                reason: "stopped by you".into()
            }),
            "Stopped: stopped by you"
        );
        assert_eq!(
            step_text(&AgentState::PlanReady { plan: "x".into() }),
            "Plan ready for approval"
        );
        assert_eq!(step_text(&AgentState::Working), "Working");
        let _ = Activity {
            at: Duration::ZERO,
            kind: ActivityKind::Note,
            text: String::new(),
        };
    }

    #[test]
    fn blocks_split_prose_and_code() {
        let text = "Intro\n```rust\nfn a() {}\n```\nAfter\n```py\nopen";
        assert_eq!(
            split_blocks(text),
            vec![
                Block::Prose("Intro"),
                Block::Code {
                    tag: "rust",
                    code: "fn a() {}"
                },
                Block::Prose("After"),
                Block::Code {
                    tag: "py",
                    code: "open"
                },
            ]
        );
    }

    #[test]
    fn an_answer_is_a_transcript_with_code_and_muted_fences() {
        let mut t = Transcript::default();
        t.push("AI", Look::Heading);
        t.push_answer("Try:\n```rust\nlet a = 1;\nlet b = 2;\n```\nDone");
        let lines: Vec<_> = (0..t.lines()).map(|i| (t.line(i), t.look(i))).collect();
        assert_eq!(
            lines,
            [
                ("AI", Look::Heading),
                ("Try:", Look::Plain),
                ("```rust", Look::Muted),
                ("let a = 1;", Look::Code),
                ("let b = 2;", Look::Code),
                ("```", Look::Muted),
                ("Done", Look::Plain),
            ]
        );
    }

    #[test]
    fn a_review_is_one_document_with_each_edits_first_line() {
        use ide_core::transaction::{Basis, EditPreview, FilePreview};
        let file = |path: &str, is_new, edits: Vec<EditPreview>| FilePreview {
            change: 0,
            path: PathBuf::from(path),
            is_new,
            edits,
            basis: Basis::New,
        };
        let edit = |line, before: &str, after: &str| EditPreview {
            edit: 0,
            line,
            before: before.into(),
            after: after.into(),
        };
        let (t, starts) = review_text(
            "Rename the call",
            &["old is renamed".into()],
            &[
                file(
                    "/p/src/main.rs",
                    false,
                    vec![edit(1, "    old();\n", "    renamed();\n")],
                ),
                file(
                    "/p/src/new.rs",
                    true,
                    vec![edit(0, "", "pub fn renamed() {}\n")],
                ),
            ],
            |p| p.strip_prefix("/p").unwrap().display().to_string(),
        );
        let lines: Vec<_> = (0..t.lines()).map(|i| (t.line(i), t.look(i))).collect();
        assert_eq!(
            lines,
            [
                ("Rename the call", Look::Plain),
                ("old is renamed", Look::Muted),
                (
                    "Changes go into editor buffers. Nothing is saved until you save.",
                    Look::Muted
                ),
                ("", Look::Plain),
                ("src/main.rs", Look::Heading),
                ("line 2", Look::Muted),
                ("-     old();", Look::Removed),
                ("+     renamed();", Look::Added),
                ("", Look::Plain),
                ("src/new.rs (new file)", Look::Heading),
                ("line 1", Look::Muted),
                ("+ pub fn renamed() {}", Look::Added),
            ]
        );
        assert_eq!(starts, vec![vec![5], vec![10]]);
    }

    #[test]
    fn long_text_is_cut_at_a_character_with_a_note() {
        let text = "é".repeat(10);
        let short = cut(&text, 5);
        assert!(short.starts_with("éé\n[… "), "{short}");
        assert!(short.ends_with("more bytes not shown]"));
        assert_eq!(cut("abc", 5), "abc");
    }

    #[test]
    fn confirmations_keep_the_first_party_wording() {
        let c = inline_confirmation("Local at http://127.0.0.1/v1, model m", true);
        assert_eq!(c.title, "Allow inline suggestions in this folder?");
        assert!(c.body.contains("about 50 lines around the caret"));
        assert!(c.body.contains("auto_remote = true"));
        assert_eq!(c.confirm, "Allow");
        let c = debugger_confirmation(&["local/m".into()]);
        assert!(c.body.contains("\n• local/m"));
        assert!(c.body.contains("cannot evaluate expressions, step"));
    }

    #[test]
    fn the_message_and_the_objective_are_bounded_and_gated() {
        let mut p = Inputs::default();
        assert_eq!(p.message(), None);
        p.input = "  why?  ".into();
        assert_eq!(p.message().as_deref(), Some("why?"));
        p.input = "x".repeat(MAX_INPUT_BYTES + 1);
        assert_eq!(p.message(), None);
        p.objective = "fix the test".into();
        assert_eq!(p.agent_objective(None), None);
        assert_eq!(p.agent_objective(Some(false)), None);
        p.accept_unknown_cost = true;
        assert_eq!(
            p.agent_objective(Some(false)).as_deref(),
            Some("fix the test")
        );
        assert_eq!(
            p.agent_objective(Some(true)).as_deref(),
            Some("fix the test")
        );
    }
}
