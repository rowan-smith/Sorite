//! Tauri host for the Phase 2.5 WebView candidate (ADR 0027).
//!
//! The session host (owner thread, document bridge, wire types) lives in
//! `sorite-session-host` and is shared with the other experimental hosts;
//! this crate adds only the Tauri shell (`app`).

pub mod app;
pub mod contract;
pub mod renderer;
pub mod sandbox;
pub use sorite_session_host::{
    ai, appearance, debug, diagnostics, disk, documents, editing, extensions, files, history,
    languages, managed, navigation, owner, presentation, protocol, roots, search, semantics, tasks,
    terminal, toolchains, vcs, vcs_diff, vcs_history, vcs_merge, vcs_ops,
};
