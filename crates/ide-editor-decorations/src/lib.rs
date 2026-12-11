//! First-party computed editor decorations (`sorite.decorations` 2,
//! ADR 0073).
//!
//! Each provider here is a [`ScanProvider`]: a pure line scanner that the
//! core's decorations subsystem drives from checkpoints over the visible
//! lines. Providers are bound by bundled extensions through
//! `contributes.capabilities` and exist in a session only while their
//! extension is active. They compute; frontends draw. Colours are theme
//! roles, never literal colours.
//!
//! The crate is compiled into the core by its `editor-decorations`
//! feature, like the language ecosystem crates (ADR 0042), and depends
//! only on the shared contracts.

use std::sync::Arc;

pub use ide_contracts::decorations::ScanProvider;

pub mod brackets;
pub mod indents;
mod lexical;

/// Every provider compiled into this build.
pub fn providers() -> Vec<Arc<dyn ScanProvider>> {
    vec![Arc::new(brackets::Brackets), Arc::new(indents::Indents)]
}

#[cfg(test)]
mod tests {
    #[test]
    fn provider_ids_are_unique_and_qualified() {
        let providers = super::providers();
        let mut ids: Vec<&str> = providers.iter().map(|p| p.id()).collect();
        assert!(ids.iter().all(|id| id.split_once('/').is_some()));
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), providers.len());
    }
}
