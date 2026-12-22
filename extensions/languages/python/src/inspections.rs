//! Inspection families of the Python tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{
    Certainty, DynamicUse, InspectionFamily, SourceKind, SuppressForm, UnusedCode, UnusedRule,
};

pub const FAMILIES: &[InspectionFamily] = &[
    InspectionFamily {
        sources: &["Pyright", "basedpyright"],
        code_prefixes: &[],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Type checking",
        explanation: "Pyright's type checker: type errors, undefined names, unreachable or unused code.",
        docs: Some("https://microsoft.github.io/pyright/#/configuration?id={code}"),
        docs_lowercase: true,
        suppress: Some(SuppressForm::LineEnd("  # pyright: ignore[{code}]")),
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &["Ruff"],
        code_prefixes: &[],
        kind: SourceKind::Linter,
        certainty: Certainty::Confirmed,
        category: "Lint",
        explanation: "Ruff rules (pyflakes, pycodestyle, isort and others), matched on the syntax tree.",
        docs: Some("https://docs.astral.sh/ruff/rules/#{code}"),
        docs_lowercase: false,
        suppress: Some(SuppressForm::LineEnd("  # noqa: {code}")),
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &["mypy"],
        code_prefixes: &[],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Type checking",
        explanation: "mypy's type checker.",
        docs: Some("https://mypy.readthedocs.io/en/stable/error_code_list.html#code-{code}"),
        docs_lowercase: false,
        suppress: Some(SuppressForm::LineEnd("  # type: ignore[{code}]")),
        suppress_skip_extensions: &[],
    },
];

/// Unused-code rules of Pyright and Ruff, and what makes them unsafe to
/// trust (P4-017).
pub const UNUSED: UnusedCode = UnusedCode {
    rules: &[
        UnusedRule {
            sources: &["Pyright", "basedpyright"],
            codes: &[
                "reportUnusedImport",
                "reportUnusedClass",
                "reportUnusedFunction",
                "reportUnusedVariable",
            ],
        },
        UnusedRule {
            sources: &["Ruff"],
            codes: &["F401", "F841"],
        },
    ],
    dynamic: &[
        DynamicUse {
            marker: "getattr(",
            reason: "the file looks names up at run time (getattr)",
        },
        DynamicUse {
            marker: "importlib",
            reason: "the file imports modules at run time",
        },
        DynamicUse {
            marker: "__import__(",
            reason: "the file imports modules at run time",
        },
        DynamicUse {
            marker: "globals()",
            reason: "the file reaches names through globals()",
        },
        DynamicUse {
            marker: "__all__",
            reason: "names listed in __all__ are the module's public interface",
        },
        DynamicUse {
            marker: "sys.platform",
            reason: "code depends on the platform: it may be used on another one",
        },
        DynamicUse {
            marker: "sys.version_info",
            reason: "code depends on the Python version: it may be used on another one",
        },
    ],
};
