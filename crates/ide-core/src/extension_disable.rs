//! The disable contract (EM-008, ADR 0072): a disable plan before
//! anything changes, then one ordered apply.
//!
//! Apply order: refuse activation and new work (the registry disables the
//! record, which ends its generation), cancel the work it owns (task runs
//! of its providers, debug sessions of its languages, a refactoring
//! preview its language server proposed), unregister everything it
//! registered (languages, providers, servers no other language uses,
//! analysers, decorations, commands, views), stop discovering its
//! toolchain ecosystems, drop its artifact inspectors and listing
//! providers, and mark the invalidations. Settings and grants are kept.
//!
//! Results of cancelled work are dropped in the core: a task run cancelled
//! for a disable keeps nothing it reports later, an artifact inspection
//! that finishes for a disabled module is discarded, and discovery,
//! analysers and language servers already carry generations. The record
//! is shown *stopping* until the work it owned has ended, and *disable
//! failed* if that takes longer than [`TEARDOWN_BOUND`]; meanwhile it
//! cannot be enabled. Nothing waits on the owner thread: the check runs
//! once per turn while a teardown is recorded, and work that ends wakes
//! the loop.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_extensions::Teardown;

use super::Ide;
use crate::invalidations::Invalidation;

/// How long owned work may take to end after a disable before it is
/// reported as *disable failed* (task runs are killed after their grace
/// period well within it).
pub const TEARDOWN_BOUND: Duration = Duration::from_secs(10);

/// A kind of work an extension owns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationKind {
    /// A task, test or analysis run of one of its providers.
    Task,
    /// A debug session of one of its languages.
    Debug,
    /// A refactoring preview its language server proposed (closed, never
    /// applied, on disable).
    Refactoring,
    /// A version control operation of a provider it binds (EM-009).
    Vcs,
    /// A request to a model provider it binds (P4-035).
    AiRequest,
    /// An operation on a service it declares (DS-002).
    Service,
    /// A call of its own code (EM-017).
    Code,
}

impl OperationKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Task => "run",
            Self::Debug => "debug session",
            Self::Refactoring => "refactoring preview",
            Self::Vcs => "version control operation",
            Self::AiRequest => "AI request",
            Self::Service => "service operation",
            Self::Code => "call of its code",
        }
    }
}

/// One piece of work a disable stops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedOperation {
    pub kind: OperationKind,
    /// The run or session id (0 for the refactoring preview).
    pub id: u64,
    pub title: String,
    /// The extension that owns it (the one disabled or a dependent).
    pub extension: String,
}

/// What disabling an extension would do, shown before anything changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisablePlan {
    pub extension: String,
    /// Enabled extensions that require it, directly or not.
    pub dependents: Vec<String>,
    /// Work it or its dependents own that would be stopped.
    pub operations: Vec<OwnedOperation>,
    /// Open documents with unsaved changes in its languages: they stay
    /// open and switch to plain text or a supporting-file language.
    pub unsaved: Vec<PathBuf>,
}

impl DisablePlan {
    /// Disabling needs the person's answer: dependents or running work.
    pub fn needs_confirmation(&self) -> bool {
        !self.dependents.is_empty() || !self.operations.is_empty()
    }
}

/// The person's answer to a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DisableChoice {
    /// Disable the dependents too (otherwise disabling is refused while
    /// there are any).
    pub disable_dependents: bool,
    /// Stop the owned work (otherwise disabling is refused while there is
    /// any).
    pub stop_operations: bool,
}

/// What a disable did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisableOutcome {
    /// Already disabled; nothing changed.
    Unchanged,
    /// Disabled, and nothing it owned is still running.
    Disabled,
    /// Disabled; this owned work is still ending.
    Stopping(String),
}

/// Why a disable did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisableError {
    /// The plan needs an answer the choice did not give.
    NeedsConfirmation(Box<DisablePlan>),
    Refused(String),
}

impl std::fmt::Display for DisableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NeedsConfirmation(plan) => write!(
                f,
                "disabling {} needs confirmation ({} dependents, {} running operations)",
                plan.extension,
                plan.dependents.len(),
                plan.operations.len()
            ),
            Self::Refused(reason) => f.write_str(reason),
        }
    }
}

impl Ide {
    /// What disabling `id` would stop and leave, before anything changes.
    pub fn extension_disable_plan(&self, id: &str) -> Result<DisablePlan, String> {
        if self.extensions.get(id).is_none() {
            return Err(format!("extension `{id}` is not installed"));
        }
        let dependents = self.extensions.dependents_of(id);
        let mut operations = Vec::new();
        let mut owners = vec![id.to_owned()];
        owners.extend(dependents.iter().cloned());
        for owner in &owners {
            operations.extend(self.owned_operations(owner));
        }
        let unsaved = self
            .documents
            .values()
            .filter(|d| d.is_dirty() && self.language_owner(&d.language).as_deref() == Some(id))
            .map(|d| d.path.clone())
            .collect();
        Ok(DisablePlan {
            extension: id.to_owned(),
            dependents,
            operations,
            unsaved,
        })
    }

