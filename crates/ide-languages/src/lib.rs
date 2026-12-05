//! Language subsystem: identification, syntax classification, the language
//! capability contract and language-server lifecycle.
//!
//! This crate knows nothing about windows or widgets and never decides
//! whether a workspace is trusted; callers (the core) make that decision
//! before asking for a language server.

mod capability;
mod language;
pub mod lsp;
pub mod syntax;

pub use capability::{Capability, CapabilitySet, DocumentCapabilities, ProviderKind};
pub use language::{
    DefinitionSource, LanguageDefinition, LanguageId, LanguageRegistry, PLAIN_TEXT,
    RegistrationError,
};
pub use syntax::{GrammarId, HighlightClass, HighlightSpan, SyntaxError, SyntaxTree};
