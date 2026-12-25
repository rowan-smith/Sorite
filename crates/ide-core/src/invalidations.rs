//! What changed, said by the core at the point of change (ADR 0052).
//!
//! Subsystems call [`Ide::mark`] where they mutate observable state;
//! consumers drain the set with [`Ide::take_invalidations`] after an owner
//! turn and pull current state through the usual queries. Values name
//! identities only (a document, a terminal), never content.
//!
//! Coalescing, per variant:
//! - identical values merge;
//! - `Document` keeps the latest revision of that document;
//! - `VcsDiff` merges its document lists;
//! - `Services` merges the resources of one connection, or names none when
//!   there are too many (anything of the connection);
//! - everything else is identity-keyed and merges when equal.
//!
//! The set is bounded ([`CAPACITY`] distinct values). Overflow never drops
//! silently: the whole set collapses into one `Resync` for the local
//! target, and further marks are absorbed by it until the set is drained.
//! A consumer that pulls everything on `Resync` ends in the same state as
//! one that saw every value (tested).

use std::collections::HashMap;

pub use ide_contracts::wire::{ExecutionTarget, Invalidation, RegistryKind};

use crate::Ide;

/// The wire identity of a core document.
pub fn document(id: crate::documents::DocumentId) -> ide_contracts::wire::DocumentId {
    ide_contracts::wire::DocumentId(id.as_u64())
}

/// Distinct pending values before the set collapses into `Resync`.
pub const CAPACITY: usize = 256;

/// Most documents one `VcsDiff` value names; more collapse into `Vcs`.
const MAX_VCS_DIFF_DOCUMENTS: usize = 256;

/// The coalescing key: the value with its mergeable payload removed.
fn key(value: &Invalidation) -> Invalidation {
    match value {
        Invalidation::Document { doc, .. } => Invalidation::Document {
            doc: *doc,
            revision: 0,
        },
        Invalidation::VcsDiff { .. } => Invalidation::VcsDiff {
            documents: Vec::new(),
        },
        Invalidation::Services { connection, .. } => Invalidation::Services {
            connection: *connection,
            nodes: Vec::new(),
        },
        other => other.clone(),
    }
}

/// A bounded, coalescing set of pending invalidations, in first-marked
/// order.
#[derive(Debug, Default)]
pub struct Invalidations {
    items: Vec<Invalidation>,
    index: HashMap<Invalidation, usize>,
    resync: bool,
    /// Marks since the last [`Invalidations::take_marked`] (egui's
    /// `Changed`), independent of draining.
    marked: bool,
    /// Every mark, coalesced or not (diagnostics and tests).
    total: u64,
    overflows: u64,
    /// File-tree versions at the last drain (see `Ide::flush_explorer`).
    explorer_seen: u64,
}

impl Invalidations {
    pub fn mark(&mut self, value: Invalidation) {
        self.total += 1;
        self.marked = true;
        if self.resync {
            return;
        }
        let k = key(&value);
        if let Some(&at) = self.index.get(&k) {
            match (&mut self.items[at], value) {
                (
                    Invalidation::Document { revision, .. },
                    Invalidation::Document { revision: r, .. },
                ) => {
                    *revision = (*revision).max(r);
                }
                (
                    Invalidation::VcsDiff { documents },
                    Invalidation::VcsDiff { documents: more },
                ) => {
                    for d in more {
                        if !documents.contains(&d) {
                            documents.push(d);
                        }
                    }
                    if documents.len() > MAX_VCS_DIFF_DOCUMENTS {
                        // Too many to name: say version control changed.
                        self.items[at] = Invalidation::Vcs;
                        self.index.remove(&k);
                        match self.index.entry(Invalidation::Vcs) {
                            std::collections::hash_map::Entry::Occupied(_) => {
                                self.items.remove(at);
                                self.reindex();
                            }
                            std::collections::hash_map::Entry::Vacant(slot) => {
                                slot.insert(at);
                            }
                        }
                    }
                }
                (
                    Invalidation::Services { nodes, .. },
                    Invalidation::Services { nodes: more, .. },
                ) => {
                    if nodes.is_empty() || more.is_empty() {
                        nodes.clear();
                        return;
                    }
                    let known: std::collections::HashSet<_> = nodes.iter().cloned().collect();
                    nodes.extend(more.into_iter().filter(|n| !known.contains(n)));
                    if nodes.len() > ide_contracts::MAX_CHANGED_NODES {
                        nodes.clear();
                    }
                }
                _ => {}
            }
            return;
        }
        if self.items.len() >= CAPACITY {
            self.overflows += 1;
            self.items.clear();
            self.index.clear();
            self.items.push(Invalidation::Resync {
                target: ExecutionTarget::Local,
            });
            self.resync = true;
            return;
        }
        self.index.insert(k, self.items.len());
        self.items.push(value);
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (i, v) in self.items.iter().enumerate() {
            self.index.insert(key(v), i);
        }
    }

    /// The pending values, oldest first; the set is empty afterwards.
    pub fn take(&mut self) -> Vec<Invalidation> {
        self.index.clear();
        self.resync = false;
        std::mem::take(&mut self.items)
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether anything was marked since the last call.
    pub fn take_marked(&mut self) -> bool {
        std::mem::take(&mut self.marked)
    }

    /// (marks, overflows) since start.
    pub fn counts(&self) -> (u64, u64) {
        (self.total, self.overflows)
    }
}

impl Ide {
    /// Record that something observable changed (at the point of change).
    pub(crate) fn mark(&mut self, value: Invalidation) {
        self.invalidations.mark(value);
    }

