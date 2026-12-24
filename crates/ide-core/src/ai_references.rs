//! References to Sorite's own results in AI answers, and the provenance
//! taxonomy every AI surface shows (AW-011; specification sections 8
//! and 9).
//!
//! An answer may name a result Sorite produced, in backticks:
//!
//! | Written | Opens | Exists when |
//! |---|---|---|
//! | `evidence:N` | the record on its session card (Agents window) | exactly one agent session of this conversation has record N |
//! | `test-run:N` | the Tests view at that run | the test run exists |
//! | `profile:N` | the Profiler at that capture | the profile exists |
//! | `change:path` | the version control comparison of the file | the file has a change and may be shared |
//! | `view:architecture` | the architecture view | the project model has more than one unit |
//! | `view:inspections` | the Problems window's Inspections tab | always |
//! | `view:refactoring` | the refactoring preview | a preview is open |
//!
//! As with file and symbol links ([`crate::ai_links`]), the core decides:
//! a name that does not resolve, is ambiguous, or belongs to another
//! conversation stays plain text. A reference is a place to open, never an
//! action. Bounded by [`MAX_REFERENCES`]. Services and databases have no
//! references: they wait for their own approvals.
//!
//! Each reference carries its [`Provenance`]: what Sorite observed, what a
//! provider marks authoritative, what Sorite derived, or what a model
//! claimed. The same four labels are used for shared context
//! ([`ide_ai::context::FactClass`]) and for agent evidence.

use std::path::PathBuf;

use ide_contracts::wire::{AgentSessionId, EvidenceKind, EvidenceRecord};

use crate::Ide;
use crate::conversation_store::ConversationId;

/// Most references one answer gets.
pub const MAX_REFERENCES: usize = 16;

/// The reference kinds an answer may write.
const KINDS: [&str; 5] = ["evidence", "test-run", "profile", "change", "view"];

/// Whether `token` (backticked) is written as a reference, resolved or
/// not: never a symbol name for links, citation checks or retrieval.
pub(crate) fn is_reference(token: &str) -> bool {
    token
        .split_once(':')
        .is_some_and(|(kind, rest)| KINDS.contains(&kind) && !rest.starts_with(':'))
}

/// What something shown rests on (specification section 9). Always shown
/// with its label and an icon, never by colour alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provenance {
    /// Something Sorite ran or read.
    Observed,
    /// A semantic fact a provider marks authoritative.
    Authoritative,
    /// Computed by Sorite, not observed: approximate facts, analyses,
    /// predictions.
    Derived,
    /// A model's claim.
    Hypothesis,
}

impl Provenance {
    pub fn label(self) -> &'static str {
        match self {
            Provenance::Observed => "Observed",
            Provenance::Authoritative => "Authoritative",
            Provenance::Derived => "Derived",
            Provenance::Hypothesis => "Hypothesis",
        }
    }

    /// The class of shared context (P4-033).
    pub fn of_fact(class: ide_ai::context::FactClass) -> Self {
        use ide_ai::context::FactClass;
        match class {
            FactClass::Observed => Provenance::Observed,
            FactClass::Authoritative => Provenance::Authoritative,
            FactClass::Derived => Provenance::Derived,
        }
    }

    /// The kind of an agent evidence record (ADR 0076): predictions are
    /// derived.
    pub fn of_evidence(kind: &EvidenceKind) -> Self {
        match kind {
            EvidenceKind::Observed(_) => Provenance::Observed,
            EvidenceKind::Predicted(_) => Provenance::Derived,
            EvidenceKind::Hypothesis(_) => Provenance::Hypothesis,
        }
    }
}

/// Where a reference opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceTarget {
    Evidence { session: AgentSessionId, id: u64 },
    TestRun(u64),
    Profile(u64),
    Change(PathBuf),
    Architecture,
    Inspections,
    Refactoring,
}

/// One reference in an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnswerReference {
    /// As written, without the backticks.
    pub text: String,
    /// What it is, in words ("test run 3", "evidence 2 of agent session 1").
    pub label: String,
    pub target: ReferenceTarget,
    pub provenance: Provenance,
    /// A hypothesis none of whose citations resolves (always false for
    /// the other kinds).
    pub uncited: bool,
}

impl Ide {
    /// The agent sessions of conversation `id`'s runs (in this workspace),
    /// oldest first.
    pub fn conversation_agent_sessions(&self, id: &ConversationId) -> Vec<AgentSessionId> {
        let workspace = self.conversation_workspace();
        let runs: Vec<u64> = self
            .ai()
            .agent_runs()
            .filter(|(_, s)| s.workspace == workspace && s.conversation.as_ref() == Some(id))
            .map(|(_, s)| s.agent.tools.run())
            .collect();
        let mut sessions: Vec<AgentSessionId> = self
            .agent_sessions()
            .into_iter()
            .filter(|s| runs.contains(&s.charter.run()))
            .map(|s| s.id)
            .collect();
        sessions.sort_by_key(|s| s.0);
        sessions
    }

