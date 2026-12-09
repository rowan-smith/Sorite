//! Language identity.

use std::fmt;
use std::sync::Arc;

/// Stable identifier of a language, e.g. `rust` or `typescript`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct LanguageId(Arc<str>);

impl LanguageId {
    pub fn new(id: &str) -> Self {
        Self(Arc::from(id))
    }

    pub fn plain_text() -> Self {
        Self::new(PLAIN_TEXT)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_plain_text(&self) -> bool {
        &*self.0 == PLAIN_TEXT
    }
}

impl fmt::Display for LanguageId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

pub const PLAIN_TEXT: &str = "plaintext";

/// Where a language definition came from, for diagnostics and the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefinitionSource {
    BuiltIn,
    Extension(String),
}
