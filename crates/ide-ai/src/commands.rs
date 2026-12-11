//! Typed handles for the built-in workflows.
//!
//! The commands' titles, prompts, routes and context recipes are data in
//! [`crate::workflows`]; this enum only names the built-in entries for the
//! frontends' menus and the wire (which predate the registry). Nothing
//! here decides behaviour.

use crate::host::ContextRequest;
use crate::registry::Purpose;
pub use crate::workflows::CommandSite;
use crate::workflows::Workflow;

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
    /// Explain Sorite's deterministic prediction for the paused frame.
    ExplainPrediction,
    /// Suggest the cause of the stop and propose a source fix with a
    /// regression test (a normal reviewed edit proposal).
    DebugFix,
}

impl AiCommand {
    pub const ALL: [AiCommand; 11] = [
        AiCommand::ExplainSelection,
        AiCommand::ExplainSymbol,
        AiCommand::ExplainDiagnostic,
        AiCommand::SuggestFix,
        AiCommand::GenerateTests,
        AiCommand::ReviewChanges,
        AiCommand::ExplainBuildFailure,
        AiCommand::ExplainTestFailure,
        AiCommand::ExplainDebuggerState,
        AiCommand::ExplainPrediction,
        AiCommand::DebugFix,
    ];

    /// The id of the built-in workflow this command runs.
    pub fn id(self) -> &'static str {
        match self {
            AiCommand::ExplainSelection => "sorite.workflow.explainSelection",
            AiCommand::ExplainSymbol => "sorite.workflow.explainSymbol",
            AiCommand::ExplainDiagnostic => "sorite.workflow.explainDiagnostic",
            AiCommand::SuggestFix => "sorite.workflow.suggestFix",
            AiCommand::GenerateTests => "sorite.workflow.generateTests",
            AiCommand::ReviewChanges => "sorite.workflow.reviewChanges",
            AiCommand::ExplainBuildFailure => "sorite.workflow.explainBuildFailure",
            AiCommand::ExplainTestFailure => "sorite.workflow.explainTestFailure",
            AiCommand::ExplainDebuggerState => "sorite.workflow.explainDebuggerState",
            AiCommand::ExplainPrediction => "sorite.workflow.explainPrediction",
            AiCommand::DebugFix => "sorite.workflow.debugFix",
        }
    }

    /// The built-in workflow entry.
    pub fn workflow(self) -> Workflow {
        crate::workflows::built_in_workflows()
            .into_iter()
            .find(|w| w.id == self.id())
            .expect("every command names a built-in workflow")
    }

    pub fn title(self) -> String {
        self.workflow().title.into_owned()
    }

    pub fn proposes_edits(self) -> bool {
        self.workflow().proposes_edits()
    }

    pub fn purpose(self) -> Purpose {
        self.workflow().purpose()
    }

    pub fn question(self) -> String {
        self.workflow().question()
    }

    pub fn is_debugger(self) -> bool {
        self.workflow().is_debugger()
    }

    pub fn context(self, site: &CommandSite) -> Result<Vec<ContextRequest>, String> {
        self.workflow().context(site)
    }
}
