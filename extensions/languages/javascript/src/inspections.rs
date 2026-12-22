//! Inspection families of the JavaScript and TypeScript tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{Certainty, InspectionFamily, SourceKind, SuppressForm};

pub const FAMILIES: &[InspectionFamily] = &[
    InspectionFamily {
        sources: &["typescript", "ts"],
        code_prefixes: &[],
        kind: SourceKind::Compiler,
        certainty: Certainty::Confirmed,
        category: "Compiler",
        explanation: "Errors of the TypeScript compiler (also for JavaScript with checkJs).",
        docs: None,
        docs_lowercase: false,
        suppress: Some(SuppressForm::LineBefore("// @ts-expect-error")),
        suppress_skip_extensions: &["jsx", "tsx"],
    },
    InspectionFamily {
        sources: &["eslint"],
        code_prefixes: &[],
        kind: SourceKind::Linter,
        certainty: Certainty::Confirmed,
        category: "Lint",
        explanation: "ESLint rules, matched on the syntax tree; plugin rules are named plugin/rule.",
        docs: Some("https://eslint.org/docs/latest/rules/{code}"),
        docs_lowercase: false,
        suppress: Some(SuppressForm::LineBefore(
            "// eslint-disable-next-line {code}",
        )),
        suppress_skip_extensions: &["jsx", "tsx"],
    },
];
