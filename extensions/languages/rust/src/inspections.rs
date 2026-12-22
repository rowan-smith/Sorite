//! Inspection families of the Rust tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{
    Certainty, DynamicUse, InspectionFamily, SourceKind, SuppressForm, UnusedCode, UnusedRule,
};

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

/// Unused-code rules of rustc and rust-analyzer, and what makes them
/// unsafe to trust (P4-017).
pub const UNUSED: UnusedCode = UnusedCode {
    rules: &[UnusedRule {
        sources: &["rustc", "rust-analyzer"],
        codes: &[
            "dead_code",
            "unused_imports",
            "unused_variables",
            "unused_mut",
            "unused_assignments",
            "unused_macros",
            "unreachable_code",
            "unreachable_patterns",
        ],
    }],
    dynamic: &[
        DynamicUse {
            marker: "#[cfg",
            reason: "conditional compilation: it may be used under other features, targets or test builds",
        },
        DynamicUse {
            marker: "cfg!(",
            reason: "conditional compilation: it may be used under other features or targets",
        },
        DynamicUse {
            marker: "#[no_mangle]",
            reason: "items exported by symbol name can be used by foreign code",
        },
        DynamicUse {
            marker: "#[export_name",
            reason: "items exported by symbol name can be used by foreign code",
        },
        DynamicUse {
            marker: "extern \"C\"",
            reason: "code reached through the C ABI can be used by foreign code",
        },
    ],
};
