//! The Agents tool window's read model (AW-009, agentic workbench spec
//! 5.3): the AI host's agent runs, newest first, each with its state,
//! objective, conversation, current step, folders, files, what waits for
//! the person and its budget use, and the agent sessions (ADR 0076) that
//! act under a charter for a run. Read only while the window is shown and
//! after the core said AI state changed; hiding it stops reading, never a
//! run. Every figure is the host's; nothing is estimated.

use std::collections::BTreeMap;

use ide_core::Ide;
use ide_core::agent_builds::{
    AgentBuildReport, BuildApproval, BuildApprovalState, BuildSubject, ShownPlan,
};
use ide_core::agent_sessions::{AgentSessionState, AgentSessionView};
use ide_core::ai::run::RunId;
use ide_core::ai_references::Provenance;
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
    /// What the programs it started use ([`programs_line`]).
    pub programs: Option<String>,
    /// Some of them run now.
    pub programs_live: bool,
    /// Debug sessions, test runs, breakpoints and folders it owns.
    pub resources: Vec<String>,
    /// Operations dispatched whose effect may still arrive.
    pub in_flight: usize,
    pub minutes_left: u64,
    /// The newest audit records, oldest first (at most [`MAX_AUDIT_ROWS`]).
    pub audit: Vec<AuditLine>,
    /// Audit records not shown (older than the newest rows).
    pub audit_hidden: usize,
    /// The audit filled and paused the session.
    pub audit_full: bool,
    /// Results the agent did not receive, for the person (effects that may
    /// have happened after an interrupt, a takeover or an end).
    pub late: Vec<String>,
    /// Evidence and diagnoses, labelled by kind (at most
    /// [`MAX_EVIDENCE_ROWS`]).
    pub evidence: Vec<EvidenceLine>,
    /// The session's own breakpoints, as places.
    pub breakpoints: Vec<String>,
    /// The person's conditional breakpoints and logpoints the session's
    /// debug sessions do not get.
    pub withheld: usize,
    /// The charter's grants in words.
    pub charter: Vec<String>,
    /// Change sets the agent proposed (AG-015), newest last.
    pub commits: Vec<CommitRow>,
    /// Saved HTTP requests the agent asked to send (AG-017), newest last.
    pub http: Vec<HttpRow>,
    /// Builds the agent asked for (AG-020) and changed test builds, newest
    /// last.
    pub approvals: Vec<BuildRow>,
    /// The agent's builds, newest last.
    pub builds: Vec<BuildRunRow>,
}

/// A build waiting for, or past, the person's approval: what it would run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildRow {
    pub id: u64,
    /// "Build Shop" or "Tests of shop".
    pub title: String,
    /// "waiting for you", "approved, 1 of 5 builds used", …
    pub state: String,
    /// Waiting for the person: Approve and Decline are offered.
    pub waiting: bool,
    /// It is about tests the session may already run, not about a number
    /// of builds.
    pub tests: bool,
    /// The command; not shown for tests, which run by several.
    pub command: Option<String>,
    /// The program it makes and where it writes.
    pub makes: Vec<String>,
    /// Code the build itself runs, one line each.
    pub code: Vec<String>,
    /// The tools it starts, one line each.
    pub tools: Vec<String>,
    /// What changed since the last approval.
    pub changed: Vec<String>,
    /// Why it cannot be built.
    pub reason: Option<String>,
}

/// One build of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildRunRow {
    pub build: u64,
    /// Running: Stop Build is offered.
    pub running: bool,
    /// "Build of Shop: built, 0 errors, 2 warnings".
    pub text: String,
    /// What is known about the program, or why there is none.
    pub note: Option<String>,
}

/// A saved HTTP request waiting for, or past, the person's approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRow {
    pub id: u64,
    /// The request's name, or "request N" of its file.
    pub title: String,
    /// The file, relative to its folder.
    pub file: String,
    /// `METHOD destination`, secrets masked.
    pub line: String,
    /// Headers, credential values masked.
    pub headers: Vec<String>,
    /// The body, masked and cut.
    pub body: Option<String>,
    pub environment: Option<String>,
    /// Waiting for the person: Approve Request and Decline are offered.
    pub waiting: bool,
    /// "waiting for you", "approved", "declined" or "changed, asked again".
    pub state: &'static str,
}

/// A proposed change set: files to stage and a commit message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRow {
    pub id: u64,
    /// The message's first line.
    pub summary: String,
    /// The rest of the message.
    pub body: String,
    /// The files, relative to their folder.
    pub files: Vec<String>,
    /// Waiting for the person: Use in Commit and Dismiss are offered.
    pub waiting: bool,
    /// "waiting", "used" or "dismissed".
    pub state: &'static str,
}

