//! First-party computed editor decorations (`sorite.decorations` 2,
//! ADR 0073).
//!
//! A [`ScanProvider`] is a pure line scanner that the core's decorations
//! subsystem drives from checkpoints over the visible lines. A
//! [`LineProvider`] shows facts the core already has, such as problems. Providers are bound by bundled extensions through
//! `contributes.capabilities` and exist in a session only while their
//! extension is active. They compute; frontends draw. Colours are theme
//! roles, never literal colours.
//!
//! The crate is compiled into the core by its `editor-decorations`
//! feature, like the language ecosystem crates (ADR 0042), and depends
//! only on the shared contracts.

use std::sync::Arc;

pub use ide_contracts::decorations::{LineProvider, ScanProvider};

pub mod brackets;
pub mod colours;
pub mod columns;
pub mod coverage_lens;
pub mod error_lens;
pub mod git_lens;
pub mod indents;
mod lexical;
pub mod literals;
pub mod markers;
pub mod pictures;
pub mod suspects;
pub mod version_lens;

/// Every provider compiled into this build.
pub fn providers() -> Vec<Arc<dyn ScanProvider>> {
    vec![
        Arc::new(brackets::Brackets),
        Arc::new(indents::Indents),
        Arc::new(colours::Colours),
        Arc::new(literals::Literals),
        Arc::new(suspects::Suspects),
        Arc::new(markers::Markers),
        Arc::new(pictures::Pictures),
        Arc::new(columns::Columns),
    ]
}

/// Every provider of line decorations (version 3) compiled into this build.
pub fn line_providers() -> Vec<Arc<dyn LineProvider>> {
    vec![
        Arc::new(error_lens::ErrorLens),
        Arc::new(git_lens::GitLens),
        Arc::new(version_lens::VersionLens),
        Arc::new(coverage_lens::CoverageLens),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn provider_ids_are_unique_and_qualified() {
        let (scans, lines) = (super::providers(), super::line_providers());
        let scans = scans.iter().map(|p| p.id());
        let mut ids: Vec<&str> = scans.chain(lines.iter().map(|p| p.id())).collect();
        let count = ids.len();
        assert!(ids.iter().all(|id| id.split_once('/').is_some()));
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count);
    }
}
