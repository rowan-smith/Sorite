//! Permission grants for sending workspace content to an AI provider.
//!
//! Everything is denied unless the user granted it. A grant is bound to a
//! workspace and its permission epoch, a provider, model and endpoint, one
//! operation, a path scope and an expiry. Grants are created only by the
//! host in response to the user; there is no way to build one from model
//! output or a request, and they are never read from a workspace.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::registry::Route;

/// The workspace a request belongs to and the permission epoch at the time.
/// Any trust or permission change bumps the epoch, invalidating grants.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkspaceScope {
    /// The primary root.
    pub root: PathBuf,
    pub epoch: u64,
    /// Every open root with its label, in order, when several are open
    /// (empty with one). Shared paths are then named `label/relative`
    /// after the deepest root that holds them, so a plan can name a file
    /// in any root; each root's own decisions still apply to its files.
    pub roots: Vec<(String, PathBuf)>,
}

impl WorkspaceScope {
    /// A scope with one root.
    pub fn single(root: PathBuf, epoch: u64) -> Self {
        Self {
            root,
            epoch,
            roots: Vec::new(),
        }
    }
}

/// What a grant allows. Execution and writes exist so they can be refused
/// explicitly; nothing in this phase grants them. Sharing debugger state
/// needs a grant of its own, separate from sharing code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Operation {
    /// Send text the user selected and previewed.
    ShareSelection,
    /// Future automatic completion, only with a scoped opt-in.
    AutomaticCompletion,
    ShareDebuggerState,
    /// An agent run the user started and whose plan they approved: it may
    /// send what its read tools return. Bound to the run and revoked when
    /// it ends.
    AgentRun,
    ExecuteTool,
    WriteFiles,
}

impl Operation {
    pub fn label(self) -> &'static str {
        match self {
            Operation::ShareSelection => "share the selection",
            Operation::AutomaticCompletion => "automatic completion",
            Operation::ShareDebuggerState => "share debugger state",
            Operation::AgentRun => "run an agent",
            Operation::ExecuteTool => "run tools",
            Operation::WriteFiles => "change files",
        }
    }
}

/// Files a grant covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathScope {
    Files(Vec<PathBuf>),
    Under(PathBuf),
}

impl PathScope {
    pub fn covers(&self, path: &Path) -> bool {
        match self {
            PathScope::Files(files) => files.iter().any(|f| f == path),
            PathScope::Under(root) => path.starts_with(root),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct GrantId(u64);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    pub id: GrantId,
    pub scope: WorkspaceScope,
    pub route: Route,
    pub endpoint: String,
    pub operation: Operation,
    pub paths: PathScope,
    pub expires_at: Instant,
    /// Used once, then removed (per-request approval).
    pub single_use: bool,
}

/// What a dispatch needs permission for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need<'a> {
    pub scope: &'a WorkspaceScope,
    pub route: &'a Route,
    pub endpoint: &'a str,
    pub operation: Operation,
    pub paths: &'a [PathBuf],
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Denied {
    #[error("not allowed to {0} with this provider and model")]
    NoGrant(&'static str),
    #[error("{0} is not available yet")]
    NotGrantable(&'static str),
}

#[derive(Debug, Default)]
pub struct Grants {
    grants: Vec<Grant>,
    next: u64,
}

impl Grants {
    /// Record a user decision. Execution and write grants are refused
    /// until the features that need them exist.
    #[allow(clippy::too_many_arguments)]
    pub fn grant(
        &mut self,
        scope: WorkspaceScope,
        route: Route,
        endpoint: &str,
        operation: Operation,
        paths: PathScope,
        expires_at: Instant,
        single_use: bool,
    ) -> Result<GrantId, Denied> {
        if matches!(operation, Operation::ExecuteTool | Operation::WriteFiles) {
            return Err(Denied::NotGrantable(operation.label()));
        }
        self.next += 1;
        let id = GrantId(self.next);
        self.grants.push(Grant {
            id,
            scope,
            route,
            endpoint: endpoint.to_owned(),
            operation,
            paths,
            expires_at,
            single_use,
        });
        Ok(id)
    }

    /// Find a live grant for `need`, consuming it if single-use.
    pub fn take(&mut self, need: &Need<'_>, now: Instant) -> Result<GrantId, Denied> {
        self.grants.retain(|g| g.expires_at > now);
        let index = self
            .grants
            .iter()
            .position(|g| {
                g.scope == *need.scope
                    && g.route == *need.route
                    && g.endpoint == need.endpoint
                    && g.operation == need.operation
                    && need.paths.iter().all(|p| g.paths.covers(p))
            })
            .ok_or(Denied::NoGrant(need.operation.label()))?;
        let id = self.grants[index].id;
        if self.grants[index].single_use {
            self.grants.remove(index);
        }
        Ok(id)
    }

    /// Whether a live grant for `operation` exists, without consuming it.
    pub fn has(
        &self,
        scope: &WorkspaceScope,
        route: &Route,
        endpoint: &str,
        operation: Operation,
        now: Instant,
    ) -> bool {
        self.grants.iter().any(|g| {
            g.expires_at > now
                && g.scope == *scope
                && g.route == *route
                && g.endpoint == endpoint
                && g.operation == operation
        })
    }

    /// Drop grants for other workspaces or older epochs.
    pub fn retain_scope(&mut self, current: Option<&WorkspaceScope>) {
        self.grants.retain(|g| Some(&g.scope) == current);
    }

    /// Withdraw one grant.
    pub fn revoke(&mut self, id: GrantId) {
        self.grants.retain(|g| g.id != id);
    }

    /// Whether grant `id` is still live.
    pub fn is_live(&self, id: GrantId, now: Instant) -> bool {
        self.grants.iter().any(|g| g.id == id && g.expires_at > now)
    }

    pub fn revoke_all(&mut self) {
        self.grants.clear();
    }

    /// Withdraw every grant for one operation (for example the inline
    /// suggestion opt-in).
    pub fn revoke_operation(&mut self, operation: Operation) {
        self.grants.retain(|g| g.operation != operation);
    }

    /// Withdraw every grant for a route `gone` accepts (its provider was
    /// turned off).
    pub fn revoke_routes(&mut self, gone: impl Fn(&Route) -> bool) {
        self.grants.retain(|g| !gone(&g.route));
    }

    pub fn len(&self) -> usize {
        self.grants.len()
    }

    pub fn is_empty(&self) -> bool {
        self.grants.is_empty()
    }
}
