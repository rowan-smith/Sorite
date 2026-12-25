//! The refactoring catalogue and each provider's table of what its
//! language server can do (P4-014).
//!
//! A provider declares, per operation, how its server performs it (a
//! rename, a file rename with reference updates, or code actions matched
//! by kind and title) and how well that is established (verified with a
//! real server, partial, unsupported). The host offers an operation only
//! where the table says the provider can perform it semantically and the
//! running server advertises the mechanism; otherwise it explains why.
//! Nothing here runs or asks a server anything.

/// One operation of the refactoring catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RefactorOp {
    /// Rename the symbol at the caret (types, members, namespaces,
    /// packages, modules: whatever the server renames).
    RenameSymbol,
    /// Rename or move a file or folder and update the references to it.
    MoveFile,
    /// Move the declaration at the caret to another file, module or
    /// namespace.
    MoveSymbol,
    ExtractVariable,
    ExtractConstant,
    /// Extract a method or function.
    ExtractFunction,
    /// Extract an interface, base class, trait or type alias.
    ExtractType,
    IntroduceParameter,
    /// Inline a variable, method or function.
    Inline,
    ChangeSignature,
    SafeDelete,
    OrganizeImports,
    /// A language construct conversion the server offers (rewrite).
    Convert,
}

impl RefactorOp {
    /// Every operation, in menu order.
    pub const ALL: [RefactorOp; 13] = [
        RefactorOp::RenameSymbol,
        RefactorOp::MoveFile,
        RefactorOp::MoveSymbol,
        RefactorOp::ExtractVariable,
        RefactorOp::ExtractConstant,
        RefactorOp::ExtractFunction,
        RefactorOp::ExtractType,
        RefactorOp::IntroduceParameter,
        RefactorOp::Inline,
        RefactorOp::ChangeSignature,
        RefactorOp::SafeDelete,
        RefactorOp::OrganizeImports,
        RefactorOp::Convert,
    ];

    /// What the person calls it, in a sentence ("rename", "extract
    /// variable").
    pub fn label(self) -> &'static str {
        match self {
            RefactorOp::RenameSymbol => "rename",
            RefactorOp::MoveFile => "move or rename files with reference updates",
            RefactorOp::MoveSymbol => "move",
            RefactorOp::ExtractVariable => "extract variable",
            RefactorOp::ExtractConstant => "extract constant",
            RefactorOp::ExtractFunction => "extract method or function",
            RefactorOp::ExtractType => "extract interface or type",
            RefactorOp::IntroduceParameter => "introduce parameter",
            RefactorOp::Inline => "inline",
            RefactorOp::ChangeSignature => "change signature",
            RefactorOp::SafeDelete => "safe delete",
            RefactorOp::OrganizeImports => "organize imports",
            RefactorOp::Convert => "convert",
        }
    }

    /// Whether the operation's edit depends on uses anywhere in the
    /// project (a rename, a safe delete, an inline of a function), so a
    /// server that has not indexed the whole project could leave some out.
    /// Such plans are made only while the server is ready (contract 3.29).
    pub fn project_wide(self) -> bool {
        !matches!(
            self,
            RefactorOp::ExtractVariable
                | RefactorOp::ExtractConstant
                | RefactorOp::ExtractFunction
                | RefactorOp::OrganizeImports
                | RefactorOp::Convert
        )
    }

    /// Stable key, as the compatibility matrices write it.
    pub fn key(self) -> &'static str {
        match self {
            RefactorOp::RenameSymbol => "rename",
            RefactorOp::MoveFile => "move-file",
            RefactorOp::MoveSymbol => "move-symbol",
            RefactorOp::ExtractVariable => "extract-variable",
            RefactorOp::ExtractConstant => "extract-constant",
            RefactorOp::ExtractFunction => "extract-function",
            RefactorOp::ExtractType => "extract-type",
            RefactorOp::IntroduceParameter => "introduce-parameter",
            RefactorOp::Inline => "inline",
            RefactorOp::ChangeSignature => "change-signature",
            RefactorOp::SafeDelete => "safe-delete",
            RefactorOp::OrganizeImports => "organize-imports",
            RefactorOp::Convert => "convert",
        }
    }

    /// Applies to the whole document rather than the selection.
    pub fn whole_document(self) -> bool {
        self == RefactorOp::OrganizeImports
    }
}

