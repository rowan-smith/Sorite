//! Refactoring plans only from complete answers (contract 3.29, the
//! P4-027 checkpoint correction).
//!
//! A language server that runs is not necessarily a server whose index
//! covers the project: rust-analyzer answers a rename while it is still
//! indexing, from the files it has read so far. The language service
//! manager tracks each server's semantic readiness from the signals its
//! provider declares ([`ide_languages::lsp::Readiness`]); here a
//! refactoring is refused unless the server is ready when it is asked, and
//! its answer is dropped unless the server stayed ready (the same epoch)
//! until it arrived. Nothing waits or retries: the person is told why and
//! asks again.
//!
//! What is checked:
//! - always: rename, move with references, structural replace, allowlisted
//!   refactoring commands and the catalogue operations whose edit depends
//!   on uses across the project ([`ide_languages::refactoring::RefactorOp::project_wide`]);
//! - only while the server says it is busy: a code action chosen from the
//!   light bulb (resolved, then proposed), since the server's own
//!   readiness cannot tell a local quick fix from a project-wide one.

use ide_languages::lsp::semantic::SemanticOp;
use ide_languages::lsp::{Readiness, ServiceKey};

use crate::Ide;
use crate::semantics::{ActionScope, Purpose};

/// How a request's answer is checked before it becomes a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Gate {
    /// Not a refactoring plan.
    None,
    /// Refused unless the server is ready (also when readiness cannot be
    /// established).
    Strict,
    /// Refused while the server says it is loading.
    WhileBusy,
}

fn gate(op: SemanticOp, purpose: Purpose) -> Gate {
    match (op, purpose) {
        (SemanticOp::Rename | SemanticOp::WillRenameFiles | SemanticOp::StructuralReplace, _) => {
            Gate::Strict
        }
        (SemanticOp::CodeActionFixAll, _) => Gate::Strict,
        (SemanticOp::CodeActions, Purpose::Actions(ActionScope::Operation(op))) => {
            if op.project_wide() {
                Gate::Strict
            } else {
                Gate::None
            }
        }
        (SemanticOp::CodeActions, Purpose::Actions(ActionScope::Refactor | ActionScope::Move)) => {
            Gate::Strict
        }
        (SemanticOp::CodeActionResolve, Purpose::ResolveApply) => Gate::WhileBusy,
        _ => Gate::None,
    }
}

impl Ide {
    /// Whether the answers of the server at `key` cover its project now,
    /// with the epoch they belong to (`None` when it is not running).
    pub fn semantic_readiness(
        &self,
        key: &ServiceKey,
    ) -> Option<ide_languages::lsp::SemanticReadiness> {
        self.services.semantic_readiness(key)
    }

    /// The semantic readiness of the server of document `id`, if one
    /// serves it and runs.
    pub fn document_readiness(
        &self,
        id: crate::documents::DocumentId,
    ) -> Option<ide_languages::lsp::SemanticReadiness> {
        let key = self.documents.get(&id)?.service.as_ref()?;
        self.services.semantic_readiness(key)
    }

    /// The ready epoch of document `id`'s server; `None` while it has not
    /// read its project, or never says so.
    pub(crate) fn ready_epoch_of(&self, id: crate::documents::DocumentId) -> Option<u64> {
        let now = self.document_readiness(id)?;
        now.state.is_ready().then_some(now.epoch)
    }

    /// What each language server is doing, and which of those configured
    /// for `languages` have not been started. None is started for this.
    pub(crate) fn servers_text(&self, languages: &std::collections::BTreeSet<String>) -> String {
        use crate::analysis_leases::SemanticPhase as Phase;
        use ide_languages::lsp::ServiceState;
        let mut parts = std::collections::BTreeSet::new();
        for language in self.languages().iter() {
            let Some(server) = language.server.as_ref() else {
                continue;
            };
            let mut any = false;
            for s in self.services.statuses() {
                if s.key.server_id != server.id {
                    continue;
                }
                let phase = match s.state {
                    ServiceState::Running => match self.services.semantic_readiness(&s.key) {
                        Some(r) => match r.state {
                            Readiness::Ready => Phase::Ready,
                            Readiness::Loading(_) => Phase::Indexing,
                            Readiness::Unverified(_) => Phase::Unverified,
                        },
                        None => Phase::Starting,
                    },
                    ServiceState::Starting | ServiceState::Crashed { .. } => Phase::Starting,
                    ServiceState::Failed { .. } => Phase::Unavailable,
                    ServiceState::Stopping | ServiceState::Stopped => Phase::Inactive,
                };
                any = true;
                parts.insert(format!("{} {}", server.id, phase.label()));
            }
            if !any
                && languages.contains(&language.id.to_string())
                && self.profile.languages.allows(&server.id)
            {
                parts.insert(format!("{} {}", server.id, Phase::Inactive.label()));
            }
        }
        parts.into_iter().collect::<Vec<_>>().join("; ")
    }

