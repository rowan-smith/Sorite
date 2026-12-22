//! Inspection families of the .NET tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{Certainty, InspectionFamily, SourceKind, SuppressForm};

pub const FAMILIES: &[InspectionFamily] = &[
    InspectionFamily {
        sources: &[],
        code_prefixes: &["CS"],
        kind: SourceKind::Compiler,
        certainty: Certainty::Confirmed,
        category: "Compiler",
        explanation: "Errors and warnings of the C# compiler (Roslyn).",
        docs: Some("https://learn.microsoft.com/dotnet/csharp/misc/{code}"),
        docs_lowercase: true,
        suppress: Some(SuppressForm::Around(
            "#pragma warning disable {code}",
            "#pragma warning restore {code}",
        )),
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &[],
        code_prefixes: &["CA"],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Code quality",
        explanation: "Roslyn code-quality analysers (the .NET SDK analysers), run on the compiled program.",
        docs: Some(
            "https://learn.microsoft.com/dotnet/fundamentals/code-analysis/quality-rules/{code}",
        ),
        docs_lowercase: true,
        suppress: Some(SuppressForm::Around(
            "#pragma warning disable {code}",
            "#pragma warning restore {code}",
        )),
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &[],
        code_prefixes: &["IDE"],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Code style",
        explanation: "Roslyn code-style analysers, configured in .editorconfig.",
        docs: Some(
            "https://learn.microsoft.com/dotnet/fundamentals/code-analysis/style-rules/{code}",
        ),
        docs_lowercase: true,
        suppress: Some(SuppressForm::Around(
            "#pragma warning disable {code}",
            "#pragma warning restore {code}",
        )),
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &[],
        code_prefixes: &["VSTHRD"],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Threading",
        explanation: "Microsoft.VisualStudio.Threading analysers: async and threading mistakes.",
        docs: Some("https://microsoft.github.io/vs-threading/analyzers/{code}.html"),
        docs_lowercase: false,
        suppress: Some(SuppressForm::Around(
            "#pragma warning disable {code}",
            "#pragma warning restore {code}",
        )),
        suppress_skip_extensions: &[],
    },
];
