//! What Pyright can do from the refactoring catalogue (P4-014): rename
//! only. It offers no refactoring code actions.

use ide_language_api::refactoring::{
    Mechanism, NO_SAFE_DELETE, RefactorEntry as E, RefactorOp as O, Support as S,
};

const NONE: &str = "Pyright offers no refactoring code actions";

pub const TABLE: &[E] = &[
    E::new(
        O::RenameSymbol,
        Mechanism::Rename,
        S::Verified,
        "Renames across the packages Pyright analyses",
    ),
    E::unsupported(
        O::MoveFile,
        "Pyright does not update imports when a file moves; Rename in the project tree moves the file only",
    ),
    E::unsupported(O::MoveSymbol, NONE),
    E::unsupported(O::ExtractVariable, NONE),
    E::unsupported(O::ExtractConstant, NONE),
    E::unsupported(O::ExtractFunction, NONE),
    E::unsupported(O::ExtractType, NONE),
    E::unsupported(O::IntroduceParameter, NONE),
    E::unsupported(O::Inline, NONE),
    E::unsupported(O::ChangeSignature, NONE),
    E::unsupported(O::SafeDelete, NO_SAFE_DELETE),
    E::unsupported(
        O::OrganizeImports,
        "Pyright offers organize imports only as a server command that edits files itself, which Sorite does not run",
    ),
    E::unsupported(O::Convert, NONE),
];