    /// The ready epoch of the server at `key`, or why `what` cannot be
    /// planned with it now.
    pub(crate) fn refactoring_ready(&self, key: &ServiceKey, what: &str) -> Result<u64, String> {
        match self.services.semantic_readiness(key) {
            None => Err(format!("Cannot {what}: {} is not running", key.server_id)),
            Some(r) => match r.state {
                Readiness::Ready => Ok(r.epoch),
                Readiness::Loading(doing) => Err(format!(
                    "Cannot {what} yet: {doing}. Its answer could leave out uses it has not read; try again when it has finished"
                )),
                Readiness::Unverified(why) => Err(format!(
                    "Cannot {what}: {why}, so its answer could leave out uses"
                )),
            },
        }
    }

    /// Why an answer asked for in ready epoch `epoch` of `key` is not a
    /// complete plan now: the server restarted, stopped or became busy
    /// since. `None` when it stayed ready.
    pub(crate) fn readiness_lost(&self, key: &ServiceKey, epoch: u64) -> Option<String> {
        match self.services.semantic_readiness(key) {
            None => Some(format!("{} stopped before it answered", key.server_id)),
            Some(r) if r.state.is_ready() && r.epoch == epoch => None,
            Some(r) => Some(match r.state {
                Readiness::Loading(doing) => format!(
                    "{doing} while it computed the answer, so it could be incomplete; try again when it has finished"
                ),
                _ => format!(
                    "{} started loading the project again while it computed the answer, so it could be incomplete",
                    key.server_id
                ),
            }),
        }
    }

    /// The ready epoch of the server at `key` now, if it is ready.
    pub(crate) fn ready_epoch(&self, key: &ServiceKey) -> Option<u64> {
        self.services
            .semantic_readiness(key)
            .filter(|r| r.state.is_ready())
            .map(|r| r.epoch)
    }

    /// Why a list of places may lack some: the server at `key` was loading
    /// its project when it was asked (`asked` is its [`ready_epoch`] then)
    /// or when it answered. `None` for a server that says nothing about
    /// loading: the status bar says so once, not every list.
    ///
    /// [`ready_epoch`]: Self::ready_epoch
    pub(crate) fn loading_note(&self, key: &ServiceKey, asked: Option<u64>) -> Option<String> {
        let server = &key.server_id;
        let now = self.services.semantic_readiness(key)?;
        match now.state {
            Readiness::Unverified(_) => None,
            Readiness::Ready if asked == Some(now.epoch) => None,
            Readiness::Ready => Some(format!(
                "{server} was still loading the project when it was asked: ask again for the complete list"
            )),
            Readiness::Loading(doing) => Some(format!(
                "Some may be missing: {doing}. Ask again when it has finished"
            )),
        }
    }

    /// Which uses the server of `doc` leaves out of its answers about the
    /// project, although it has read all of it (P4E-072).
    pub(crate) fn leaves_out_note(&self, doc: crate::documents::DocumentId) -> Option<String> {
        let doc = self.documents.get(&doc)?;
        self.semantic_provider_of(&doc.service.as_ref()?.server_id)?
            .leaves_out(self.project_context_for(&doc.path)?)
    }

    /// The check a request for `op` with `purpose` needs: the epoch to
    /// compare when its answer arrives, or why it is refused now.
    pub(crate) fn plan_readiness(
        &self,
        key: &ServiceKey,
        op: SemanticOp,
        purpose: Purpose,
    ) -> Result<Option<u64>, String> {
        let what = match purpose {
            Purpose::Actions(ActionScope::Operation(o)) => o.label(),
            _ => op.label(),
        };
        match gate(op, purpose) {
            Gate::None => Ok(None),
            Gate::Strict => self.refactoring_ready(key, what).map(Some),
            Gate::WhileBusy => match self.services.semantic_readiness(key) {
                Some(r) if r.state.is_ready() => Ok(Some(r.epoch)),
                Some(ide_languages::lsp::SemanticReadiness {
                    state: Readiness::Loading(_),
                    ..
                }) => self.refactoring_ready(key, what).map(Some),
                _ => Ok(None),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_languages::refactoring::RefactorOp;

    #[test]
    fn plans_that_depend_on_the_whole_project_are_gated_and_local_ones_are_not() {
        assert_eq!(gate(SemanticOp::Rename, Purpose::Plain), Gate::Strict);
        assert_eq!(
            gate(
                SemanticOp::CodeActions,
                Purpose::Actions(ActionScope::Operation(RefactorOp::SafeDelete))
            ),
            Gate::Strict
        );
        assert_eq!(
            gate(
                SemanticOp::CodeActions,
                Purpose::Actions(ActionScope::Operation(RefactorOp::ExtractVariable))
            ),
            Gate::None
        );
        assert_eq!(
            gate(SemanticOp::CodeActionResolve, Purpose::ResolveApply),
            Gate::WhileBusy
        );
        assert_eq!(gate(SemanticOp::Hover, Purpose::Plain), Gate::None);
        assert_eq!(
            gate(SemanticOp::CodeActions, Purpose::Actions(ActionScope::All)),
            Gate::None
        );
    }
}
