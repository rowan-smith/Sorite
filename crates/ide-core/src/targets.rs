//! Execution targets and their connection state (ADR 0057 direction,
//! PF-006A).
//!
//! Every root folder belongs to an [`ExecutionTarget`]. Today every root is
//! [`ExecutionTarget::Local`], which is always connected. Another target
//! can only be attached by the core's own code (the test target in
//! [`crate::testing`], later P4-039's transports); nothing read from a
//! workspace file selects or adds one.
//!
//! While a target is disconnected its workspace entry points (open,
//! reload, save, list, file operations, search, task runs, terminals)
//! refuse with [`ContractError::Disconnected`]. Background work for it that
//! was in flight reports [`ContractError::Interrupted`] and is not
//! replayed. On reconnection the target's epoch advances and every
//! subsystem resynchronises once ([`crate::subsystem::Subsystem::resync`]);
//! the frontend sees one coalesced `Resync { target }`.
//!
//! Editing never consults a target: typing, undo and redo of an open
//! document work whatever its target's state, and unsaved text is never
//! discarded by disconnection, reconnection or resynchronisation.

// Only the test target attaches, disconnects and reconnects today; P4-039's
// transports will be the product callers.
#![cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]

use std::collections::HashSet;
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub use ide_contracts::wire::{ContractError, ExecutionTarget};

use crate::Ide;
use crate::background::{JobId, Outcome};
use crate::invalidations::Invalidation;
use crate::workspace::RootId;

/// The connection state of a target, as a frontend shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetState {
    Connected,
    Disconnected,
    /// Reconnected; the `Resync { target }` has not yet been taken by the
    /// frontend.
    Resynchronising,
}

/// A target, its state and its epoch (advanced on every reconnection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TargetStatus {
    pub target: ExecutionTarget,
    pub state: TargetState,
    pub epoch: u64,
}

impl TargetStatus {
    pub fn connected(&self) -> bool {
        self.state != TargetState::Disconnected
    }
}

/// The kind of a reply from a target, so a fault can be aimed at one
/// operation rather than whichever reply happens to come next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    Open,
    Reload,
    Save,
    List,
    FileOperation,
    Other,
}

impl ReplyKind {
    fn of(outcome: &Outcome) -> Self {
        match outcome {
            Outcome::Opened(_) => ReplyKind::Open,
            Outcome::Reloaded(_) => ReplyKind::Reload,
            Outcome::Saved(_) => ReplyKind::Save,
            Outcome::Listed(_) => ReplyKind::List,
            Outcome::FileOpDone(_) => ReplyKind::FileOperation,
            _ => ReplyKind::Other,
        }
    }
}

/// What a non-local target's transport does to a reply. Only the test
/// target implements it today.
pub(crate) trait Link: Send + Sync {
    /// Delay before a reply is delivered.
    fn latency(&self) -> Duration;
    /// The reply of kind `kind` delivered now is lost, or fails with an
    /// error.
    fn fault(&self, kind: ReplyKind) -> Option<ContractError>;
}

struct Entry {
    target: ExecutionTarget,
    state: TargetState,
    epoch: u64,
    /// Its folders. The guard makes every process started for one go to
    /// this target, also from code that never asks (P4-039).
    roots: Vec<(RootId, ide_process::PlacedFolder)>,
    link: Arc<dyn Link>,
}

/// Per-target state of a session.
#[derive(Default)]
pub(crate) struct Targets {
    entries: Vec<Entry>,
    /// Jobs in flight when their target disconnected.
    interrupted: HashSet<JobId>,
    /// Replies held back by a target's latency.
    held: Vec<(Instant, JobId, Outcome)>,
}

impl fmt::Debug for Targets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Targets")
            .field("attached", &self.entries.len())
            .field("held", &self.held.len())
            .finish()
    }
}

/// What happens to one background reply.
pub(crate) enum Delivery {
    Apply(Box<Outcome>),
    Hold,
    Fail(ContractError),
}

impl Targets {
    fn entry(&self, target: &ExecutionTarget) -> Option<&Entry> {
        self.entries.iter().find(|e| &e.target == target)
    }

