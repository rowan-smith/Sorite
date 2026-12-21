//! What Eclipse JDT LS can do from the refactoring catalogue (P4-014),
//! from its documented code action kinds. Not yet run against a real
//! server here, so nothing is marked verified.

use ide_language_api::refactoring::{
    Mechanism, NO_SAFE_DELETE, RefactorEntry as E, RefactorOp as O, Support as S,
};

const fn action(kinds: &'static [&'static str], titles: &'static [&'static str]) -> Mechanism {
    Mechanism::CodeAction { kinds, titles }
}

const UNRUN: &str = "Advertised by JDT LS; not yet run against a real server";

pub const TABLE: &[E] = &[
    E::new(
        O::RenameSymbol,
        Mechanism::Rename,
        S::Partial,
        "Types, members and packages; not yet run against a real server",
    ),
    E::new(
        O::MoveFile,
        Mechanism::FileRename,
        S::Partial,
        "Moving a class file updates its package and imports; not yet run against a real server",
    ),
    E::unsupported(
        O::MoveSymbol,
        "JDT LS moves need its own client-side dialog",
    ),
    E::new(
        O::ExtractVariable,
        action(&["refactor.extract.variable"], &[]),
        S::Partial,
        UNRUN,
    ),
    E::new(
        O::ExtractConstant,
        action(&["refactor.extract.constant"], &[]),
        S::Partial,
        UNRUN,
    ),
    E::new(
        O::ExtractFunction,
        action(&["refactor.extract.function"], &[]),
        S::Partial,
        UNRUN,
    ),
    E::unsupported(
        O::ExtractType,
        "JDT LS extracts interfaces through a client-side dialog",
    ),
    E::new(
        O::IntroduceParameter,
        action(&["refactor.introduce.parameter"], &[]),
        S::Partial,
        UNRUN,
    ),
    E::new(
        O::Inline,
        action(&["refactor.inline"], &[]),
        S::Partial,
        UNRUN,
    ),
    E::unsupported(
        O::ChangeSignature,
        "JDT LS changes signatures through a client-side dialog",
    ),
    E::unsupported(O::SafeDelete, NO_SAFE_DELETE),
    E::new(
        O::OrganizeImports,
        action(&["source.organizeImports"], &[]),
        S::Partial,
        UNRUN,
    ),
    E::new(
        O::Convert,
        action(&["refactor.rewrite"], &[]),
        S::Partial,
        UNRUN,
    ),
];
