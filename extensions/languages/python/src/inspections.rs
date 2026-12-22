//! Inspection families of the Python tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{Certainty, InspectionFamily, SourceKind, SuppressForm};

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
