//! The language capability contract.
//!
//! A capability is something the IDE can ask about a document. Each
//! capability is served by at most one provider kind at a time: lightweight
//! syntax providers (Tree-sitter, in-process) or semantic providers (a
//! language server, out of process). The UI uses [`ProviderKind`] to show the
//! user where a result came from.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    SyntaxHighlighting,
    Diagnostics,
    Completion,
    Hover,
    Definition,
    References,
    Rename,
    Formatting,
    CodeActions,
    SignatureHelp,
}

impl Capability {
    pub const ALL: [Capability; 10] = [
        Capability::SyntaxHighlighting,
        Capability::Diagnostics,
        Capability::Completion,
        Capability::Hover,
        Capability::Definition,
        Capability::References,
        Capability::Rename,
        Capability::Formatting,
        Capability::CodeActions,
        Capability::SignatureHelp,
    ];

    const fn bit(self) -> u16 {
        1 << self as u16
    }

    pub fn label(self) -> &'static str {
        match self {
            Capability::SyntaxHighlighting => "syntax highlighting",
            Capability::Diagnostics => "diagnostics",
            Capability::Completion => "completion",
            Capability::Hover => "hover",
            Capability::Definition => "go to definition",
            Capability::References => "references",
            Capability::Rename => "rename",
            Capability::Formatting => "formatting",
            Capability::CodeActions => "code actions",
            Capability::SignatureHelp => "signature help",
        }
    }
}

/// A compact set of capabilities.
#[derive(Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct CapabilitySet(u16);

impl CapabilitySet {
    pub const fn empty() -> Self {
        Self(0)
    }

    pub fn with(mut self, capability: Capability) -> Self {
        self.insert(capability);
        self
    }

    pub fn insert(&mut self, capability: Capability) {
        self.0 |= capability.bit();
    }

    pub fn contains(self, capability: Capability) -> bool {
        self.0 & capability.bit() != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Capability> {
        Capability::ALL
            .into_iter()
            .filter(move |c| self.contains(*c))
    }
}

impl fmt::Debug for CapabilitySet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.iter()).finish()
    }
}

/// Where a capability is served from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderKind {
    /// In-process syntax analysis (Tree-sitter). Fast, approximate, no
    /// code execution.
    Syntax,
    /// A language server. Semantic, may execute workspace code (build
    /// scripts, proc macros), therefore gated by workspace trust.
    Semantic,
}

/// Capabilities available for one document right now, split by provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DocumentCapabilities {
    pub syntax: CapabilitySet,
    pub semantic: CapabilitySet,
}

impl DocumentCapabilities {
    /// Which provider serves `capability`; semantic providers win when both
    /// offer it.
    pub fn provider(&self, capability: Capability) -> Option<ProviderKind> {
        if self.semantic.contains(capability) {
            Some(ProviderKind::Semantic)
        } else if self.syntax.contains(capability) {
            Some(ProviderKind::Syntax)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_operations_and_provider_precedence() {
        let syntax = CapabilitySet::empty().with(Capability::SyntaxHighlighting);
        let semantic = CapabilitySet::empty()
            .with(Capability::Diagnostics)
            .with(Capability::Definition);
        let caps = DocumentCapabilities { syntax, semantic };
        assert_eq!(
            caps.provider(Capability::SyntaxHighlighting),
            Some(ProviderKind::Syntax)
        );
        assert_eq!(
            caps.provider(Capability::Definition),
            Some(ProviderKind::Semantic)
        );
        assert_eq!(caps.provider(Capability::Rename), None);
        assert_eq!(semantic.iter().count(), 2);
        assert!(CapabilitySet::empty().is_empty());
    }
}
