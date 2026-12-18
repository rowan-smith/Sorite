//! SQL (`sorite.sql`): offline inspection of saved execution plans.
//!
//! What is here works without a database: a plan someone saved
//! (`EXPLAIN (FORMAT JSON)` from PostgreSQL, a `.sqlplan` from SQL Server)
//! is read as an artifact and shown as an operator tree with the plan's own
//! figures. Connections, schema-aware completion, execution and live plans
//! belong to the gated database packages (P4-028, P4-029).
//!
//! The analyser in [`analysis`] (ADR 0095) gives lexical diagnostics,
//! outline, folding, keyword completion and checked formatting. It is a
//! lexer, not a parser: full syntax analysis waits for the parser decision.
//! See `docs/docs/roadmap/language-extensions-inspectors.md`.

use std::sync::Arc;

pub mod analysis;
pub mod plan;

/// The SQL artifact inspectors, registered by the language registry under
/// `sorite.sql`.
pub fn artifact_providers() -> Vec<Arc<dyn ide_artifacts::ArtifactProvider>> {
    vec![Arc::new(plan::PlanProvider::new())]
}

/// The SQL language providers (the analyser), registered under
/// `sorite.sql`.
pub fn providers() -> Vec<Arc<dyn ide_language_api::provider::LanguageProvider>> {
    vec![Arc::new(analysis::SqlAnalysisProvider::new())]
}
