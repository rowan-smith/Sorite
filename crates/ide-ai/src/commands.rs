//! Contextual AI commands: what each one asks, which context it needs and
//! whether it answers with prose or a reviewable edit proposal.

use crate::host::ContextRequest;
use crate::registry::Purpose;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AiCommand {
    ExplainSelection,
    ExplainSymbol,
    ExplainDiagnostic,
    SuggestFix,
    GenerateTests,
    ReviewChanges,
    ExplainBuildFailure,
    ExplainTestFailure,
    ExplainDebuggerState,
}

/// Where the user is when a command runs. The host fills it in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandSite {
    pub document: Option<u64>,
    /// 1-based caret line.
    pub line: Option<u32>,
    pub has_selection: bool,
    /// The most recent finished task run, if any.
    pub last_run: Option<u64>,
}

impl AiCommand {
    pub const ALL: [AiCommand; 9] = [
        AiCommand::ExplainSelection,
        AiCommand::ExplainSymbol,
        AiCommand::ExplainDiagnostic,
        AiCommand::SuggestFix,
        AiCommand::GenerateTests,
        AiCommand::ReviewChanges,
        AiCommand::ExplainBuildFailure,
        AiCommand::ExplainTestFailure,
        AiCommand::ExplainDebuggerState,
    ];

    pub fn title(self) -> &'static str {
        match self {
            AiCommand::ExplainSelection => "Explain selection",
            AiCommand::ExplainSymbol => "Explain symbol",
            AiCommand::ExplainDiagnostic => "Explain diagnostics",
            AiCommand::SuggestFix => "Suggest a fix",
            AiCommand::GenerateTests => "Generate tests",
            AiCommand::ReviewChanges => "Review changes",
            AiCommand::ExplainBuildFailure => "Explain build failure",
            AiCommand::ExplainTestFailure => "Explain test failure",
            AiCommand::ExplainDebuggerState => "Explain debugger state",
        }
    }

    /// Commands that answer with an edit proposal use the edit route and
    /// the strict proposal format.
    pub fn proposes_edits(self) -> bool {
        matches!(self, AiCommand::SuggestFix | AiCommand::GenerateTests)
    }

    pub fn purpose(self) -> Purpose {
        if self.proposes_edits() {
            Purpose::Edit
        } else {
            Purpose::Chat
        }
    }

    /// What the command asks, in words sent to the model.
    pub fn question(self) -> &'static str {
        match self {
            AiCommand::ExplainSelection => "Explain this code.",
            AiCommand::ExplainSymbol => "Explain what this definition does and how it is used.",
            AiCommand::ExplainDiagnostic => {
                "Explain these diagnostics and what causes them, citing the code."
            }
            AiCommand::SuggestFix => "Propose a minimal fix for the diagnostics in this code.",
            AiCommand::GenerateTests => {
                "Propose unit tests for this code, following the project's existing test style."
            }
            AiCommand::ReviewChanges => "Review these uncommitted changes for bugs and risks.",
            AiCommand::ExplainBuildFailure => "Explain why this build failed and how to fix it.",
            AiCommand::ExplainTestFailure => "Explain why these tests failed and how to fix them.",
            AiCommand::ExplainDebuggerState => {
                "Explain the current debugger state: why execution stopped here and what the values show."
            }
        }
    }

    /// The context the command needs at `site`, or why it cannot run
    /// there. Missing capabilities of the host (for example version
    /// control) are reported when the context is assembled.
    pub fn context(self, site: &CommandSite) -> Result<Vec<ContextRequest>, String> {
        let document = || {
            site.document
                .ok_or_else(|| "open a document first".to_owned())
        };
        let line = site.line.unwrap_or(1);
        Ok(match self {
            AiCommand::ExplainSelection => {
                if !site.has_selection {
                    return Err("select some code first".into());
                }
                vec![ContextRequest::Selection {
                    document: document()?,
                }]
            }
            AiCommand::ExplainSymbol => vec![ContextRequest::SymbolAt {
                document: document()?,
                line,
            }],
            AiCommand::ExplainDiagnostic | AiCommand::SuggestFix => {
                let document = document()?;
                let code = if site.has_selection {
                    ContextRequest::Selection { document }
                } else {
                    ContextRequest::SymbolAt { document, line }
                };
                vec![
                    ContextRequest::Diagnostics {
                        document: Some(document),
                    },
                    code,
                    ContextRequest::Document {
                        document,
                        around_line: Some(line),
                    },
                ]
            }
            AiCommand::GenerateTests => {
                let document = document()?;
                vec![
                    if site.has_selection {
                        ContextRequest::Selection { document }
                    } else {
                        ContextRequest::SymbolAt { document, line }
                    },
                    ContextRequest::Projects,
                ]
            }
            AiCommand::ReviewChanges => vec![ContextRequest::GitChanges],
            AiCommand::ExplainBuildFailure | AiCommand::ExplainTestFailure => {
                let run = site
                    .last_run
                    .ok_or_else(|| "run a build or test task first".to_owned())?;
                vec![
                    ContextRequest::TaskResult { run },
                    ContextRequest::Diagnostics { document: None },
                ]
            }
            AiCommand::ExplainDebuggerState => vec![ContextRequest::DebugSnapshot],
        })
    }
}