    /// Drain what changed since the last call, coalesced, oldest first.
    /// A `Resync` means more changed than the set holds: pull everything.
    pub fn take_invalidations(&mut self) -> Vec<Invalidation> {
        self.targets.resync_delivered();
        self.flush_semantics();
        self.flush_explorer();
        self.invalidations.take()
    }

    /// File trees change wherever a listing is stored (owner commands,
    /// watcher batches, background listings): compare their version
    /// counters once per drain, O(roots), and mark `Explorer` on a change.
    fn flush_explorer(&mut self) {
        let version = self.roots().iter().fold(self.roots_generation(), |acc, r| {
            acc.wrapping_mul(1_000_003).wrapping_add(r.tree.version())
        });
        if version != self.invalidations.explorer_seen {
            self.invalidations.explorer_seen = version;
            self.mark(Invalidation::Explorer);
        }
    }

    /// (marks, overflows) since start, for diagnostics.
    pub fn invalidation_counts(&self) -> (u64, u64) {
        self.invalidations.counts()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ide_contracts::wire::DocumentId as Doc;

    #[test]
    fn identical_values_merge_and_documents_keep_the_latest_revision() {
        let mut set = Invalidations::default();
        set.mark(Invalidation::Tasks);
        set.mark(Invalidation::Document {
            doc: Doc(1),
            revision: 3,
        });
        set.mark(Invalidation::Tasks);
        set.mark(Invalidation::Document {
            doc: Doc(1),
            revision: 5,
        });
        set.mark(Invalidation::Document {
            doc: Doc(2),
            revision: 1,
        });
        assert_eq!(
            set.take(),
            vec![
                Invalidation::Tasks,
                Invalidation::Document {
                    doc: Doc(1),
                    revision: 5
                },
                Invalidation::Document {
                    doc: Doc(2),
                    revision: 1
                },
            ]
        );
        assert!(set.take().is_empty());
    }

    #[test]
    fn vcs_diff_lists_merge() {
        let mut set = Invalidations::default();
        set.mark(Invalidation::VcsDiff {
            documents: vec![Doc(1)],
        });
        set.mark(Invalidation::VcsDiff {
            documents: vec![Doc(2), Doc(1)],
        });
        assert_eq!(
            set.take(),
            vec![Invalidation::VcsDiff {
                documents: vec![Doc(1), Doc(2)]
            }]
        );
    }

    #[test]
    fn service_changes_merge_and_too_many_mean_the_whole_connection() {
        use ide_contracts::{NodeId, ServiceConnectionId};
        let id = |n: usize| NodeId::parse(&n.to_string()).unwrap();
        let of = |nodes: Vec<NodeId>| Invalidation::Services {
            connection: ServiceConnectionId(1),
            nodes,
        };
        let mut set = Invalidations::default();
        set.mark(of(vec![id(1)]));
        set.mark(of(vec![id(2), id(1)]));
        assert_eq!(set.take(), vec![of(vec![id(1), id(2)])]);
        set.mark(of(vec![id(1)]));
        set.mark(of(Vec::new()));
        set.mark(of(vec![id(3)]));
        assert_eq!(set.take(), vec![of(Vec::new())]);
        for n in 0..300 {
            set.mark(of(vec![id(n)]));
        }
        assert_eq!(set.take(), vec![of(Vec::new())]);
    }

    #[test]
    fn a_storm_stays_bounded_and_overflow_becomes_one_resync() {
        let mut set = Invalidations::default();
        for i in 0..10_000u64 {
            set.mark(Invalidation::Terminal { id: i });
            assert!(set.len() <= CAPACITY);
        }
        assert_eq!(
            set.take(),
            vec![Invalidation::Resync {
                target: ExecutionTarget::Local
            }]
        );
        assert_eq!(set.counts(), (10_000, 1));
        // Drained: marking works normally again.
        set.mark(Invalidation::Tasks);
        assert_eq!(set.take(), vec![Invalidation::Tasks]);
    }

    /// A consumer that pulls everything on `Resync` ends where one that saw
    /// every value would.
    #[test]
    fn pulling_on_resync_matches_seeing_every_value() {
        // Model state: a revision per document; consumers mirror it.
        let mut truth = vec![0u64; 400];
        let mut set = Invalidations::default();
        let mut eager = vec![0u64; 400];
        let mut lazy = vec![0u64; 400];
        let mut seed = 7u64;
        for step in 0..5_000 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let d = (seed >> 33) as usize % truth.len();
            truth[d] += 1;
            // The eager consumer applies each change as it happens.
            eager[d] = truth[d];
            set.mark(Invalidation::Document {
                doc: Doc(d as u64),
                revision: truth[d],
            });
            if step % 997 == 0 || step == 4_999 {
                for value in set.take() {
                    match value {
                        Invalidation::Document { doc, .. } => {
                            lazy[doc.0 as usize] = truth[doc.0 as usize];
                        }
                        Invalidation::Resync { .. } => lazy.clone_from(&truth),
                        other => panic!("unexpected {other:?}"),
                    }
                }
            }
        }
        assert_eq!(lazy, eager);
        assert!(set.counts().1 > 0, "the test must overflow at least once");
    }

    #[test]
    fn marked_is_independent_of_draining() {
        let mut set = Invalidations::default();
        assert!(!set.take_marked());
        set.mark(Invalidation::Search);
        let _ = set.take();
        assert!(set.take_marked());
        assert!(!set.take_marked());
    }
}
