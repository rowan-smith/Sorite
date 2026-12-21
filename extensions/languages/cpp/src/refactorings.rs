//! What clangd can do from the refactoring catalogue (P4-014). Its
//! refactorings ("tweaks") run `clangd.applyTweak`, which computes the
//! edit and sends it back for review; that one command is allowlisted.
//! Not yet run against a real server here, so nothing is verified.

use ide_language_api::refactoring::{
    Mechanism, NO_SAFE_DELETE, RefactorCommand, RefactorEntry as E, RefactorOp as O, Support as S,
};

const fn action(kinds: &'static [&'static str], titles: &'static [&'static str]) -> Mechanism {
    Mechanism::CodeAction { kinds, titles }
}

pub const COMMANDS: &[RefactorCommand] = &[RefactorCommand {
    command: "clangd.applyTweak",
    server_name: "clangd",
    min_version: Some("12"),
}];

const UNRUN: &str = "Offered by clangd; not yet run against a real server";

pub const TABLE: &[E] = &[
    E::new(
        O::RenameSymbol,
        Mechanism::Rename,
        S::Partial,
        "Across files clangd has indexed; not yet run against a real server",
    ),
    E::unsupported(
        O::MoveFile,
        "clangd does not update includes when a file moves",
    ),
    E::unsupported(O::MoveSymbol, "clangd has no move refactoring"),
    E::new(
        O::ExtractVariable,
        action(&["refactor"], &["extract subexpression to variable"]),
        S::Partial,
        UNRUN,
    ),
    E::unsupported(O::ExtractConstant, "clangd has no extract-constant tweak"),
    E::new(
        O::ExtractFunction,
        action(&["refactor"], &["extract to function"]),
        S::Partial,
        UNRUN,
    ),
    E::unsupported(O::ExtractType, "clangd has no extract-type tweak"),
    E::unsupported(
        O::IntroduceParameter,
        "clangd has no introduce-parameter tweak",
    ),
    E::unsupported(O::Inline, "clangd has no inline tweak"),
    E::unsupported(O::ChangeSignature, "clangd has no change-signature tweak"),
    E::unsupported(O::SafeDelete, NO_SAFE_DELETE),
    E::unsupported(
        O::OrganizeImports,
        "clangd offers include fixes as quick fixes, not organize imports",
    ),
    E::new(
        O::Convert,
        action(
            &["refactor"],
            &[
                "convert to raw string",
                "swap if branches",
                "expand auto type",
                "expand macro",
            ],
        ),
        S::Partial,
        UNRUN,
    ),
];
