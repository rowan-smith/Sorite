//! Inspection families of the .NET tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{
    Certainty, DynamicUse, InspectionFamily, SourceKind, SuppressForm, UnusedCode, UnusedRule,
};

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

/// Unused-code rules of the C# compiler and the IDE analysers, and what
/// makes them unsafe to trust (P4-017).
pub const UNUSED: UnusedCode = UnusedCode {
    rules: &[UnusedRule {
        sources: &[],
        codes: &[
            "CS0168", "CS0169", "CS0219", "CS0414", "CS8019", "IDE0005", "IDE0051", "IDE0052",
            "IDE0059", "IDE0060", "CS0162",
        ],
    }],
    dynamic: &[
        DynamicUse {
            marker: "#if",
            reason: "conditional compilation: it may be used under other symbols or target frameworks",
        },
        DynamicUse {
            marker: "typeof(",
            reason: "the file uses reflection, which can reach members the compiler sees as unused",
        },
        DynamicUse {
            marker: "BindingFlags",
            reason: "the file uses reflection, which can reach members the compiler sees as unused",
        },
        DynamicUse {
            marker: "Activator.CreateInstance",
            reason: "the file creates types by reflection",
        },
        DynamicUse {
            marker: "[DllImport",
            reason: "native interop can use members by name",
        },
        DynamicUse {
            marker: "[LibraryImport",
            reason: "native interop can use members by name",
        },
        DynamicUse {
            marker: "[JsonProperty",
            reason: "serializers read and write members by reflection",
        },
        DynamicUse {
            marker: "[DataMember",
            reason: "serializers read and write members by reflection",
        },
        DynamicUse {
            marker: "[UnsafeAccessor",
            reason: "unsafe accessors reach private members by name",
        },
    ],
};
