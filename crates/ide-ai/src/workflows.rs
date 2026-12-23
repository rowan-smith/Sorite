//! Workflows as data (PF-015, ADR 0056).
//!
//! A workflow is an instruction, a context recipe, an answer kind and a
//! tool allow-list. The eleven contextual commands Sorite has always had,
//! and the four 036 added, are the built-in entries below; nothing in this crate or the core
//! branches on which workflow runs. Later packages (Phase 3 036, P4-033,
//! P4-034) add entries; an entry never carries code.

use std::borrow::Cow;

use ide_contracts::wire::Origin;

use crate::host::ContextRequest;
use crate::registry::Purpose;

/// What debugger answers must keep apart.
pub const DEBUG_RULES: &str = " Keep three things apart and label them: what was observed in the paused program, what Sorite predicted deterministically (labelled as a prediction), and your own hypotheses (label each as a hypothesis). Do not suggest evaluating expressions or controlling the debugger.";

/// Most entries a registry holds, built-in ones included.
pub const MAX_WORKFLOWS: usize = 256;
/// Most context items one recipe asks for.
pub const MAX_RECIPE: usize = 8;
/// Longest instruction an entry may carry.
pub const MAX_INSTRUCTION_CHARS: usize = 2000;

/// Where the user is when a workflow runs. The host fills it in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandSite {
    pub document: Option<u64>,
    /// 1-based caret line.
    pub line: Option<u32>,
    pub has_selection: bool,
    /// The most recent finished task run, if any.
    pub last_run: Option<u64>,
    /// The most recent profile that has been read, if any.
    pub profile: Option<u64>,
    /// The project whose dependencies apply here: the one holding the
    /// active document, or the only one.
    pub project: Option<String>,
    /// The most recently opened compiled artifact that has been inspected.
    pub artifact: Option<u64>,
}

/// One item of a context recipe. Each names a registered context source
/// and how the site fills in its arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ContextNeed {
    /// The selection of the active document; the workflow needs one.
    Selection,
    /// The selection if there is one, else the definition at the caret.
    SelectionOrSymbol,
    /// The definition at the caret line.
    Symbol,
    /// Diagnostics of the active document.
    DocumentDiagnostics,
    /// Diagnostics of the whole workspace.
    AllDiagnostics,
    /// Lines of the active document around the caret.
    DocumentAroundCaret,
    /// The project graph (names only).
    Projects,
    /// Uncommitted changes.
    VcsChanges,
    /// The structured result of the last finished task run.
    LastTaskResult,
    /// The paused debugger's state (its own consent).
    DebugSnapshot,
    /// The latest test results of every project.
    TestResults,
    /// The latest coverage result.
    Coverage,
    /// The most recent profile that has been read.
    Profile,
    /// The project's manifests, lockfiles, dependency graph and latest
    /// vulnerability audit.
    Dependencies,
    /// The most recently opened inspected artifact's summary.
    Artifact,
    /// The latest affected-tests answer (P4-024).
    AffectedTests,
    /// The facts of the last framework scan (P4-020/021).
    Frameworks,
}

/// How the answer is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnswerKind {
    /// Shown as text.
    Prose,
    /// Parsed strictly as an edit proposal and reviewed.
    Proposal,
}

/// Which finished task run a workflow reads, when it reads one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TaskKind {
    Build,
    Test,
}

/// One registered workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    /// `sorite.workflow.*` for the built-in entries.
    pub id: Cow<'static, str>,
    pub title: Cow<'static, str>,
    /// The words sent to the model.
    pub instruction: Cow<'static, str>,
    pub context: Cow<'static, [ContextNeed]>,
    pub answer: AnswerKind,
    /// Tools a run of this workflow may call. Empty: none (a workflow is a
    /// single model turn).
    pub tools: Cow<'static, [&'static str]>,
    /// Which task run [`ContextNeed::LastTaskResult`] reads.
    pub task: Option<TaskKind>,
    pub origin: Origin,
}

impl Workflow {
    /// Answers that change code use the edit route and the strict
    /// proposal format.
    pub fn proposes_edits(&self) -> bool {
        self.answer == AnswerKind::Proposal
    }

