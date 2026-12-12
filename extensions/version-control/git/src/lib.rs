//! The Git provider of the provider-neutral version control layer
//! (`ide-vcs`), as a first-party extension crate (ADR 0078).
//!
//! Git concepts (index, HEAD, refs, submodules, worktrees) stay here and
//! reach consumers only as provider-defined labels and capabilities.
//! Read-only work never runs code a repository controls (hooks, filters,
//! external diff or text conversion, credential or remote helpers, signing
//! or monitor commands): see `docs/architecture/version-control.md`.
//!
//! The implementation keeps its module layout from `ide-vcs` (`git/`); the
//! shared modules it builds on are named at the crate root, as they were
//! there.

use ide_vcs::{diff, history, merge, model, operation, provider};

mod git;

pub use git::*;