    fn entry_mut(&mut self, target: &ExecutionTarget) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| &e.target == target)
    }

    pub(crate) fn target_of_root(&self, root: RootId) -> ExecutionTarget {
        self.entries
            .iter()
            .find(|e| e.roots.iter().any(|(r, _)| *r == root))
            .map_or(ExecutionTarget::Local, |e| e.target.clone())
    }

    pub(crate) fn status(&self, target: &ExecutionTarget) -> Option<TargetStatus> {
        if *target == ExecutionTarget::Local {
            return Some(TargetStatus {
                target: ExecutionTarget::Local,
                state: TargetState::Connected,
                epoch: 0,
            });
        }
        self.entry(target).map(|e| TargetStatus {
            target: e.target.clone(),
            state: e.state,
            epoch: e.epoch,
        })
    }

    /// `root` was closed or moves to another target.
    pub(crate) fn detach(&mut self, root: RootId) {
        for entry in &mut self.entries {
            entry.roots.retain(|(r, _)| *r != root);
        }
    }

    pub(crate) fn has_remote(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Decide what happens to the reply of `job` for `target` (`now` is
    /// when it arrived, or `None` when a held reply is released).
    pub(crate) fn deliver(
        &mut self,
        job: JobId,
        target: &ExecutionTarget,
        outcome: Outcome,
        arrived: Option<Instant>,
    ) -> Delivery {
        if self.interrupted.remove(&job) {
            return Delivery::Fail(ContractError::Interrupted);
        }
        let Some(entry) = self.entry(target) else {
            return Delivery::Apply(Box::new(outcome));
        };
        if entry.state == TargetState::Disconnected {
            return Delivery::Fail(ContractError::Interrupted);
        }
        if let Some(arrived) = arrived {
            let latency = entry.link.latency();
            if !latency.is_zero() {
                self.held.push((arrived + latency, job, outcome));
                return Delivery::Hold;
            }
        }
        match entry.link.fault(ReplyKind::of(&outcome)) {
            Some(error) => Delivery::Fail(error),
            None => Delivery::Apply(Box::new(outcome)),
        }
    }

    /// Held replies now due.
    pub(crate) fn release(&mut self, now: Instant) -> Vec<(JobId, Outcome)> {
        let mut due = Vec::new();
        let mut i = 0;
        while i < self.held.len() {
            if self.held[i].0 <= now {
                let (_, job, outcome) = self.held.swap_remove(i);
                due.push((job, outcome));
            } else {
                i += 1;
            }
        }
        due
    }

    /// The frontend took the coalesced `Resync`: resynchronising targets
    /// are connected again.
    pub(crate) fn resync_delivered(&mut self) {
        for entry in &mut self.entries {
            if entry.state == TargetState::Resynchronising {
                entry.state = TargetState::Connected;
            }
        }
    }
}

impl Ide {
    /// The state of `target`, if the session knows it. `Local` is always
    /// connected.
    pub fn target_status(&self, target: &ExecutionTarget) -> Option<TargetStatus> {
        self.targets.status(target)
    }

    /// Every target the session knows, `Local` first.
    pub fn targets(&self) -> Vec<TargetStatus> {
        let mut all = vec![
            self.targets
                .status(&ExecutionTarget::Local)
                .expect("local is always known"),
        ];
        all.extend(
            self.targets
                .entries
                .iter()
                .filter_map(|e| self.targets.status(&e.target)),
        );
        all
    }

    /// The target of the root folder that owns `path` (`Local` outside
    /// every root).
    pub fn target_of(&self, path: &Path) -> ExecutionTarget {
        match self.owner_root(path) {
            Some(root) => self.targets.target_of_root(root.id()),
            None => ExecutionTarget::Local,
        }
    }

    /// Refuse a workspace service call for `path` while its target is
    /// disconnected. Constant time when no target is attached.
    pub(crate) fn target_ready(&self, path: &Path) -> Result<(), ContractError> {
        if !self.targets.has_remote() {
            return Ok(());
        }
        let target = self.target_of(path);
        match self.targets.status(&target) {
            Some(status) if !status.connected() => Err(ContractError::Disconnected),
            _ => Ok(()),
        }
    }

    /// Attach `root` to `target` through `link` (test target only).
    pub(crate) fn attach_target(
        &mut self,
        root: RootId,
        target: ExecutionTarget,
        link: Arc<dyn Link>,
    ) {
        assert!(
            target != ExecutionTarget::Local,
            "local needs no attachment"
        );
        self.targets.detach(root);
        let Some(folder) = self.root(root).map(|r| r.root().to_path_buf()) else {
            return;
        };
        let placed = ide_process::place_folder(folder, target.clone());
        match self.targets.entry_mut(&target) {
            Some(entry) => {
                entry.roots.push((root, placed));
                entry.link = link;
            }
            None => self.targets.entries.push(Entry {
                target: target.clone(),
                state: TargetState::Connected,
                epoch: 0,
                roots: vec![(root, placed)],
                link,
            }),
        }
        self.mark(Invalidation::Target { target });
    }

    /// The connection to `target` was lost: its in-flight work is
    /// interrupted and its entry points refuse until it is back.
    pub(crate) fn target_disconnected(&mut self, target: &ExecutionTarget) {
        let Some(entry) = self.targets.entry_mut(target) else {
            return;
        };
        if entry.state == TargetState::Disconnected {
            return;
        }
        entry.state = TargetState::Disconnected;
        let pending = self.pending_jobs_for(target);
        self.targets.interrupted.extend(pending);
        // Supervised services of the target: unavailable, never restarted
        // in a loop while it is away (PF-011).
        self.supervised_target_lost(target);
        self.mark(Invalidation::Target {
            target: target.clone(),
        });
    }

    /// The connection to `target` is back: a new epoch, and every
    /// subsystem resynchronises once.
    pub(crate) fn target_reconnected(&mut self, target: &ExecutionTarget) {
        let Some(entry) = self.targets.entry_mut(target) else {
            return;
        };
        if entry.state != TargetState::Disconnected {
            return;
        }
        entry.state = TargetState::Resynchronising;
        entry.epoch += 1;
        self.supervised_target_back(target);
        self.mark(Invalidation::Target {
            target: target.clone(),
        });
        self.subsystems_resync(target);
    }
}
