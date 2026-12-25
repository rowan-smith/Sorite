//! The synthetic execution target (PF-006A), for tests of this crate and
//! of frontends (`ide-core` with the `testing` feature). It wraps the local
//! workspace services of one root folder with injected latency, lost or
//! failed replies and forced disconnection. Paths stay this machine's
//! paths: the wrapped services are local. A frontend that needs another
//! path form uses `ide_contracts::wire::ResourceId` at its own boundary.

use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;

use crate::Ide;
pub use crate::targets::ReplyKind;
use crate::targets::{ContractError, ExecutionTarget, Link};
use crate::workspace::RootId;

#[derive(Default)]
struct Faults {
    latency: Duration,
    /// Next replies to fail, oldest first: the kind they apply to (`None`
    /// for any reply) and the error (`Interrupted` for a lost reply).
    next: std::collections::VecDeque<(Option<ReplyKind>, ContractError)>,
}

#[derive(Default)]
struct TestLink(Mutex<Faults>);

impl TestLink {
    fn lock(&self) -> std::sync::MutexGuard<'_, Faults> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Link for TestLink {
    fn latency(&self) -> Duration {
        self.lock().latency
    }

    fn fault(&self, kind: ReplyKind) -> Option<ContractError> {
        let mut faults = self.lock();
        let at = faults
            .next
            .iter()
            .position(|(k, _)| k.is_none_or(|k| k == kind))?;
        faults.next.remove(at).map(|(_, e)| e)
    }
}

/// A handle on one synthetic target.
#[derive(Clone)]
pub struct TestTarget {
    target: ExecutionTarget,
    link: Arc<TestLink>,
}

impl std::fmt::Debug for TestTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestTarget")
            .field("target", &self.target)
            .finish_non_exhaustive()
    }
}

impl TestTarget {
    /// Serve `root` through a synthetic target named `name`.
    pub fn attach(ide: &mut Ide, root: RootId, name: &str) -> Self {
        let this = Self::attach_without_transport(ide, root, name);
        // Its processes run here, keyed by the target, as they would run
        // on it.
        ide_process::emulate_target_locally(this.target.clone());
        this
    }

    /// The same, but no process can start on it: the state of a target
    /// whose transport this build does not have. `name` must not be one
    /// that [`TestTarget::attach`] was given.
    pub fn attach_without_transport(ide: &mut Ide, root: RootId, name: &str) -> Self {
        let target = ExecutionTarget::Named {
            id: ide_contracts::wire::TargetId::parse(name).expect("a valid target name"),
        };
        let link = Arc::new(TestLink::default());
        ide.attach_target(root, target.clone(), link.clone());
        TestTarget { target, link }
    }

    pub fn target(&self) -> &ExecutionTarget {
        &self.target
    }

    /// Delay every reply (open, reload, save, list, file operations) by
    /// `latency`. Editing is never delayed.
    pub fn set_latency(&self, latency: Duration) {
        self.link.lock().latency = latency;
    }

    /// Lose the next `n` replies: each reports `Interrupted`.
    pub fn drop_replies(&self, n: usize) {
        self.fail_replies(n, ContractError::Interrupted);
    }

    /// Fail the next `n` replies with `error`.
    pub fn fail_replies(&self, n: usize, error: ContractError) {
        let mut faults = self.link.lock();
        faults.next.extend(std::iter::repeat_n((None, error), n));
    }

    /// Lose the next `n` replies of `kind` only, so a listing or file
    /// watcher follow-up still in flight cannot take the fault.
    pub fn drop_replies_of(&self, kind: ReplyKind, n: usize) {
        self.fail_replies_of(kind, n, ContractError::Interrupted);
    }

    /// Fail the next `n` replies of `kind` only with `error`.
    pub fn fail_replies_of(&self, kind: ReplyKind, n: usize, error: ContractError) {
        let mut faults = self.link.lock();
        faults
            .next
            .extend(std::iter::repeat_n((Some(kind), error), n));
    }

    pub fn disconnect(&self, ide: &mut Ide) {
        ide.target_disconnected(&self.target);
    }

    pub fn reconnect(&self, ide: &mut Ide) {
        ide.target_reconnected(&self.target);
    }
}
