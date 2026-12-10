//! Subsystems inside the core (ADR 0054, PF-006).
//!
//! `Ide` is the composition root. A subsystem (terminals, tasks, version
//! control so far) is a struct that owns its state and exposes typed
//! methods; the root keeps thin `Ide` methods that forward to it. A
//! subsystem never receives `&mut Ide`: it gets a [`Cx`], which borrows only
//! the kernel parts it may use, so it cannot reach another subsystem's
//! fields. Subsystems do not call each other; where one needs another's
//! result the root passes a value.
//!
//! [`Subsystem`] is for lifecycle only, the few things the root must do to
//! every subsystem and must never forget: take background results
//! ([`Subsystem::poll`]), stop work a permission change no longer allows,
//! drop state of folders that left the workspace, and stop workers and
//! child processes at shutdown. Feature operations are never on the trait,
//! and nothing looks a subsystem up by name.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::access::Access;
use crate::exclusions::Exclusions;
use crate::invalidations::{ExecutionTarget, Invalidation, Invalidations};
use crate::trust::Permission;

/// The borrowed kernel parts a subsystem may use.
pub(crate) struct Cx<'a> {
    /// The clock reading of this turn.
    pub(crate) now: Instant,
    /// The access check, over the open folders and the trust table.
    pub(crate) access: Access<'a>,
    invalidations: &'a mut Invalidations,
    /// The shared ignore and exclusion service (version control sets the
    /// repository boundaries it honours).
    pub(crate) exclusions: &'a mut Exclusions,
    /// Wakes the owner thread from a background thread.
    pub(crate) waker: &'a Arc<dyn Fn() + Send + Sync>,
}

impl<'a> Cx<'a> {
    pub(crate) fn new(
        now: Instant,
        access: Access<'a>,
        invalidations: &'a mut Invalidations,
        exclusions: &'a mut Exclusions,
        waker: &'a Arc<dyn Fn() + Send + Sync>,
    ) -> Self {
        Cx {
            now,
            access,
            invalidations,
            exclusions,
            waker,
        }
    }

    /// Record that observable state changed (ADR 0052).
    pub(crate) fn mark(&mut self, value: Invalidation) {
        self.invalidations.mark(value);
    }

    /// The open root folders, in order.
    pub(crate) fn root_paths(&self) -> Vec<PathBuf> {
        self.access
            .roots
            .iter()
            .map(|r| r.root().to_path_buf())
            .collect()
    }

    /// Whether code may still run with `scope` as its folder (the same
    /// decision as [`crate::Ide::authorize_scope`] for workspace
    /// execution).
    pub(crate) fn may_execute(&self, scope: &Path) -> bool {
        self.access
            .scope(Permission::WorkspaceExecution, scope)
            .is_ok()
    }

    /// Whether the root that owns `path` allows workspace execution (the
    /// same decision as [`crate::Ide::authorize_in`]).
    pub(crate) fn may_execute_in(&self, path: &Path) -> bool {
        let request = crate::access::Request::new(crate::access::class_of_permission(
            Permission::WorkspaceExecution,
        ))
        .at(path)
        .needs(Permission::WorkspaceExecution);
        self.access.check(&crate::access::user(), request).is_ok()
    }
}

/// What the composition root does to every subsystem. Default methods do
/// nothing, so a subsystem states only what it holds.
pub(crate) trait Subsystem {
    /// Once per owner-loop turn: take finished background results and
    /// mark invalidations.
    fn poll(&mut self, _cx: &mut Cx<'_>) {}

    /// Trust or sharing changed for some folder: stop work that is no
    /// longer allowed (re-check through `cx.access`).
    fn permission_changed(&mut self, _cx: &mut Cx<'_>) {}

    /// Folders were added, removed or the workspace closed: drop state of
    /// folders that are no longer open (`cx.access.roots`).
    fn roots_changed(&mut self, _cx: &mut Cx<'_>) {}

    /// Stop workers and child processes; the session is ending.
    fn shutdown(&mut self) {}

    /// `target` reconnected with a new epoch: drop what was read from it
    /// before and tell the frontend to pull again. Called once per
    /// subsystem; the set coalesces the marks into one `Resync`.
    #[cfg_attr(not(any(test, feature = "testing")), allow(dead_code))]
    fn resync(&mut self, cx: &mut Cx<'_>, target: &ExecutionTarget) {
        cx.mark(Invalidation::Resync {
            target: target.clone(),
        });
    }
}