    pub fn purpose(&self) -> Purpose {
        if self.proposes_edits() {
            Purpose::Edit
        } else {
            Purpose::Chat
        }
    }

    /// Whether the workflow shares the paused debugger's state (which
    /// needs its own permission).
    pub fn is_debugger(&self) -> bool {
        self.context.contains(&ContextNeed::DebugSnapshot)
    }

    /// The question sent to the model.
    pub fn question(&self) -> String {
        if self.is_debugger() {
            format!("{}{DEBUG_RULES}", self.instruction)
        } else {
            self.instruction.clone().into_owned()
        }
    }

    /// The context the workflow needs at `site`, or why it cannot run
    /// there. Missing capabilities of the host (for example version
    /// control) are reported when the context is assembled.
    pub fn context(&self, site: &CommandSite) -> Result<Vec<ContextRequest>, String> {
        let document = || {
            site.document
                .ok_or_else(|| "open a document first".to_owned())
        };
        let line = site.line.unwrap_or(1);
        let mut out = Vec::with_capacity(self.context.len());
        for need in self.context.iter() {
            out.push(match need {
                ContextNeed::Selection => {
                    if !site.has_selection {
                        return Err("select some code first".into());
                    }
                    ContextRequest::Selection {
                        document: document()?,
                    }
                }
                ContextNeed::SelectionOrSymbol => {
                    let document = document()?;
                    if site.has_selection {
                        ContextRequest::Selection { document }
                    } else {
                        ContextRequest::SymbolAt { document, line }
                    }
                }
                ContextNeed::Symbol => ContextRequest::SymbolAt {
                    document: document()?,
                    line,
                },
                ContextNeed::DocumentDiagnostics => ContextRequest::Diagnostics {
                    document: Some(document()?),
                },
                ContextNeed::AllDiagnostics => ContextRequest::Diagnostics { document: None },
                ContextNeed::DocumentAroundCaret => ContextRequest::Document {
                    document: document()?,
                    around_line: Some(line),
                },
                ContextNeed::Projects => ContextRequest::Projects,
                ContextNeed::VcsChanges => ContextRequest::VcsChanges,
                ContextNeed::LastTaskResult => ContextRequest::TaskResult {
                    run: site
                        .last_run
                        .ok_or_else(|| "run a build or test task first".to_owned())?,
                },
                ContextNeed::DebugSnapshot => ContextRequest::DebugSnapshot,
                ContextNeed::TestResults => ContextRequest::TestResults { project: None },
                ContextNeed::Coverage => ContextRequest::Coverage { run: None },
                ContextNeed::Profile => ContextRequest::Profile {
                    profile: site
                        .profile
                        .ok_or_else(|| "record or import a profile first".to_owned())?,
                },
                ContextNeed::Dependencies => ContextRequest::Dependencies {
                    project: site.project.clone().ok_or_else(|| {
                        "open a file of a project whose dependencies Sorite reads".to_owned()
                    })?,
                },
                ContextNeed::AffectedTests => ContextRequest::AffectedTests,
                ContextNeed::Frameworks => ContextRequest::Frameworks { project: None },
                ContextNeed::Artifact => ContextRequest::Artifact {
                    artifact: site
                        .artifact
                        .ok_or_else(|| "open and inspect a compiled artifact first".to_owned())?,
                    document: None,
                },
            });
        }
        Ok(out)
    }
}

/// Why an entry was not registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkflowError {
    Duplicate(String),
    Invalid(String),
    Full,
}

impl std::fmt::Display for WorkflowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorkflowError::Duplicate(id) => write!(f, "workflow `{id}` is already registered"),
            WorkflowError::Invalid(why) => f.write_str(why),
            WorkflowError::Full => write!(f, "more than {MAX_WORKFLOWS} workflows"),
        }
    }
}

/// The workflow registry.
#[derive(Debug, Clone)]
pub struct Workflows {
    entries: Vec<Workflow>,
}

impl Default for Workflows {
    fn default() -> Self {
        Self::built_in()
    }
}

