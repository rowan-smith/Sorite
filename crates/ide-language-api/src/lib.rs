//! The language provider contract (ADR 0042).
//!
//! Everything a language ecosystem crate (`ide-lang-*`) implements and
//! everything the host passes to it: language identity, capabilities, the
//! [`provider::LanguageProvider`] trait with its descriptors and errors,
//! bounded workspace snapshots, task plans and output parsing, prediction
//! inputs and results, and the language server launch description.
//!
//! This crate holds no implementation of any language, no registry and no
//! process or protocol code. It depends on `ide-contracts` for the shared
//! cancellation token; it never depends on `ide-languages`, `ide-core` or
//! any ecosystem crate (checked by `tests/dependencies.rs`).

pub mod analysis;
pub mod analysis_host;
pub mod blueprints;
pub mod build_definition;
mod capability;
pub mod components;
pub mod concurrency;
pub mod dependencies;
pub mod embedded;
pub mod frameworks;
pub mod injection;
pub mod inspections;
mod language;
pub mod markup;
pub mod migrations;
pub mod packages;
pub mod predict;
#[cfg(feature = "tree-sitter")]
mod predict_syntax;
pub mod profiling;
pub mod project_model;
pub mod project_templates;
pub mod provider;
pub mod queries;
pub mod refactoring;
pub mod relations;
mod server;
pub mod snapshot;
pub mod steps;
pub mod support;
pub mod task;
pub mod testing;
pub mod uri;

pub use capability::{Capability, CapabilitySet, DocumentCapabilities, ProviderKind};
pub use language::{DefinitionSource, LanguageId, PLAIN_TEXT};
pub use provider::LanguageVersion;
pub use server::{
    DocumentContexts, ProjectOf, SaveCheck, ServerConfig, ServerExtension, ServerReadiness,
    ServerStartup,
};

/// The contract types a provider implementation uses, in one import.
pub mod prelude {
    pub use crate::provider::*;
    pub use crate::snapshot::{SnapshotEntry, SnapshotLimits, WorkspaceSnapshot};
    pub use crate::task::{
        BuildArtifact, OutputParser, OutputStream, ParsedItem, Preparation, RawOutput, TaskAction,
        TaskDiagnostic, TaskOptions, TaskPlan, TaskSeverity, TestOutcome, TestResult,
    };
    pub use crate::testing::{
        TestDebug, TestFile, TestItem, TestKind, TestRef, TestRequest, TestSelection, TestSource,
    };
    pub use crate::{
        Capability, CapabilitySet, LanguageId, ServerConfig, ServerExtension, ServerReadiness,
        ServerStartup,
    };
}