/// Audit rows the window shows per session.
pub const MAX_AUDIT_ROWS: usize = 100;
/// Evidence rows the window shows per session.
pub const MAX_EVIDENCE_ROWS: usize = 50;

/// One audit record in words. `kind` says whether it is metadata about an
/// operation or runtime evidence the person opted in to: never the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditLine {
    pub kind: &'static str,
    pub operation: String,
    pub outcome: String,
    pub targets: String,
}

/// One evidence record: its kind (`Observed`, `Predicted`, `Hypothesis`)
/// is a word in the row, never only a colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceLine {
    pub id: u64,
    /// Observed, derived (a prediction) or hypothesis (AW-011).
    pub provenance: Provenance,
    /// The provenance's label.
    pub kind: &'static str,
    /// A hypothesis none of whose citations resolves: shown "uncited".
    pub uncited: bool,
    pub text: String,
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
    /// The folders a writer run owns (AW-012); empty for a reader, or
    /// once a folder closed or its permission changed.
    pub owns: Vec<String>,
    /// What changed since the run read it (AW-012), for people; `None`
    /// while its context holds.
    pub stale: Option<String>,
    pub live: bool,
    pub focused: bool,
    pub session: Option<SessionRow>,
    /// It asks for an agent session (the charter dialog is open to review).
    pub charter_request: bool,
}

impl RunRow {
    /// Whether it waits for the person.
    pub fn waiting(&self) -> bool {
        !matches!(self.agent.waiting, Waiting::Nothing | Waiting::Working)
    }
}

/// One live external agent run (P4-034A): an agent driven from outside
/// Sorite, through the same tools and checks as Sorite's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalRow {
    pub run: RunId,
    /// The agent's registered title (untrusted text, bounded).
    pub title: String,
    pub adapter: String,
    pub state: &'static str,
    /// Tool calls made and allowed.
    pub calls: (u32, u32),
    /// Its newest progress line (untrusted text).
    pub current: Option<String>,
    pub owns: Vec<String>,
    pub stale: Option<String>,
}

/// The window's state.
#[derive(Debug, Default)]
pub struct Agents {
    pub rows: Vec<RunRow>,
    /// Live external agent runs, shown above Sorite's own.
    pub external: Vec<ExternalRow>,
    pub filter: Filter,
    /// The evidence record a conversation's reference opened (AW-011):
    /// the window expands it and scrolls to it once.
    pub highlight: Option<(AgentSessionId, u64)>,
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
        if shown {
            self.measure(ide);
        }
    }

    /// The figures of the agents' programs, which change without an event.
    /// They are measured anyway, to hold each agent to its limits.
    fn measure(&mut self, ide: &Ide) {
        for session in self.rows.iter_mut().filter_map(|r| r.session.as_mut()) {
            let used = ide.agent_program_use(session.id);
            session.programs = used.as_ref().map(programs_line);
            session.programs_live = used.is_some_and(|u| u.trees > 0);
        }
    }

    /// Programs of some agent run: their figures change while shown.
    pub fn programs_live(&self) -> bool {
        self.rows
            .iter()
            .any(|r| r.session.as_ref().is_some_and(|s| s.programs_live))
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
                    owns: if ide.agent_ownership_current(&slot.ownership) {
                        slot.ownership
                            .paths()
                            .iter()
                            .map(|p| folder_label(ide, p))
                            .collect()
                    } else {
                        Vec::new()
                    },
                    stale: {
                        let report = ide.agent_staleness(&slot.roots, slot.agent.tools.revisions());
                        (!report.is_empty()).then(|| report.summary())
                    },
                    live: slot.live(),
                    focused: focused == Some(run),
                    session: sessions
                        .get(&slot.agent.tools.run())
                        .map(|s| session_row(ide, s)),
                    charter_request: ide.agent_charter_request(run).is_some(),
                })
            })
            .collect();
        rows.sort_by_key(|r| (!r.live, std::cmp::Reverse(r.run)));
        rows.truncate(MAX_ROWS);
        self.rows = rows;
        self.external = ai
            .external_runs(ide)
            .into_iter()
            .filter_map(|r| {
                let record = ai.runs().get(r.run)?;
                Some(ExternalRow {
                    run: r.run,
                    title: record.title.clone(),
                    adapter: r.adapter.clone(),
                    state: record.state.label(),
                    calls: (record.tool_calls, record.limits.max_tool_calls),
                    current: ai.external_activity(r.run).last().cloned(),
                    owns: r.owns.iter().map(|p| folder_label(ide, p)).collect(),
                    stale: r.stale,
                })
            })
            .collect();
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

