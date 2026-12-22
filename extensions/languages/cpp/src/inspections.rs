//! Inspection families of the C and C++ tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{Certainty, InspectionFamily, SourceKind, SuppressForm};

pub const FAMILIES: &[InspectionFamily] = &[
    InspectionFamily {
        sources: &["clang"],
        code_prefixes: &[],
        kind: SourceKind::Compiler,
        certainty: Certainty::Confirmed,
        category: "Compiler",
        explanation: "Errors and warnings of the Clang front end, through clangd.",
        docs: None,
        docs_lowercase: false,
        suppress: None,
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &["clang-tidy"],
        code_prefixes: &[],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Checks",
        explanation: "clang-tidy checks; some families (readability, modernize) are style advice.",
        docs: Some("https://clang.llvm.org/extra/clang-tidy/checks/list.html"),
        docs_lowercase: false,
        suppress: Some(SuppressForm::LineEnd("  // NOLINT({code})")),
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &["clangd"],
        code_prefixes: &[],
        kind: SourceKind::Analyser,
        certainty: Certainty::Heuristic,
        category: "Editor analysis",
        explanation: "clangd's own diagnostics such as unused includes, computed by the server.",
        docs: None,
        docs_lowercase: false,
        suppress: None,
        suppress_skip_extensions: &[],
    },
];
