//! Inspection families of the Rust tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{Certainty, InspectionFamily, SourceKind, SuppressForm};

pub const FAMILIES: &[InspectionFamily] = &[
    InspectionFamily {
        sources: &["clippy"],
        code_prefixes: &[],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Lints",
        explanation: "Clippy lints: correctness, suspicious code, complexity, performance and style, checked on the compiled program.",
        docs: Some("https://rust-lang.github.io/rust-clippy/master/index.html#{code}"),
        docs_lowercase: false,
        suppress: Some(SuppressForm::AttributeBefore("#[allow({code})]")),
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &["rustc"],
        code_prefixes: &["E"],
        kind: SourceKind::Compiler,
        certainty: Certainty::Confirmed,
        category: "Compiler",
        explanation: "Errors of the Rust compiler, explained in the compiler's error index.",
        docs: Some("https://doc.rust-lang.org/error_codes/{code}.html"),
        docs_lowercase: false,
        suppress: None,
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &["rustc"],
        code_prefixes: &[],
        kind: SourceKind::Compiler,
        certainty: Certainty::Confirmed,
        category: "Compiler",
        explanation: "Warnings and lints of the Rust compiler.",
        docs: Some("https://doc.rust-lang.org/rustc/lints/listing/index.html"),
        docs_lowercase: false,
        suppress: Some(SuppressForm::AttributeBefore("#[allow({code})]")),
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &["rust-analyzer"],
        code_prefixes: &[],
        kind: SourceKind::Analyser,
        certainty: Certainty::Heuristic,
        category: "Editor analysis",
        explanation: "rust-analyzer's own diagnostics, computed without the compiler; some are marked experimental and can be wrong.",
        docs: None,
        docs_lowercase: false,
        suppress: None,
        suppress_skip_extensions: &[],
    },
];
