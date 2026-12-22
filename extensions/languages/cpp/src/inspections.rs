//! Inspection families of the C and C++ tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{
    Certainty, DynamicUse, InspectionFamily, SourceKind, SuppressForm, UnusedCode, UnusedRule,
};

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

/// Unused-code warnings of Clang, clangd and clang-tidy, and what makes
/// them unsafe to trust (P4-017).
pub const UNUSED: UnusedCode = UnusedCode {
    rules: &[UnusedRule {
        sources: &["clang", "clangd", "clang-tidy", "gcc"],
        codes: &[
            "-Wunused-variable",
            "-Wunused-function",
            "-Wunused-parameter",
            "-Wunused-private-field",
            "-Wunused-but-set-variable",
            "-Wunused-const-variable",
            "unused-includes",
            "misc-unused-parameters",
            "misc-unused-using-decls",
            "misc-include-cleaner",
        ],
    }],
    dynamic: &[
        DynamicUse {
            marker: "#if",
            reason: "conditional compilation: it may be used under other macros, platforms or configurations",
        },
        DynamicUse {
            marker: "dlsym",
            reason: "the file looks symbols up at run time",
        },
        DynamicUse {
            marker: "__attribute__((used))",
            reason: "marked used for the linker or foreign code",
        },
        DynamicUse {
            marker: "extern \"C\"",
            reason: "code with C linkage can be used by foreign code",
        },
        DynamicUse {
            marker: "dllexport",
            reason: "exported from a library: it may be used by other programs",
        },
    ],
};
