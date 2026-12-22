//! Inspection families of the Java tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{
    Certainty, DynamicUse, InspectionFamily, SourceKind, UnusedCode, UnusedRule,
};

pub const FAMILIES: &[InspectionFamily] = &[
    InspectionFamily {
        sources: &["Java"],
        code_prefixes: &[],
        kind: SourceKind::Compiler,
        certainty: Certainty::Confirmed,
        category: "Compiler",
        explanation: "Errors and warnings of the Eclipse Java compiler (JDT) in JDT LS.",
        docs: None,
        docs_lowercase: false,
        suppress: None,
        suppress_skip_extensions: &[],
    },
    InspectionFamily {
        sources: &["ErrorProne", "Error Prone"],
        code_prefixes: &[],
        kind: SourceKind::Analyser,
        certainty: Certainty::Confirmed,
        category: "Bug patterns",
        explanation: "Error Prone bug patterns, checked during compilation.",
        docs: Some("https://errorprone.info/bugpattern/{code}"),
        docs_lowercase: false,
        suppress: None,
        suppress_skip_extensions: &[],
    },
];

/// Unused-code problems of the Eclipse compiler in JDT LS (their
/// `IProblem` ids), and what makes them unsafe to trust (P4-017).
pub const UNUSED: UnusedCode = UnusedCode {
    rules: &[UnusedRule {
        sources: &["Java"],
        codes: &[
            // UnusedImport, UnusedPrivateField, UnusedPrivateMethod,
            // UnusedPrivateConstructor, UnusedPrivateType,
            // LocalVariableIsNeverUsed, ArgumentIsNeverUsed.
            "268435844",
            "570425421",
            "603979894",
            "603979895",
            "553648198",
            "536871238",
            "536871239",
        ],
    }],
    dynamic: &[
        DynamicUse {
            marker: "Class.forName",
            reason: "the file loads classes by name",
        },
        DynamicUse {
            marker: "getDeclared",
            reason: "the file uses reflection, which can reach members the compiler sees as unused",
        },
        DynamicUse {
            marker: "@Autowired",
            reason: "dependency injection sets members by reflection",
        },
        DynamicUse {
            marker: "@Inject",
            reason: "dependency injection sets members by reflection",
        },
        DynamicUse {
            marker: "@JsonProperty",
            reason: "serializers read and write members by reflection",
        },
        DynamicUse {
            marker: " native ",
            reason: "native methods can use members by name",
        },
    ],
};
