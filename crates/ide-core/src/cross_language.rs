//! Cross-language relations in navigation (P4-015).
//!
//! **Go to Cross-Language Relations** lists, for the name at the caret (or
//! the whole file when nothing is anchored there), the places on the
//! other side of a language boundary: from a generated declaration to the
//! contract declaration it was generated from and back, from a project
//! reference in a build file to the project and back. **Find References**
//! adds the same relations of the name at the caret as a separate
//! cross-language group, after the language server's results.
//!
//! The relation index ([`crate::indexing::relations`]) answers on a
//! worker; the owner thread only hands the lookup over and turns the
//! answer into a list. Every result says its relation, evidence and
//! provider. Contract links are found by name inside a file whose
//! generator names the contract, so they are approximate; a reference
//! whose key matches several targets is ambiguous and says so.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, bounded};
use ide_languages::relations::RelationKind;
use ide_text::Utf16Position;

use super::{LocationItem, LocationList, ResultClass};
use crate::Ide;
use crate::documents::DocumentId;
use crate::indexing::relations::{LookupMode, RelationEdge, RelationHits};

/// A relation lookup running on a worker.
#[derive(Debug)]
struct Pending {
    /// The References query it adds a group to; `None` for its own list.
    query: Option<u64>,
    name: String,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<RelationHits, String>>,
}

#[derive(Debug, Default)]
pub(super) struct RelationsState {
    own: Option<Pending>,
    usages: Option<Pending>,
    /// A cross-language group that arrived before its References list:
    /// the query, the items, the permission epoch and when it arrived.
    parked: Option<(u64, Vec<LocationItem>, u64, Instant)>,
}

/// How long a cross-language group waits for its References list.
const PARK_LIMIT: Duration = Duration::from_secs(60);

/// The class a relation result is shown with: resolved references and
/// generator inputs are exact, names matched in a generated file
/// approximate, anything ambiguous approximate.
pub fn relation_class(edge: &RelationEdge) -> ResultClass {
    if edge.ambiguous {
        return ResultClass::Approximate;
    }
    match edge.kind {
        RelationKind::BuildReference | RelationKind::GeneratorInput => ResultClass::Exact,
        _ => ResultClass::Approximate,
    }
}

/// What a relation result says about itself.
pub fn relation_note(edge: &RelationEdge) -> String {
    let direction = match (edge.kind, edge.there_is_target) {
        (RelationKind::GeneratorInput, true) => "generated from",
        (RelationKind::GeneratorInput, false) => "generated file",
        (RelationKind::ContractBinding, true) => "contract declaration",
        (RelationKind::ContractBinding, false) => "generated declaration",
        (RelationKind::BuildReference, true) => "referenced project",
        (RelationKind::BuildReference, false) => "referenced by",
        (RelationKind::ConfigBinding, _) => "configuration binding",
    };
    let mut note = format!("{direction} ({}: {})", edge.kind.label(), edge.evidence);
    if edge.ambiguous {
        note.push_str("; ambiguous: several files match");
    }
    note
}

fn item(edge: &RelationEdge) -> LocationItem {
    LocationItem {
        path: edge.there.path.clone(),
        position: Utf16Position {
            line: edge.there.line,
            character: edge.there.character,
        },
        preview: Some(edge.there.name.clone()),
        class: relation_class(edge),
        relation: Some(relation_note(edge)),
        ..Default::default()
    }
}