impl Workflows {
    /// The built-in entries.
    pub fn built_in() -> Self {
        Self {
            entries: built_in_workflows(),
        }
    }

    /// Add an entry. Built-in ids (`sorite.`) are reserved for built-in
    /// entries; tools must be named, at most eight context items, and
    /// the instruction bounded.
    pub fn register(&mut self, workflow: Workflow) -> Result<(), WorkflowError> {
        if self.entries.iter().any(|w| w.id == workflow.id) {
            return Err(WorkflowError::Duplicate(workflow.id.into_owned()));
        }
        if self.entries.len() >= MAX_WORKFLOWS {
            return Err(WorkflowError::Full);
        }
        if workflow.id.starts_with("sorite.") && workflow.origin != Origin::BuiltIn {
            return Err(WorkflowError::Invalid(format!(
                "`{}` is a reserved id",
                workflow.id
            )));
        }
        if workflow.id.is_empty() || workflow.id.len() > 128 || workflow.title.trim().is_empty() {
            return Err(WorkflowError::Invalid(
                "a workflow needs an id and a title".into(),
            ));
        }
        if workflow.instruction.trim().is_empty()
            || workflow.instruction.chars().count() > MAX_INSTRUCTION_CHARS
        {
            return Err(WorkflowError::Invalid(format!(
                "`{}`: the instruction must be 1 to {MAX_INSTRUCTION_CHARS} characters",
                workflow.id
            )));
        }
        if workflow.context.len() > MAX_RECIPE {
            return Err(WorkflowError::Invalid(format!(
                "`{}` asks for more than {MAX_RECIPE} context items",
                workflow.id
            )));
        }
        self.entries.push(workflow);
        Ok(())
    }

    /// Remove an entry that is not built in.
    pub fn unregister(&mut self, id: &str) -> Option<Workflow> {
        let at = self
            .entries
            .iter()
            .position(|w| w.id == id && w.origin != Origin::BuiltIn)?;
        Some(self.entries.remove(at))
    }

    pub fn get(&self, id: &str) -> Option<&Workflow> {
        self.entries.iter().find(|w| w.id == id)
    }

