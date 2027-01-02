//! Gherkin (`sorite.gherkin`, P4E-060): what a `.feature` file says, the
//! cases that it runs as, and which step definition each step means.
//!
//! The rules are those of Cucumber. Its compatibility kit, which every
//! Cucumber is measured with, is the check for them: see the tests. The
//! step definitions themselves are read by the language modules
//! ([`ide_language_api::steps`]).
//!
//! It reads no file and runs nothing.

use std::sync::Arc;

use ide_language_api::analysis::Analyser;
use ide_language_api::provider::{LanguageProvider, ProviderId, ProviderRole};

mod analyse;
mod cases;
mod format;
pub mod highlight;
mod matching;
mod read;
#[cfg(test)]
mod tests;

pub use analyse::GherkinAnalyser;
pub use cases::{Case, CaseStep, cases};
pub use ide_language_api::steps as api;
pub use matching::{Matcher, Why, beginning, compile, example, expression_for, kinds};
pub use read::{
    Block, BlockKind, Cell, DocText, Fault, Feature, Row, Step, StepKind, Tag, Words, languages,
    read,
};

/// The ending of the files, and the id of their language.
pub const EXTENSION: &str = "feature";
pub const LANGUAGE: &str = "gherkin";

/// The providers, registered under `sorite.gherkin`.
pub fn providers() -> Vec<Arc<dyn LanguageProvider>> {
    vec![Arc::new(AnalysisProvider::new())]
}

#[derive(Debug)]
pub struct AnalysisProvider {
    id: ProviderId,
}

impl AnalysisProvider {
    pub fn new() -> Self {
        Self {
            id: ProviderId::parse("sorite.gherkin/analysis")
                .expect("bundled provider ids are valid"),
        }
    }
}

impl Default for AnalysisProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LanguageProvider for AnalysisProvider {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn roles(&self) -> &[ProviderRole] {
        &[ProviderRole::Analysis]
    }

    fn highlighter(&self) -> Option<Arc<dyn ide_contracts::decorations::ScanProvider>> {
        Some(Arc::new(highlight::Highlighter))
    }

    fn analyser(&self) -> Option<Arc<dyn Analyser>> {
        Some(Arc::new(GherkinAnalyser))
    }
}
