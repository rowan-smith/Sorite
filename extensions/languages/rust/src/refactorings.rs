//! What rust-analyzer can do from the refactoring catalogue (P4-014),
//! from its assists as a real server offers them.

use ide_language_api::refactoring::{
    Mechanism, NO_SAFE_DELETE, RefactorEntry as E, RefactorOp as O, Support as S,
};

const fn action(kinds: &'static [&'static str], titles: &'static [&'static str]) -> Mechanism {
    Mechanism::CodeAction { kinds, titles }
}

pub const TABLE: &[E] = &[
    E::new(
        O::RenameSymbol,
        Mechanism::Rename,
        S::Verified,
        "Renames items across the Cargo workspace; renaming a module renames its file",
    ),
    E::new(
        O::MoveFile,
        Mechanism::FileRename,
        S::Verified,
        "Renaming or moving a module file updates its `mod` declaration",
    ),
    E::new(
        O::MoveSymbol,
        action(
            &["refactor"],
            &["move module to file", "move to mod.rs", "move from mod.rs"],
        ),
        S::Partial,
        "Module moves only; not run against a real server",
    ),
    E::new(
        O::ExtractVariable,
        action(&["refactor.extract"], &["extract into variable"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractConstant,
        action(&["refactor.extract"], &["extract into constant"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractFunction,
        action(&["refactor.extract"], &["extract into function"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractType,
        action(
            &["refactor.extract"],
            &[
                "extract type as type alias",
                "extract struct from enum variant",
            ],
        ),
        S::Partial,
        "Type aliases and enum variant structs; not run against a real server",
    ),
    E::unsupported(
        O::IntroduceParameter,
        "rust-analyzer has no introduce-parameter assist",
    ),
    E::new(
        O::Inline,
        action(&["refactor.inline"], &[]),
        S::Verified,
        "Variables, calls and type aliases",
    ),
    E::unsupported(
        O::ChangeSignature,
        "rust-analyzer has no change-signature assist",
    ),
    E::unsupported(O::SafeDelete, NO_SAFE_DELETE),
    E::unsupported(
        O::OrganizeImports,
        "rust-analyzer offers no organize-imports action; use Remove Unused Imports",
    ),
    E::new(
        O::Convert,
        action(&["refactor.rewrite"], &[]),
        S::Partial,
        "Whatever rewrite the server offers at the caret",
    ),
];