    /// Entries in registration order.
    pub fn iter(&self) -> impl Iterator<Item = &Workflow> {
        self.entries.iter()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

macro_rules! built_in {
    ($id:literal, $title:literal, $instruction:expr, [$($need:ident),*], $answer:ident, $task:expr) => {
        Workflow {
            id: Cow::Borrowed($id),
            title: Cow::Borrowed($title),
            instruction: Cow::Borrowed($instruction),
            context: Cow::Borrowed(&[$(ContextNeed::$need),*]),
            answer: AnswerKind::$answer,
            tools: Cow::Borrowed(&[]),
            task: $task,
            origin: Origin::BuiltIn,
        }
    };
}

/// The built-in workflows, in menu order.
pub fn built_in_workflows() -> Vec<Workflow> {
    vec![
        built_in!(
            "sorite.workflow.explainSelection",
            "Explain selection",
            "Explain this code.",
            [Selection],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainSymbol",
            "Explain symbol",
            "Explain what this definition does and how it is used.",
            [Symbol],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainDiagnostic",
            "Explain diagnostics",
            "Explain these diagnostics and what causes them, citing the code.",
            [DocumentDiagnostics, SelectionOrSymbol, DocumentAroundCaret],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.suggestFix",
            "Suggest a fix",
            "Propose a minimal fix for the diagnostics in this code.",
            [DocumentDiagnostics, SelectionOrSymbol, DocumentAroundCaret],
            Proposal,
            None
        ),
        built_in!(
            "sorite.workflow.generateTests",
            "Generate tests",
            "Propose unit tests for this code, following the project's existing test style.",
            [SelectionOrSymbol, Projects],
            Proposal,
            None
        ),
        built_in!(
            "sorite.workflow.reviewChanges",
            "Review changes",
            "Review these uncommitted changes for bugs and risks.",
            [VcsChanges],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.reviewWithEvidence",
            "Review changes with evidence",
            "Review these uncommitted changes in two parts. Under the heading \"Evidence\", list \
             only what the context shows: the reported problems in changed files and the \
             affected tests, each with its file as path:line and its class (observed or \
             derived) from the context element. Under the heading \"Commentary\", give your own \
             review of bugs and risks, starting each point with \"Hypothesis:\". Cite files as \
             path:line and symbols in backticks only as they appear in the context. Where an \
             item the review needs is missing (no affected-tests answer, no problems), say so \
             instead of guessing.",
            [VcsChanges, AllDiagnostics, AffectedTests],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainArchitecture",
            "Explain architecture",
            "Explain this workspace's architecture from the project graph and framework facts: \
             its projects, their targets and how they depend on each other, entry points, and \
             the main framework pieces (endpoints, services, entities). Cite projects, files as \
             path:line and symbols in backticks only as they appear in the context, and label \
             anything the context does not show as a hypothesis.",
            [Projects, Frameworks],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.documentCode",
            "Document code",
            "Write documentation comments for this code in the language's usual style, as an \
             edit. Describe only what the code shows (parameters, return values, errors, side \
             effects); do not change any code, and do not invent behaviour.",
            [SelectionOrSymbol],
            Proposal,
            None
        ),
        built_in!(
            "sorite.workflow.generateCommitMessage",
            "Generate commit message",
            "Write a commit message for these uncommitted changes: one summary line of at most \
             72 characters, a blank line, then what changed and why. Describe only changes \
             shown here; say if the changes look unrelated. Do not commit anything.",
            [VcsChanges],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainConflict",
            "Explain merge conflict",
            "Explain the merge conflict in this file: what each side changed, why they \
             conflict, and a resolution that keeps both intents. Say which parts you infer \
             rather than see.",
            [VcsChanges, DocumentAroundCaret],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainBuildFailure",
            "Explain build failure",
            "Explain why this build failed and how to fix it.",
            [LastTaskResult, AllDiagnostics],
            Prose,
            Some(TaskKind::Build)
        ),
        built_in!(
            "sorite.workflow.explainTestFailure",
            "Explain test failure",
            "Explain why these tests failed and how to fix them.",
            [LastTaskResult, AllDiagnostics],
            Prose,
            Some(TaskKind::Test)
        ),
        built_in!(
            "sorite.workflow.explainCoverage",
            "Explain coverage",
            "Explain what this coverage result measured, where coverage is lowest and which \
             tests would most improve it. Coverage shows what ran, not what was checked: say so \
             where it matters.",
            [Coverage, TestResults],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainProfile",
            "Explain profile",
            "Explain where this profile spends its time and suggest optimisations. Base each \
             suggestion on the measured samples shown, give the measured share, and label \
             anything the profile does not show as a hypothesis to measure.",
            [Profile],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainDependencies",
            "Explain dependencies and vulnerabilities",
            "Explain this project's dependencies: what pulls in each problem package, the \
             duplicates and cycles, and the vulnerability audit's findings by severity with the \
             smallest upgrade that fixes each. The audit's findings come from its source, not \
             from you: say where a package was not checked, never call an incomplete audit \
             clean, and label anything not shown here as a hypothesis. Do not change anything.",
            [Dependencies],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainArtifact",
            "Explain artifact",
            "Explain this compiled artifact from its inspection: what it is, what it contains \
             and anything unusual. Say which parts were read from the file and which are \
             decompiled or disassembled (and so may differ from the source), and label anything \
             else as a hypothesis.",
            [Artifact],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainDebuggerState",
            "Explain debugger state",
            "Explain the current debugger state: why execution stopped here, what the exception \
             or values show and where the cause probably is.",
            [DebugSnapshot],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.explainPrediction",
            "Explain prediction",
            "Explain Sorite's prediction for the paused frame: what it expects the next \
             statements to do, from which observed values, and what it assumes.",
            [DebugSnapshot],
            Prose,
            None
        ),
        built_in!(
            "sorite.workflow.debugFix",
            "Suggest a fix from the debugger",
            "From the paused state, suggest the most likely cause, then propose a minimal \
             source fix and a regression test that would have caught it.",
            [DebugSnapshot, DocumentAroundCaret],
            Proposal,
            None
        ),
    ]
}
