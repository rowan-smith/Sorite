//! Inspection families of the Java tools (P4-016): where each kind of
//! finding comes from, how certain it is and where its rules are
//! documented. Findings themselves come from the tools.

use ide_language_api::inspections::{Certainty, InspectionFamily, SourceKind};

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