/// "Programs: 340 MiB of 2 GiB, 4 processes, 12 s of processor time".
fn programs_line(used: &ide_core::HolderUse) -> String {
    use super::resource_monitor::bytes_text;
    let cpu = used.cpu_usec.map_or_else(
        || "processor time unavailable".to_owned(),
        |us| format!("{:.1} s of processor time", us as f64 / 1e6),
    );
    if used.trees == 0 {
        return format!(
            "Programs, ended: at most {} of memory, {cpu}",
            bytes_text(used.peak_memory_bytes)
        );
    }
    let limit = used
        .budget
        .limits
        .memory_bytes
        .map(|b| format!(" of {}", bytes_text(Some(b))))
        .unwrap_or_default();
    let processes = match used.now.processes {
        Some(1) => ", 1 process".to_owned(),
        Some(n) => format!(", {n} processes"),
        None => String::new(),
    };
    format!(
        "Programs: {}{limit} of memory{processes}, {cpu}",
        bytes_text(used.now.memory_bytes)
    )
}

fn session_row(ide: &Ide, s: &AgentSessionView) -> SessionRow {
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
                R::Listing(id) => format!("compiler listing {id}"),
                R::TempFolder(p) => format!("temporary folder {}", p.display()),
                R::Build(id) => format!("build {id}"),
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
        programs: None,
        programs_live: false,
        resources,
        in_flight: s.in_flight.len(),
        minutes_left: s.remaining.as_secs() / 60,
        audit: s
            .audit
            .iter()
            .rev()
            .take(MAX_AUDIT_ROWS)
            .rev()
            .map(audit_line)
            .collect(),
        audit_hidden: s.audit.len().saturating_sub(MAX_AUDIT_ROWS),
        audit_full: matches!(&s.state, AgentSessionState::Paused { why, .. } if why == "the audit is full"),
        late: s.late.iter().map(late_line).collect(),
        evidence: evidence_lines(ide, s.id),
        breakpoints: ide
            .agent_breakpoints(s.id)
            .iter()
            .map(|b| {
                let mut text = place(&b.at);
                if let Some(n) = b.hit_count {
                    text.push_str(&format!(", from hit {n}"));
                }
                if !b.enabled {
                    text.push_str(", disabled by you");
                }
                text
            })
            .collect(),
        withheld: ide.agent_withheld_breakpoints(s.id).len(),
        charter: charter_lines(s),
        commits: s
            .commits
            .iter()
            .map(|c| {
                use ide_core::agent_vcs::CommitProposalState as S;
                let (summary, body) = c
                    .message
                    .split_once('\n')
                    .map_or((c.message.as_str(), ""), |(a, b)| (a, b.trim_start()));
                CommitRow {
                    id: c.id,
                    summary: summary.to_owned(),
                    body: body.to_owned(),
                    files: c
                        .paths
                        .iter()
                        .map(|p| {
                            p.strip_prefix(&c.repository)
                                .unwrap_or(p)
                                .components()
                                .map(|part| part.as_os_str().to_string_lossy())
                                .collect::<Vec<_>>()
                                .join("/")
                        })
                        .collect(),
                    waiting: c.state == S::Waiting,
                    state: match c.state {
                        S::Waiting => "waiting for you",
                        S::Used => "used",
                        S::Dismissed => "dismissed",
                    },
                }
            })
            .collect(),
        http: s.http.iter().map(|a| http_row(ide, a)).collect(),
        approvals: s
            .build_approvals
            .iter()
            .filter(|a| a.state != BuildApprovalState::Reading)
            .map(|a| build_row(ide, a))
            .collect(),
        builds: ide
            .agent_builds(s.id)
            .iter()
            .map(|r| build_run_row(ide, r))
            .collect(),
    }
}

/// `path` relative to its open folder, else in full.
fn shown(ide: &Ide, path: &std::path::Path) -> String {
    let Some(inside) = ide
        .roots()
        .iter()
        .find_map(|r| path.strip_prefix(r.root()).ok())
    else {
        return path.display().to_string();
    };
    let parts: Vec<_> = inside
        .components()
        .map(|part| part.as_os_str().to_string_lossy())
        .collect();
    if parts.is_empty() {
        "the open folder".into()
    } else {
        parts.join("/")
    }
}

