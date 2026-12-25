//! What a service provider implements (ADR 0067). Runtime types: a
//! provider crate depends on this crate only, and the host calls it.
//!
//! Every method runs on a worker of the host, never on the thread that
//! owns the session, and may block. It must return soon after
//! `cx.cancel()` is cancelled; the host stops waiting at the deadline and
//! drops what arrives later. A provider keeps nothing the host needs to
//! stay correct, and it starts no programs itself.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::runtime::CallContext;
use crate::wire::{
    ChildrenPage, ChildrenRequest, ContractError, Detail, MAX_CHANGED_NODES, NodeId, OperationEnd,
    ResourceNode, ServiceChange, ServiceConnectionId, service_line,
};

/// The connection a call is for, built by the host for that call.
#[derive(Debug, Clone)]
pub struct ConnectionContext {
    pub connection: ServiceConnectionId,
    /// One of the kinds the service declares.
    pub connection_kind: String,
    /// The connection's settings, none of them secret.
    pub settings: Arc<BTreeMap<String, String>>,
}

/// What answered, for people.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectionInfo {
    /// Product and version (`Example Engine 4.2`).
    pub summary: String,
}

/// A service.
pub trait ServiceProvider: Send + Sync {
    /// Reach the service and say what answered.
    fn test_connection(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
    ) -> Result<ConnectionInfo, ContractError>;

    /// One page of the resources under a node.
    fn children(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        request: &ChildrenRequest,
    ) -> Result<ChildrenPage, ContractError>;

    /// These resources as they are now, leaving out those that are gone.
    /// Asked with at most [`crate::MAX_CHANGED_NODES`] ids.
    fn nodes(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        ids: &[NodeId],
    ) -> Result<Vec<ResourceNode>, ContractError>;

    fn detail(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        node: &NodeId,
    ) -> Result<Detail, ContractError>;

    /// Carry out a declared action, once. Returns when it has ended.
    fn invoke(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        action: &str,
        nodes: &[NodeId],
        progress: &OperationSink,
    ) -> Result<OperationEnd, ContractError>;

    /// Report changes until cancelled. Runs on a thread of its own, one
    /// per shown connection. Returning `Unsupported` means the person
    /// refreshes by hand.
    fn watch(
        &self,
        cx: &CallContext,
        connection: &ConnectionContext,
        changes: &ChangeSink,
    ) -> Result<(), ContractError>;
}

/// The changes a watch reported and nobody took yet, at most
/// [`MAX_CHANGED_NODES`] ids of each sort before it becomes "everything".
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PendingChanges {
    pub all: bool,
    pub nodes: std::collections::BTreeSet<NodeId>,
    pub subtrees: std::collections::BTreeSet<Option<NodeId>>,
    /// Reports merged into this one.
    pub reports: u64,
}

impl PendingChanges {
    pub fn is_empty(&self) -> bool {
        self.reports == 0
    }

    fn add(&mut self, change: ServiceChange) {
        self.reports += 1;
        if self.all {
            return;
        }
        match change {
            ServiceChange::All => self.everything(),
            ServiceChange::Nodes { ids } => {
                for id in ids {
                    self.nodes.insert(id);
                    if self.nodes.len() > MAX_CHANGED_NODES {
                        self.everything();
                        break;
                    }
                }
            }
            ServiceChange::Subtree { root } => {
                self.subtrees.insert(root);
                if self.subtrees.len() > MAX_CHANGED_NODES {
                    self.everything();
                }
            }
        }
    }

    fn everything(&mut self) {
        self.all = true;
        self.nodes.clear();
        self.subtrees.clear();
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;

/// Where a watch reports. Bounded: a flood is merged, never queued, and
/// the host is woken once per batch it has not taken.
#[derive(Clone)]
pub struct ChangeSink {
    pending: Arc<Mutex<PendingChanges>>,
    wake: Wake,
}

impl std::fmt::Debug for ChangeSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChangeSink").finish_non_exhaustive()
    }
}

impl ChangeSink {
    pub fn new(wake: Wake) -> Self {
        Self {
            pending: Arc::default(),
            wake,
        }
    }

    pub fn report(&self, change: ServiceChange) {
        let first = {
            let mut pending = self.pending.lock().unwrap_or_else(|p| p.into_inner());
            let first = pending.is_empty();
            pending.add(change);
            first
        };
        if first {
            (self.wake)();
        }
    }

    /// For the host: what was reported since the last call.
    pub fn take(&self) -> PendingChanges {
        std::mem::take(&mut *self.pending.lock().unwrap_or_else(|p| p.into_inner()))
    }

    /// For the host: whether [`Self::take`] would return anything.
    pub fn has_changes(&self) -> bool {
        !self
            .pending
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_empty()
    }
}

/// How far an operation is: the latest report only.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OperationProgress {
    /// 0.0 to 1.0, when known.
    pub fraction: Option<f32>,
    pub text: String,
}

/// Where an operation reports how far it is. Keeps the latest report.
#[derive(Clone)]
pub struct OperationSink {
    latest: Arc<Mutex<Option<OperationProgress>>>,
    wake: Wake,
}

impl std::fmt::Debug for OperationSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OperationSink").finish_non_exhaustive()
    }
}

impl OperationSink {
    pub fn new(wake: Wake) -> Self {
        Self {
            latest: Arc::default(),
            wake,
        }
    }

    pub fn progress(&self, fraction: Option<f32>, text: &str) {
        let report = OperationProgress {
            fraction: fraction
                .filter(|f| f.is_finite())
                .map(|f| f.clamp(0.0, 1.0)),
            text: service_line(text),
        };
        let first = {
            let mut latest = self.latest.lock().unwrap_or_else(|p| p.into_inner());
            latest.replace(report).is_none()
        };
        if first {
            (self.wake)();
        }
    }

    /// For the host: the latest report not taken yet.
    pub fn take(&self) -> Option<OperationProgress> {
        self.latest.lock().unwrap_or_else(|p| p.into_inner()).take()
    }
}
