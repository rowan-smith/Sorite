//! SQL (`sorite.sql`): offline inspection of saved execution plans.
//!
//! What is here works without a database: a plan someone saved
//! (`EXPLAIN (FORMAT JSON)` from PostgreSQL, a `.sqlplan` from SQL Server)
//! is read as an artifact and shown as an operator tree with the plan's own
//! figures. Connections, schema-aware completion, execution and live plans
//! belong to the gated database packages (P4-028, P4-029); SQL parsing,
//! diagnostics and formatting wait for owner decision D-1. See
//! `docs/docs/roadmap/language-extensions-inspectors.md`.

use std::sync::Arc;

pub mod plan;

/// The SQL artifact inspectors, registered by the language registry under
/// `sorite.sql`.
pub fn artifact_providers() -> Vec<Arc<dyn ide_artifacts::ArtifactProvider>> {
    vec![Arc::new(plan::PlanProvider::new())]
}