fn build_row(ide: &Ide, a: &BuildApproval) -> BuildRow {
    let tests = matches!(a.subject, BuildSubject::Tests { .. });
    let plan = a.plan.as_ref();
    let mut makes = Vec::new();
    let mut code = Vec::new();
    let mut tools = Vec::new();
    if let Some(plan) = plan {
        if let Some(program) = &plan.program {
            makes.push(format!("Makes {}", shown(ide, program)));
        }
        if let Some(output) = &plan.output {
            makes.push(format!("Writes to {}", shown(ide, output)));
        }
        code.extend(
            plan.code
                .iter()
                .map(|c| format!("{} of {}: {}", c.kind, c.name, shown(ide, &c.path))),
        );
        if plan.more_code > 0 {
            code.push(format!("{} more", plan.more_code));
        }
        match plan.external_packages {
            Some(0) => {}
            Some(1) => code.push("whatever 1 downloaded package runs while it is built".into()),
            Some(n) => code.push(format!(
                "whatever {n} downloaded packages run while they are built"
            )),
            None => code.push("whatever downloaded packages run while they are built".into()),
        }
        tools.extend(
            plan.tools
                .iter()
                .map(|(role, path)| format!("{role}: {}", shown(ide, path))),
        );
    }
    BuildRow {
        id: a.id,
        title: if tests {
            format!("Tests of {}", a.name)
        } else {
            format!("Build {}", a.name)
        },
        state: match a.state {
            BuildApprovalState::Reading => "being read".into(),
            BuildApprovalState::Waiting => "waiting for you".into(),
            BuildApprovalState::Approved if tests => "approved".into(),
            BuildApprovalState::Approved => format!(
                "approved, {} of {} builds used, {} min each",
                a.used, a.builds, a.minutes
            ),
            BuildApprovalState::Declined => "declined".into(),
            BuildApprovalState::Superseded => "changed, asked again".into(),
            BuildApprovalState::Refused => "not possible".into(),
        },
        waiting: a.state == BuildApprovalState::Waiting,
        tests,
        command: plan
            .filter(|_| !tests)
            .map(|p| format!("{} (in {})", command_words(p), shown(ide, &p.folder))),
        makes,
        code,
        tools,
        changed: a.changed.clone(),
        reason: a.reason.clone(),
    }
}

/// The command with its program by name: where that is stands with the
/// tools.
fn command_words(plan: &ShownPlan) -> String {
    let mut words = plan.command.clone();
    if let Some(first) = words.first_mut()
        && plan
            .tools
            .iter()
            .any(|(_, path)| *path == std::path::Path::new(first.as_str()))
        && let Some(name) = std::path::Path::new(first.as_str()).file_stem()
    {
        *first = name.to_string_lossy().into_owned();
    }
    words.join(" ")
}

fn build_run_row(ide: &Ide, r: &AgentBuildReport) -> BuildRunRow {
    let name = ide
        .run_configuration(&r.configuration)
        .map_or(r.configuration.as_str(), |e| e.config.name.as_str());
    let running = r.state == "running";
    BuildRunRow {
        build: r.build,
        running,
        text: if running {
            format!("Build of {name}: running")
        } else {
            let what = match r.state.as_str() {
                "changed" => "not run, what it would run changed",
                "other-program" => "built, but not the program",
                other => other,
            };
            format!(
                "Build of {name}: {what}, {}, {}",
                counted(r.errors, "error"),
                counted(r.warnings, "warning")
            )
        },
        note: r.reason.clone().or_else(|| {
            r.program
                .as_ref()
                .filter(|_| !running)
                .map(|p| format!("The program is {}: {}", p.state.label(), p.reason))
        }),
    }
}

