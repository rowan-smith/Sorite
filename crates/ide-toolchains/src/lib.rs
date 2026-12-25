//! Shared toolchain model and discovery (Phase 3 task 013A).
//!
//! Ecosystems contribute [`probe::Probes`] (data); this crate expands
//! them on a [`host::Host`], finds installations with their origin,
//! version, architecture and health, applies explicit overrides, and
//! describes problems with one [`model::Diagnostic`] shape. It knows no
//! ecosystem and depends on no language crate.

pub mod arch;
pub mod components;
pub mod discover;
pub mod host;
pub mod install;
pub mod launch;
pub mod model;
pub mod overrides;
pub mod path_search;
pub mod probe;
pub mod requirements;

pub use discover::{Limits, Options, Override, discover, find_tool};
pub use host::{CachingRunner, Host, Registry, RunLimits, RunOutcome, Runner, SupervisedRunner};
pub use launch::{Imported, LaunchEnvironment, LaunchKind};
pub use model::{
    Arch, Choice, Diagnostic, Health, Installation, Origin, Os, OverrideScope, Problem, Snapshot,
    Stats, ToolKind, VersionSource,
};
pub use path_search::{find_on_path, find_versioned_on_path};
pub use probe::Probes;