    /// Disable `id` as the person answered its plan (EM-008).
    pub fn disable_extension(
        &mut self,
        id: &str,
        choice: DisableChoice,
    ) -> Result<DisableOutcome, DisableError> {
        let plan = self
            .extension_disable_plan(id)
            .map_err(DisableError::Refused)?;
        if (!plan.dependents.is_empty() && !choice.disable_dependents)
            || (!plan.operations.is_empty() && !choice.stop_operations)
        {
            return Err(DisableError::NeedsConfirmation(Box::new(plan)));
        }
        self.apply_disable(&plan, choice.disable_dependents, true)
            .map_err(DisableError::Refused)
    }

    /// The ordered apply. `with_dependents`: disable them too; otherwise
    /// they lose their requirement (Failed) and their work stops as well.
    /// `record`: keep it as the person's preference (EM-012); a workspace
    /// switch applies its preferences without recording one.
    pub(crate) fn apply_disable(
        &mut self,
        plan: &DisablePlan,
        with_dependents: bool,
        record: bool,
    ) -> Result<DisableOutcome, String> {
        let id = plan.extension.as_str();
        let retry = self
            .extensions
            .get(id)
            .and_then(|r| r.teardown.as_ref())
            .is_some_and(|t| t.failed);
        // What each affected extension owns, read before it unregisters.
        let mut affected = vec![id.to_owned()];
        affected.extend(plan.dependents.iter().cloned());
        let owned: Vec<(String, BTreeSet<String>, BTreeSet<String>)> = affected
            .iter()
            .map(|e| (e.clone(), self.owned_providers(e), self.owned_servers(e)))
            .collect();
        // 1. Refuse activation and new work: disabling ends the generation.
        let mut targets = vec![id.to_owned()];
        if with_dependents {
            targets.extend(plan.dependents.iter().cloned());
        }
        let mut changed = false;
        for target in targets.iter().rev() {
            changed |= self.extensions.set_enabled(target, false)?;
            if record {
                self.record_enablement(target, false);
            }
        }
        if !changed && !retry {
            return Ok(DisableOutcome::Unchanged);
        }
        // 2. Cancel and terminate owned work; its later results are dropped.
        for (extension, providers, servers) in &owned {
            self.tasks_cancel_owned(extension, providers);
            let sessions: Vec<u64> = self
                .debug
                .sessions
                .iter()
                .filter(|a| a.owner.as_deref() == Some(extension) && a.session.state().is_live())
                .map(|a| a.id)
                .collect();
            for session in sessions {
                self.debug_stop_session(session);
            }
            if self.refactoring_from(servers) {
                self.close_refactoring();
            }
        }
        self.end_outdated_modules();
        // 3. Unregister, stop unused servers, release, invalidate.
        self.persist_settings();
        self.extensions_changed();
        // 4. Reported Disabled only once its owned work has ended.
        let mut stopping = Vec::new();
        for extension in &affected {
            let live = self.owned_live(extension);
            if live.is_empty() {
                self.extensions.set_teardown(extension, None);
            } else {
                stopping.push(format!("{extension}: {live}"));
                self.extensions.set_teardown(
                    extension,
                    Some(Teardown {
                        reason: live,
                        failed: false,
                        started: Instant::now(),
                    }),
                );
            }
        }
        self.mark(Invalidation::Extensions);
        Ok(if stopping.is_empty() {
            DisableOutcome::Disabled
        } else {
            DisableOutcome::Stopping(stopping.join("; "))
        })
    }

    /// Once per turn while a teardown is recorded: clear it when the work
    /// has ended, fail it past [`TEARDOWN_BOUND`]. Nothing to do otherwise.
    pub(crate) fn extensions_teardown_tick(&mut self, now: Instant) {
        let pending: Vec<(String, Teardown)> = self
            .extensions
            .records()
            .iter()
            .filter_map(|r| {
                r.teardown
                    .as_ref()
                    .filter(|t| !t.failed)
                    .map(|t| (r.id.clone(), t.clone()))
            })
            .collect();
        for (id, teardown) in pending {
            let live = self.owned_live(&id);
            if live.is_empty() {
                self.extensions.set_teardown(&id, None);
            } else if now.duration_since(teardown.started) > TEARDOWN_BOUND {
                log::warn!("{id}: disable failed, still running: {live}");
                self.extensions.set_teardown(
                    &id,
                    Some(Teardown {
                        reason: format!(
                            "still running after {}s: {live}",
                            TEARDOWN_BOUND.as_secs()
                        ),
                        failed: true,
                        started: teardown.started,
                    }),
                );
            } else {
                continue;
            }
            self.mark(Invalidation::Extensions);
        }
    }