fn counted(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn http_row(ide: &Ide, a: &ide_core::agent_http::HttpApproval) -> HttpRow {
    use ide_core::agent_http::HttpApprovalState as S;
    HttpRow {
        id: a.id,
        title: a
            .name
            .clone()
            .unwrap_or_else(|| format!("request {}", a.index + 1)),
        file: shown(ide, &a.file),
        line: format!("{} {}", a.method, a.url),
        headers: a.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect(),
        body: a.body.clone(),
        environment: a.environment.clone(),
        waiting: a.state == S::Waiting,
        state: match a.state {
            S::Waiting => "waiting for you",
            S::Approved => "approved",
            S::Declined => "declined",
            S::Superseded => "changed, asked again",
        },
    }
}

/// A breakpoint place in words (`main.rs:12`, `function total`).
pub fn place(at: &ide_core::agent_debug::BreakpointAt) -> String {
    use ide_core::agent_debug::BreakpointAt;
    match at {
        BreakpointAt::Source { path, line } => {
            let name = path.file_name().map_or_else(
                || path.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            );
            format!("{name}:{line}")
        }
        BreakpointAt::Function { name } => format!("function {name}"),
    }
}

fn audit_line(r: &ide_core::agent_sessions::AuditRecord) -> AuditLine {
    use ide_core::agent_sessions::{AuditKind, AuditOutcome};
    AuditLine {
        kind: match r.kind {
            AuditKind::Metadata => "Audit",
            AuditKind::RuntimeEvidence => "Runtime value",
        },
        operation: r.operation.clone(),
        outcome: match &r.outcome {
            AuditOutcome::Admitted => "admitted".into(),
            AuditOutcome::Refused(why) => format!("refused: {why}"),
            AuditOutcome::Stale => "stale".into(),
            AuditOutcome::Cancelled => "cancelled".into(),
            AuditOutcome::Transition(t) => t.clone(),
        },
        targets: r.targets.join(", "),
    }
}

fn late_line(l: &ide_core::agent_sessions::LateResult) -> String {
    let effect = if l.unknown {
        "outcome unknown"
    } else if l.effect_possible {
        "may have taken effect"
    } else {
        "no effect"
    };
    format!("{} ({effect}; not given to the agent)", l.operation)
}

fn evidence_lines(ide: &Ide, id: AgentSessionId) -> Vec<EvidenceLine> {
    use ide_core::contracts::wire::EvidenceKind;
    let (records, _) = ide.agent_evidence(id);
    records
        .iter()
        .rev()
        .take(MAX_EVIDENCE_ROWS)
        .rev()
        .map(|r| {
            let text = match &r.kind {
                EvidenceKind::Observed(o) => o.summary.clone(),
                EvidenceKind::Predicted(p) => match &p.unknown {
                    Some(why) => format!("{} by {}: unknown ({why})", p.resource, p.method),
                    None => format!("{} by {}", p.resource, p.method),
                },
                EvidenceKind::Hypothesis(h) => {
                    let cites: Vec<String> = h.cites.iter().map(|c| format!("#{}", c.0)).collect();
                    if cites.is_empty() {
                        h.claim.clone()
                    } else {
                        format!("{} (cites {})", h.claim, cites.join(", "))
                    }
                }
            };
            let (provenance, uncited) = ide.evidence_provenance(id, r);
            EvidenceLine {
                id: r.id.0,
                provenance,
                kind: provenance.label(),
                uncited,
                text,
            }
        })
        .collect()
}

fn charter_lines(s: &AgentSessionView) -> Vec<String> {
    let c = &s.charter;
    let mut out = vec![format!(
        "May: {}",
        c.classes()
            .iter()
            .map(|k| k.id())
            .collect::<Vec<_>>()
            .join(", ")
    )];
    if !c.configurations().is_empty() {
        out.push(format!(
            "Configurations: {}",
            c.configurations()
                .iter()
                .map(|k| k.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if c.records_values() {
        out.push("Runtime values are recorded in the audit".into());
    }
    if c.includes_conditional_breakpoints() {
        out.push("Your conditional breakpoints and logpoints are included".into());
    }
    out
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

/// An owned folder as people know it: its root's label, then the path
/// inside the root; the full path when no open folder holds it.
fn folder_label(ide: &ide_core::Ide, path: &std::path::Path) -> String {
    ide.roots()
        .iter()
        .filter_map(|r| Some((r, path.strip_prefix(r.root()).ok()?)))
        .max_by_key(|(r, _)| r.root().as_os_str().len())
        .map(|(r, inner)| {
            let inner: Vec<_> = inner
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            if inner.is_empty() {
                r.label().to_owned()
            } else {
                format!("{}/{}", r.label(), inner.join("/"))
            }
        })
        .unwrap_or_else(|| path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_programs_of_an_agent_use_reads_as_a_line() {
        let pool = ide_core::process_budget::Pool::new(1);
        let _share = pool.reserve(3).unwrap();
        pool.track(3, "a", std::sync::Arc::new(|_| {}));
        let usage = ide_core::process_budget::Usage {
            memory_bytes: Some(340 << 20),
            processes: Some(4),
            cpu_usec: Some(12_300_000),
        };
        pool.observe("a", usage);
        let line = programs_line(&pool.used(3).unwrap());
        assert!(line.starts_with("Programs: 340.0 MiB of "), "{line}");
        assert!(
            line.ends_with(" of memory, 4 processes, 12.3 s of processor time"),
            "{line}"
        );
        pool.untrack("a", true);
        assert_eq!(
            programs_line(&pool.used(3).unwrap()),
            "Programs, ended: at most 340.0 MiB of memory, 12.3 s of processor time"
        );
    }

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