/// How a server performs an operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mechanism {
    /// `textDocument/rename`.
    Rename,
    /// `workspace/willRenameFiles`: the server returns the reference
    /// updates for a file or folder move, which the host applies with the
    /// move as one reviewed change.
    FileRename,
    /// Code actions at the selection. `kinds`: kind prefixes asked for
    /// and matched (empty: any kind, including none, for servers that do
    /// not mark their refactorings). `titles`: lower-case title prefixes,
    /// one of which must match (empty: any title of the kinds).
    CodeAction {
        kinds: &'static [&'static str],
        titles: &'static [&'static str],
    },
    /// No mechanism: the operation is not offered.
    None,
}

/// How well an entry is established.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// Exercised against a real server with known expected output.
    Verified,
    /// Offered, with the limits in the note (for example only some
    /// shapes, or not yet run against a real server).
    Partial,
    /// Not offered; the note says why.
    Unsupported,
}

impl Support {
    pub fn label(self) -> &'static str {
        match self {
            Support::Verified => "verified",
            Support::Partial => "partial",
            Support::Unsupported => "unsupported",
        }
    }
}

/// One row of a provider's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefactorEntry {
    pub op: RefactorOp,
    pub mechanism: Mechanism,
    pub support: Support,
    /// Why it is partial or unsupported, or what it covers; shown as the
    /// disabled-state explanation.
    pub note: &'static str,
}

impl RefactorEntry {
    pub const fn new(
        op: RefactorOp,
        mechanism: Mechanism,
        support: Support,
        note: &'static str,
    ) -> Self {
        Self {
            op,
            mechanism,
            support,
            note,
        }
    }

    /// An operation the provider does not offer, with the reason.
    pub const fn unsupported(op: RefactorOp, note: &'static str) -> Self {
        Self::new(op, Mechanism::None, Support::Unsupported, note)
    }

    /// Whether the host may offer it at all (the running server must still
    /// advertise the mechanism).
    pub fn offered(&self) -> bool {
        self.support != Support::Unsupported && self.mechanism != Mechanism::None
    }

    /// Whether a code action belongs to this entry: its kind under one of
    /// the kinds (or any kind when none are listed) and its title under
    /// one of the title prefixes (or any title when none are listed).
    pub fn matches_action(&self, kind: Option<&str>, title: &str) -> bool {
        let Mechanism::CodeAction { kinds, titles } = self.mechanism else {
            return false;
        };
        let kind = kind.unwrap_or("");
        let kind_ok = kinds.is_empty()
            || kinds
                .iter()
                .any(|k| kind == *k || kind.starts_with(&format!("{k}.")));
        let title = title.to_lowercase();
        let title_ok = titles.is_empty() || titles.iter().any(|t| title.starts_with(t));
        kind_ok && title_ok
    }
}

/// A server command the host may run because it only computes an edit and
/// sends it back for review (`workspace/applyEdit`), for server versions
/// from `min_version` (`None`: any version that reports one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefactorCommand {
    pub command: &'static str,
    /// The server name its `serverInfo` reports.
    pub server_name: &'static str,
    pub min_version: Option<&'static str>,
}

impl RefactorCommand {
    /// Whether `version` (as the server reported it) is allowed. A server
    /// that reports no version is refused: the allowlist is per version.
    pub fn allows(&self, name: Option<&str>, version: Option<&str>) -> bool {
        if name != Some(self.server_name) {
            return false;
        }
        let Some(version) = version else {
            return false;
        };
        match self.min_version {
            None => true,
            Some(min) => compare_versions(version, min) != std::cmp::Ordering::Less,
        }
    }
}