    /// The references to Sorite results in `text` that resolve here;
    /// evidence only among `sessions` (the conversation's own).
    pub fn ai_answer_references(
        &self,
        text: &str,
        sessions: &[AgentSessionId],
    ) -> Vec<AnswerReference> {
        let mut out: Vec<AnswerReference> = Vec::new();
        for token in crate::ai_links::backticked(text) {
            if out.len() >= MAX_REFERENCES {
                break;
            }
            if out.iter().any(|r| r.text == token) {
                continue;
            }
            if let Some(r) = self.reference(token, sessions) {
                out.push(r);
            }
        }
        out
    }

    /// The provenance of `record` of `session`, and whether it is an
    /// uncited hypothesis: no citation names a record that exists.
    pub fn evidence_provenance(
        &self,
        session: AgentSessionId,
        record: &EvidenceRecord,
    ) -> (Provenance, bool) {
        let provenance = Provenance::of_evidence(&record.kind);
        let uncited = match &record.kind {
            EvidenceKind::Hypothesis(h) => {
                let (records, _) = self.agent_evidence(session);
                !h.cites
                    .iter()
                    .any(|c| *c != record.id && records.iter().any(|r| r.id == *c))
            }
            _ => false,
        };
        (provenance, uncited)
    }

    fn reference(&self, token: &str, sessions: &[AgentSessionId]) -> Option<AnswerReference> {
        let (kind, value) = token.split_once(':')?;
        let number = || -> Option<u64> {
            (!value.is_empty() && value.len() <= 12 && value.bytes().all(|b| b.is_ascii_digit()))
                .then(|| value.parse().ok())
                .flatten()
        };
        let plain = |label: String, target, provenance| AnswerReference {
            text: token.to_owned(),
            label,
            target,
            provenance,
            uncited: false,
        };
        match kind {
            "evidence" => {
                let id = number()?;
                // Exactly one of the conversation's sessions: never a guess.
                let mut found = sessions.iter().filter_map(|s| {
                    let (records, _) = self.agent_evidence(*s);
                    records.into_iter().find(|r| r.id.0 == id).map(|r| (*s, r))
                });
                let (session, record) = found.next()?;
                if found.next().is_some() {
                    return None;
                }
                let (provenance, uncited) = self.evidence_provenance(session, &record);
                Some(AnswerReference {
                    text: token.to_owned(),
                    label: format!("evidence {id} of agent session {}", session.0),
                    target: ReferenceTarget::Evidence { session, id },
                    provenance,
                    uncited,
                })
            }
            "test-run" => {
                let id = number()?;
                self.test_run(crate::test_explorer::TestRunId(id))?;
                Some(plain(
                    format!("test run {id}"),
                    ReferenceTarget::TestRun(id),
                    Provenance::Observed,
                ))
            }
            "profile" => {
                let id = number()?;
                self.performance_profiles()
                    .iter()
                    .find(|p| p.id == crate::profiling::ProfileId(id))?;
                Some(plain(
                    format!("profile {id}"),
                    ReferenceTarget::Profile(id),
                    Provenance::Observed,
                ))
            }
            "change" => {
                let path = self.change_reference(value)?;
                Some(plain(
                    format!("change to {value}"),
                    ReferenceTarget::Change(path),
                    Provenance::Observed,
                ))
            }
            "view" => match value {
                "architecture" if self.architecture_offered() => Some(plain(
                    "the architecture view".into(),
                    ReferenceTarget::Architecture,
                    Provenance::Derived,
                )),
                "inspections" => Some(plain(
                    "the Inspections tab".into(),
                    ReferenceTarget::Inspections,
                    Provenance::Derived,
                )),
                "refactoring" if self.refactoring().is_some() => Some(plain(
                    "the refactoring preview".into(),
                    ReferenceTarget::Refactoring,
                    Provenance::Derived,
                )),
                _ => None,
            },
            _ => None,
        }
    }

    /// A changed file named relative to an open root (after its label when
    /// several are open), that the outbound path policy would share.
    fn change_reference(&self, value: &str) -> Option<PathBuf> {
        if value.is_empty() || value.len() > 400 || ide_ai::edit::check_relative(value).is_err() {
            return None;
        }
        let roots = self.roots();
        let (root, inner) = match value.split_once('/') {
            Some((label, rest)) if roots.len() > 1 => match self.root_by_label(label) {
                Some(r) => (r.root().to_path_buf(), rest),
                None => (roots.first()?.root().to_path_buf(), value),
            },
            _ => (roots.first()?.root().to_path_buf(), value),
        };
        let files = crate::workspace_fs::WorkspaceFs::open(&root).ok()?;
        let rel = files.relative(std::path::Path::new(inner)).ok()?;
        let full = files.join(&rel);
        self.share_path(&full).ok()?;
        self.vcs_path_status(&full)?;
        Some(full)
    }
}

#[cfg(test)]
mod tests {
    use super::is_reference;
    use crate::ai_links::symbol_name;

    #[test]
    fn references_are_never_symbol_names() {
        for r in [
            "evidence:3",
            "view:architecture",
            "change:src/a.rs",
            "test-run:x",
        ] {
            assert!(is_reference(r), "{r}");
            assert_eq!(symbol_name(r), None, "{r}");
        }
        for name in ["Config::load", "evidence", "view::architecture", "load"] {
            assert!(!is_reference(name), "{name}");
        }
        assert_eq!(symbol_name("Config::load"), Some("load"));
    }
}
