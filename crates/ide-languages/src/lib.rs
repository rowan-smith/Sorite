//! Language subsystem: identification, syntax classification, the language
//! capability contract and language-server lifecycle.
//!
//! This crate knows nothing about windows or widgets and never decides
//! whether a workspace is trusted; callers (the core) make that decision
//! before asking for a language server.

pub mod accessibility;
pub mod contracts;
pub mod declarations;
pub mod dev_container;
pub mod doc_comments;
pub mod formats;
mod language;
mod lexical;
pub mod lsp;
pub mod measures;
pub mod provider;
pub mod structural;
pub mod structured;
pub mod stylesheets;
pub mod syntax;
pub mod syntax_service;
pub mod syntax_versions;

/// The engine of the Regex Playground (P4E-009), for the host: only this
/// crate knows the crates of languages.
#[cfg(feature = "regex")]
pub use ide_lang_regex::play as regex_play;

/// Feature files and their steps (P4E-060), for the host.
pub use ide_lang_gherkin as gherkin;

pub use ide_language_api::analysis;
pub use ide_language_api::blueprints;
pub use ide_language_api::components;
pub use ide_language_api::concurrency;
pub use ide_language_api::dependencies;
pub use ide_language_api::embedded;
pub use ide_language_api::frameworks;
pub use ide_language_api::injection;
pub use ide_language_api::inspections;
pub use ide_language_api::markup;
pub use ide_language_api::migrations;
pub use ide_language_api::packages;
/// The provider contract and its models live in `ide-language-api`
/// (ADR 0042) and are re-exported here.
pub use ide_language_api::predict;
pub use ide_language_api::profiling;
pub use ide_language_api::project_model;
pub use ide_language_api::project_templates;
pub use ide_language_api::queries;
pub use ide_language_api::refactoring;
pub use ide_language_api::relations;
pub use ide_language_api::steps;
pub use ide_language_api::support;
pub use ide_language_api::testing;
pub use ide_language_api::{
    Capability, CapabilitySet, DocumentCapabilities, LanguageVersion, ProviderKind,
};
pub use language::{
    CommentSyntax, DefinitionSource, IconTone, LanguageDefinition, LanguageIcon, LanguageId,
    LanguageRegistry, PLAIN_TEXT, RegistrationError,
};
pub use lexical::LexicalLanguage;
pub use syntax::{
    Block, FoldKind, GrammarId, HighlightClass, HighlightSpan, SyntaxEdit, SyntaxError, SyntaxFold,
    SyntaxFolds, SyntaxTree,
};
pub use syntax_service::{
    BlockAnswer, BlockQuestion, Enclosing, FoldsAnswer, Highlights, LiteralsSpec, MAX_ENCLOSING,
    RegionSet, SyntaxDoc, SyntaxLimits, SyntaxService, SyntaxUpdate,
};