/// Code actions a server groups under one entry whose menu it expects its
/// own client to open (contract 3.33). The entry carries a client command;
/// the actions inside are data the server resolves like any other action.
#[derive(Debug, Clone, Copy)]
pub struct ActionGroups {
    /// The client commands such an entry carries.
    pub commands: &'static [&'static str],
    /// The actions inside an entry, from its command and arguments. An
    /// error says what is not as expected: the entry is then not opened.
    pub open:
        fn(command: &str, arguments: &[serde_json::Value]) -> Result<Vec<InnerAction>, String>,
}

/// An action inside a group.
#[derive(Debug, Clone, PartialEq)]
pub struct InnerAction {
    /// What it does, for a menu under the group's own title.
    pub title: String,
    /// As it is sent back to the server to get its edit.
    pub action: serde_json::Value,
    /// It fixes every occurrence in a scope that `action` names, so the
    /// server is asked with its fix-all request.
    pub fix_all: bool,
}

/// Compare dotted numeric versions (`6.10.1` > `6.9`); text after the
/// numbers (`-beta`) is ignored.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |v: &str| -> Vec<u64> {
        v.split('.')
            .map(|p| {
                p.chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0)
            })
            .collect()
    };
    let (a, b) = (parts(a), parts(b));
    for i in 0..a.len().max(b.len()) {
        let ord = a.get(i).unwrap_or(&0).cmp(b.get(i).unwrap_or(&0));
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    std::cmp::Ordering::Equal
}

/// Why safe delete is unsupported everywhere: no language server offers
/// it, and Sorite writes no analysers of its own.
pub const NO_SAFE_DELETE: &str = "No supported language server offers safe delete; it needs an analysis host, which is not adopted yet";

/// The entry for `op` in `table`.
pub fn entry(table: &[RefactorEntry], op: RefactorOp) -> Option<&RefactorEntry> {
    table.iter().find(|e| e.op == op)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: RefactorEntry = RefactorEntry::new(
        RefactorOp::ExtractVariable,
        Mechanism::CodeAction {
            kinds: &["refactor.extract"],
            titles: &["extract into variable"],
        },
        Support::Verified,
        "",
    );

    #[test]
    fn actions_match_by_kind_prefix_and_title() {
        assert!(ENTRY.matches_action(Some("refactor.extract"), "Extract into variable"));
        assert!(ENTRY.matches_action(Some("refactor.extract.variable"), "Extract into variable"));
        assert!(!ENTRY.matches_action(Some("refactor.extractor"), "Extract into variable"));
        assert!(!ENTRY.matches_action(Some("refactor.extract"), "Extract into function"));
        assert!(!ENTRY.matches_action(None, "Extract into variable"));
        let kindless = RefactorEntry::new(
            RefactorOp::Inline,
            Mechanism::CodeAction {
                kinds: &[],
                titles: &["inline temporary variable"],
            },
            Support::Verified,
            "",
        );
        assert!(kindless.matches_action(None, "Inline temporary variable"));
        assert!(!RefactorEntry::unsupported(RefactorOp::SafeDelete, "no").offered());
    }

    #[test]
    fn commands_are_allowed_per_server_and_version() {
        let c = RefactorCommand {
            command: "_typescript.applyRefactoring",
            server_name: "typescript-language-server",
            min_version: Some("4.0"),
        };
        assert!(c.allows(Some("typescript-language-server"), Some("6.1.0")));
        assert!(c.allows(Some("typescript-language-server"), Some("4.0.0-beta")));
        assert!(!c.allows(Some("typescript-language-server"), Some("3.9.9")));
        assert!(!c.allows(Some("typescript-language-server"), None));
        assert!(!c.allows(Some("other"), Some("9.0")));
        assert_eq!(compare_versions("6.10", "6.9"), std::cmp::Ordering::Greater);
    }

    #[test]
    fn the_catalogue_is_complete_and_keys_are_unique() {
        let mut keys: Vec<_> = RefactorOp::ALL.iter().map(|o| o.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), RefactorOp::ALL.len());
    }
}
