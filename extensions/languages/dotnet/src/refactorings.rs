//! What csharp-ls (Roslyn refactorings) can do from the refactoring
//! catalogue (P4-014). csharp-ls sends its refactorings without a kind, so
//! they are matched by title.

use ide_language_api::refactoring::{
    Mechanism, NO_SAFE_DELETE, RefactorEntry as E, RefactorOp as O, Support as S,
};

const fn titled(titles: &'static [&'static str]) -> Mechanism {
    Mechanism::CodeAction { kinds: &[], titles }
}

pub const TABLE: &[E] = &[
    E::new(
        O::RenameSymbol,
        Mechanism::Rename,
        S::Verified,
        "Renames across every project of the solution, including namespaces",
    ),
    E::unsupported(
        O::MoveFile,
        "csharp-ls does not update references when a file moves; Rename in the project tree moves the file only",
    ),
    E::new(
        O::MoveSymbol,
        titled(&["move type to "]),
        S::Partial,
        "Moving a type to its own file; not run against a real server",
    ),
    E::new(
        O::ExtractVariable,
        titled(&["introduce local"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractConstant,
        titled(&["introduce constant"]),
        S::Partial,
        "Not run against a real server",
    ),
    E::new(
        O::ExtractFunction,
        titled(&["extract method", "extract local function"]),
        S::Verified,
        "",
    ),
    E::new(
        O::ExtractType,
        titled(&["extract interface", "extract base class"]),
        S::Partial,
        "Roslyn asks for options in a dialog csharp-ls does not provide; the defaults are used",
    ),
    E::new(
        O::IntroduceParameter,
        titled(&["introduce parameter for "]),
        S::Partial,
        "Offered by csharp-ls; not checked against expected output",
    ),
    E::new(
        O::Inline,
        titled(&["inline temporary variable", "inline '"]),
        S::Verified,
        "Local variables; methods where Roslyn offers it",
    ),
    E::unsupported(
        O::ChangeSignature,
        "Roslyn's change signature needs a dialog csharp-ls does not provide",
    ),
    E::unsupported(O::SafeDelete, NO_SAFE_DELETE),
    E::unsupported(
        O::OrganizeImports,
        "csharp-ls offers no organize-imports action",
    ),
    E::new(
        O::Convert,
        titled(&["convert ", "use "]),
        S::Partial,
        "Whatever conversion Roslyn offers at the caret",
    ),
];