    /// Provider ids the extension registered (its languages' and its
    /// capability bindings).
    fn owned_providers(&self, extension: &str) -> BTreeSet<String> {
        self.extensions
            .active_contributions()
            .capabilities
            .into_iter()
            .filter(|b| b.extension_id == extension)
            .map(|b| b.item.provider)
            .collect()
    }

    /// Language server ids its languages use.
    fn owned_servers(&self, extension: &str) -> BTreeSet<String> {
        self.languages
            .iter()
            .filter(|l| matches!(&l.source, ide_languages::DefinitionSource::Extension(e) if e == extension))
            .filter_map(|l| l.server.as_ref().map(|s| s.id.clone()))
            .collect()
    }

    fn refactoring_from(&self, servers: &BTreeSet<String>) -> bool {
        self.refactoring().is_some_and(|r| {
            matches!(&r.proposal.source, crate::transaction::ProposalSource::LanguageServer(s) if servers.contains(s))
        })
    }

    pub(crate) fn owned_operations(&self, extension: &str) -> Vec<OwnedOperation> {
        let providers = self.owned_providers(extension);
        let mut out: Vec<OwnedOperation> = self
            .task_runs()
            .into_iter()
            .filter(|r| {
                r.state.is_active()
                    && matches!(&r.provenance, crate::tasks::Provenance::Provider(p) if providers.contains(p.as_str()))
            })
            .map(|r| OwnedOperation {
                kind: OperationKind::Task,
                id: r.id.0,
                title: r.label,
                extension: extension.to_owned(),
            })
            .collect();
        out.extend(self.debug_sessions().into_iter().filter_map(|s| {
            let owned = self
                .debug
                .sessions
                .iter()
                .any(|a| a.id == s.id && a.owner.as_deref() == Some(extension));
            (owned && s.state.is_live()).then(|| OwnedOperation {
                kind: OperationKind::Debug,
                id: s.id,
                title: s.label,
                extension: extension.to_owned(),
            })
        }));
        out.extend(
            self.vcs_owned_operations(extension)
                .into_iter()
                .map(|(id, title)| OwnedOperation {
                    kind: OperationKind::Vcs,
                    id,
                    title,
                    extension: extension.to_owned(),
                }),
        );
        out.extend(
            self.services_owned_operations(extension)
                .into_iter()
                .map(|(id, title)| OwnedOperation {
                    kind: OperationKind::Service,
                    id,
                    title,
                    extension: extension.to_owned(),
                }),
        );
        out.extend(
            self.module_calls(extension)
                .into_iter()
                .map(|(id, title)| OwnedOperation {
                    kind: OperationKind::Code,
                    id,
                    title,
                    extension: extension.to_owned(),
                }),
        );
        if let Some(service) = self.ai.as_deref().and_then(|ai| ai.service()) {
            for kind in self.ai_kinds_of(extension) {
                out.extend(
                    service
                        .requests_of(&crate::ai_providers::kind_id(kind))
                        .into_iter()
                        .map(|(id, route)| OwnedOperation {
                            kind: OperationKind::AiRequest,
                            id: id.as_u64(),
                            title: route.to_string(),
                            extension: extension.to_owned(),
                        }),
                );
            }
        }
        if self.refactoring_from(&self.owned_servers(extension)) {
            out.push(OwnedOperation {
                kind: OperationKind::Refactoring,
                id: 0,
                title: self
                    .refactoring()
                    .map(|r| r.proposal.title.clone())
                    .unwrap_or_default(),
                extension: extension.to_owned(),
            });
        }
        out
    }

    /// What `extension`'s disable cancelled that is still ending, as text;
    /// empty when nothing is.
    fn owned_live(&self, extension: &str) -> String {
        let runs = self.tasks_owned_live(extension);
        let sessions = self
            .debug
            .sessions
            .iter()
            .filter(|a| a.owner.as_deref() == Some(extension) && a.session.state().is_live())
            .count();
        let vcs = self.vcs_owned_operations(extension).len();
        let mut parts = Vec::new();
        if vcs > 0 {
            parts.push(format!(
                "{vcs} version control operation{}",
                if vcs == 1 { "" } else { "s" }
            ));
        }
        let services = self.services_owned_operations(extension).len();
        if services > 0 {
            parts.push(format!(
                "{services} service operation{}",
                if services == 1 { "" } else { "s" }
            ));
        }
        let reads = self.services_owned_reads(extension);
        if reads > 0 {
            parts.push(format!(
                "{reads} service read{}",
                if reads == 1 { "" } else { "s" }
            ));
        }
        if runs > 0 {
            parts.push(format!("{runs} run{}", if runs == 1 { "" } else { "s" }));
        }
        if sessions > 0 {
            parts.push(format!(
                "{sessions} debug session{}",
                if sessions == 1 { "" } else { "s" }
            ));
        }
        if self.module_live(extension) {
            parts.push("its code".to_owned());
        }
        parts.join(", ")
    }
}