impl Ide {
    fn start_relation_lookup(
        &mut self,
        id: DocumentId,
        mode: LookupMode,
    ) -> Result<Pending, String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        if doc.untitled {
            return Err("Save the file first: relations are found between files".into());
        }
        let p = doc.text.char_to_utf16(doc.selection.head);
        let overlay = doc.is_dirty().then(|| doc.text.text().to_string());
        let path = doc.path.clone();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let lookup = self
            .relation_lookup(&path, overlay, p.line, p.character, mode)
            .ok_or(
                "Cross-language relations need the symbol index (search.symbol_index) and a file in an open folder",
            )?;
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = bounded(1);
        let waker = Arc::clone(&self.waker);
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("relation-lookup".into())
            .spawn(move || {
                let _ = tx.send(lookup.run(&stop));
                waker();
            })
            .map_err(|e| e.to_string())?;
        Ok(Pending {
            query: None,
            name,
            epoch: self.permission_epoch,
            cancel,
            rx,
        })
    }

    /// List the cross-language relations of the name at the caret, or of
    /// the file when nothing is anchored at the caret. The answer arrives
    /// as a location list.
    pub fn cross_language_relations(&mut self, id: DocumentId) -> Result<(), String> {
        self.semantic.touched = true;
        let pending = self.start_relation_lookup(id, LookupMode::At)?;
        if let Some(old) = self.semantic.relations.own.replace(pending) {
            old.cancel.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Whether a cross-language lookup is running.
    pub fn cross_language_pending(&self) -> bool {
        self.semantic.relations.own.is_some() || self.semantic.relations.usages.is_some()
    }

    /// Add the cross-language group to the References query `query`
    /// (P4-015). Quietly does nothing without the relation index.
    pub(super) fn start_usage_relations(&mut self, id: DocumentId, query: u64) {
        if !self.relation_index_enabled() {
            return;
        }
        self.semantic.relations.parked = None;
        if let Ok(mut pending) = self.start_relation_lookup(id, LookupMode::Usages) {
            pending.query = Some(query);
            if let Some(old) = self.semantic.relations.usages.replace(pending) {
                old.cancel.store(true, Ordering::Relaxed);
            }
        }
    }

    pub(super) fn relations_tick(&mut self, events: &mut Vec<super::IdeEvent>) {
        if let Some((job, answer)) = take_answer(&mut self.semantic.relations.own)
            && job.epoch == self.permission_epoch
        {
            match answer {
                Err(err) => events.push(super::IdeEvent::Notice(super::Notice::Error(err))),
                Ok(hits) if hits.edges.is_empty() => {
                    events.push(super::IdeEvent::Notice(super::Notice::Info(format!(
                        "No cross-language relations found for {}",
                        job.name
                    ))));
                }
                Ok(hits) => {
                    let items: Vec<LocationItem> = hits.edges.iter().map(item).collect();
                    let mut partial = Vec::new();
                    if hits.truncated {
                        partial.push("More relations exist than are listed".into());
                    }
                    if hits.edges.iter().any(|e| e.ambiguous) {
                        partial.push(
                            "Some links are ambiguous: several files carry the same name".into(),
                        );
                    }
                    self.semantic.locations = Some(LocationList {
                        title: format!("{} cross-language relations of {}", items.len(), job.name),
                        references: true,
                        items,
                        partial,
                        ..Default::default()
                    });
                    self.semantic.touched = true;
                    events.push(super::IdeEvent::Changed);
                }
            }
        }
        if let Some((job, Ok(hits))) = take_answer(&mut self.semantic.relations.usages)
            && job.epoch == self.permission_epoch
            && !hits.edges.is_empty()
            && let Some(query) = job.query
        {
            let items: Vec<LocationItem> = hits.edges.iter().map(item).collect();
            self.semantic.relations.parked = Some((query, items, job.epoch, Instant::now()));
        }
        if let Some((query, items, epoch, since)) = self.semantic.relations.parked.take() {
            if epoch != self.permission_epoch || since.elapsed() > PARK_LIMIT {
                return;
            }
            if self.fanout_add(query, items.clone()) {
                events.push(super::IdeEvent::Changed);
            } else if let Some(list) = self.semantic.locations.as_mut()
                && list.query == query
            {
                list.items.extend(items);
                events.push(super::IdeEvent::Changed);
            } else {
                // The server has not answered yet: wait for its list.
                self.semantic.relations.parked = Some((query, items, epoch, since));
            }
        }
    }

    /// Whether a cross-language group waits for its References list
    /// (the core polls again for it, bounded by a minute).
    pub(crate) fn relations_waiting(&self) -> bool {
        self.semantic.relations.parked.is_some()
    }
}

fn take_answer(slot: &mut Option<Pending>) -> Option<(Pending, Result<RelationHits, String>)> {
    let answer = match slot.as_ref()?.rx.try_recv() {
        Ok(answer) => answer,
        Err(crossbeam_channel::TryRecvError::Empty) => return None,
        Err(crossbeam_channel::TryRecvError::Disconnected) => Err("the lookup stopped".into()),
    };
    Some((slot.take()?, answer))
}
