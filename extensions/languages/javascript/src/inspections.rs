//! Inspection families of the JavaScript and TypeScript tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{
    Certainty, DynamicUse, InspectionFamily, SourceKind, SuppressForm, UnusedCode, UnusedRule,
};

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

/// Unused-code rules of TypeScript and ESLint, and what makes them unsafe
/// to trust (P4-017).
pub const UNUSED: UnusedCode = UnusedCode {
    rules: &[
        UnusedRule {
            sources: &["typescript", "ts", "tsc"],
            codes: &[
                "6133", "6138", "6192", "6196", "6198", "6199", "6205", "TS6133", "TS6138",
                "TS6192", "TS6196", "TS6198", "TS6199", "TS6205", "7027", "TS7027",
            ],
        },
        UnusedRule {
            sources: &["eslint"],
            codes: &["no-unused-vars", "@typescript-eslint/no-unused-vars"],
        },
    ],
    dynamic: &[
        DynamicUse {
            marker: "eval(",
            reason: "the file evaluates code at run time",
        },
        DynamicUse {
            marker: "new Function(",
            reason: "the file builds functions at run time",
        },
        DynamicUse {
            marker: "import(",
            reason: "the file imports modules at run time",
        },
        DynamicUse {
            marker: "globalThis[",
            reason: "the file reaches names through globalThis",
        },
    ],
};
