//! What typescript-language-server can do from the refactoring catalogue
//! (P4-014). Its refactorings run `_typescript.applyRefactoring`, which
//! computes the edit with tsserver and sends it back for review; that one
//! command is allowlisted.

use ide_language_api::refactoring::{
    Mechanism, NO_SAFE_DELETE, RefactorCommand, RefactorEntry as E, RefactorOp as O, Support as S,
};

const fn action(kinds: &'static [&'static str], titles: &'static [&'static str]) -> Mechanism {
    Mechanism::CodeAction { kinds, titles }
}

pub const COMMANDS: &[RefactorCommand] = &[RefactorCommand {
    command: "_typescript.applyRefactoring",
    server_name: "typescript-language-server",
    min_version: Some("4.0"),
}];

pub const TABLE: &[E] = &[
    E::new(
        O::RenameSymbol,
        Mechanism::Rename,
        S::Verified,
        "Renames across the packages of the TypeScript project",
    ),
    E::new(
        O::MoveFile,
        Mechanism::FileRename,
        S::Verified,
        "Moving or renaming a module updates the imports of it",
    ),
    E::new(
        O::MoveSymbol,
        action(&["refactor.move"], &[]),
        S::Partial,
        "Move to a new file; not checked against expected output",
    ),
    E::new(
        O::ExtractVariable,
        action(
            &["refactor.extract.constant"],
            &["extract to constant in enclosing scope"],
        ),
        S::Verified,
        "A `const` in the enclosing scope",
    ),
    E::new(
        O::ExtractConstant,
        action(&["refactor.extract.constant"], &[]),
        S::Partial,
        "Every scope tsserver offers",
    ),
    E::new(
        O::ExtractFunction,
        action(&["refactor.extract.function"], &[]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractType,
        action(
            &[
                "refactor.extract.type",
                "refactor.extract.interface",
                "refactor.extract.typedef",
            ],
            &[],
        ),
        S::Partial,
        "On a selected type; not checked against expected output",
    ),
    E::unsupported(
        O::IntroduceParameter,
        "tsserver has no introduce-parameter refactoring",
    ),
    E::new(
        O::Inline,
        action(&["refactor.inline"], &[]),
        S::Partial,
        "Variables; not checked against expected output",
    ),
    E::unsupported(
        O::ChangeSignature,
        "tsserver only converts parameters to a destructured object (under Convert)",
    ),
    E::unsupported(O::SafeDelete, NO_SAFE_DELETE),
    E::new(
        O::OrganizeImports,
        action(&["source.organizeImports"], &[]),
        S::Partial,
        "Not checked against expected output",
    ),
    E::new(
        O::Convert,
        action(&["refactor.rewrite"], &[]),
        S::Partial,
        "Whatever rewrite tsserver offers at the caret",
    ),
];
