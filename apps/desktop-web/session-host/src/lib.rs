//! The shared session host for WebView frontends (Phase 2.5).
//!
//! One owner thread holds the [`ide_core::Ide`]; [`owner::OwnerHandle`]
//! sends it jobs through a bounded channel. [`documents`] implements the
//! document bridge (replica sync, undo, save, spans) and [`protocol`] the
//! wire types. Nothing here depends on Tauri or a WebView, so every
//! desktop host (Tauri 2 or 3, Wry or Servo) and a future local or remote
//! transport reuse it unchanged. See `docs/docs/architecture/desktop-web.md`.

pub mod ai;
pub mod appearance;
pub mod commands;
pub mod contract;
pub mod debug;
pub mod diagnostics;
pub mod disk;
pub mod documents;
pub mod editing;
pub mod extensions;
pub mod files;
pub mod history;
#[cfg(test)]
mod invalidation_tests;
pub mod languages;
pub mod managed;
pub mod navigation;
pub mod owner;
pub mod presentation;
pub mod protocol;
pub mod roots;
pub mod search;
pub mod semantics;
pub mod tasks;
pub mod terminal;
pub mod toolchains;
pub mod vcs;
pub mod vcs_diff;
pub mod vcs_history;
pub mod vcs_merge;
pub mod vcs_ops;
pub mod workbench;
