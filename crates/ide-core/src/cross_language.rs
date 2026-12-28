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
use ide_languages::lsp::lsp_types;
use ide_languages::relations::{KeyPrompt, RelationKind};
use ide_text::Utf16Position;

use super::{CompletionTrigger, LocationItem, LocationList, ResultClass};
use crate::Ide;
use crate::documents::DocumentId;
use crate::indexing::relations::{ConfigKeyHit, LookupMode, RelationEdge, RelationHits};
use crate::session::supporting::StructuredCompletion;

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

/// Configuration keys looked up for completion (P4-035).
#[derive(Debug)]
struct KeyLookup {
    doc: DocumentId,
    revision: ide_text::Revision,
    caret: usize,
    trigger: CompletionTrigger,
    prompt: KeyPrompt,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<Vec<ConfigKeyHit>, String>>,
}

#[derive(Debug, Default)]
pub(super) struct RelationsState {
    own: Option<Pending>,
    usages: Option<Pending>,
    keys: Option<KeyLookup>,
    /// A cross-language group that arrived before its References list:
    /// the query, the items, the permission epoch and when it arrived.
    parked: Option<(u64, Vec<LocationItem>, u64, Instant)>,
}

/// Longest text before the caret read for a configuration key.
const MAX_KEY_LINE: usize = 1_000;
/// Files named beside an offered key.
const MAX_KEY_FILES: usize = 3;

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
        (RelationKind::ConfigBinding, true) => "set in configuration",
        (RelationKind::ConfigBinding, false) => "read by",
    };
    let mut note = format!("{direction} ({}: {})", edge.kind.label(), edge.evidence);
    if edge.ambiguous {
        note.push_str("; ambiguous: several files match");
    }
    note
}

/// One offered key: what the place implies is left out, and the files
/// that set it are named, never its value.
fn key_item(hit: &ConfigKeyHit, prompt: &KeyPrompt) -> Option<StructuredCompletion> {
    let key = hit
        .key
        .splitn(prompt.implied + 1, prompt.separator)
        .nth(prompt.implied)
        .filter(|k| !k.is_empty())?;
    let mut files = hit
        .files
        .iter()
        .take(MAX_KEY_FILES)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if hit.files.len() > MAX_KEY_FILES {
        files.push_str(&format!(" and {} more", hit.files.len() - MAX_KEY_FILES));
    }
    Some(StructuredCompletion {
        label: key.to_owned(),
        insert: key.to_owned(),
        kind: lsp_types::CompletionItemKind::PROPERTY,
        detail: Some(files),
        documentation: None,
        deprecated: false,
    })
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
    /// Offer the keys of the project's configuration files when the caret
    /// is where a framework's code names one (P4-035). `false` when it is
    /// not, or the relation index is off.
    pub(super) fn request_key_completion(
        &mut self,
        id: DocumentId,
        trigger: &CompletionTrigger,
    ) -> bool {
        if let Some(old) = self.semantic.relations.keys.take() {
            old.cancel.store(true, Ordering::Relaxed);
        }
        let Some(doc) = self.documents.get(&id).filter(|d| !d.untitled) else {
            return false;
        };
        let caret = doc.selection.head;
        let start = doc.text.line_to_char(doc.text.char_to_line(caret));
        if caret - start > MAX_KEY_LINE {
            return false;
        }
        let before = doc.text.slice_to_string(start..caret);
        let (path, revision) = (doc.path.clone(), doc.revision());
        let Some(lookup) = self.relation_lookup(&path, None, 0, 0, LookupMode::At) else {
            return false;
        };
        let Some(prompt) = lookup
            .indexer
            .providers()
            .iter()
            .find_map(|p| p.key_prompt(&lookup.rel, &before))
            .filter(|p| before.is_char_boundary(p.start))
        else {
            return false;
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = bounded(1);
        let waker = Arc::clone(&self.waker);
        let stop = Arc::clone(&cancel);
        let scope = prompt.scope.clone();
        let spawned = std::thread::Builder::new()
            .name("config-keys".into())
            .spawn(move || {
                let _ = tx.send(lookup.config_keys(&scope, &stop));
                waker();
            });
        if spawned.is_err() {
            return false;
        }
        self.semantic.relations.keys = Some(KeyLookup {
            doc: id,
            revision,
            caret,
            trigger: trigger.clone(),
            prompt,
            epoch: self.permission_epoch,
            cancel,
            rx,
        });
        true
    }

    /// Show the keys found, or ask the language server when none is set.
    fn key_completion_tick(&mut self, events: &mut Vec<super::IdeEvent>) {
        let answer = match &self.semantic.relations.keys {
            Some(job) => match job.rx.try_recv() {
                Ok(answer) => answer,
                Err(crossbeam_channel::TryRecvError::Empty) => return,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    Err("the lookup stopped".into())
                }
            },
            None => return,
        };
        let job = self.semantic.relations.keys.take().expect("checked");
        let Some(doc) = self.documents.get(&job.doc) else {
            return;
        };
        if job.epoch != self.permission_epoch {
            return;
        }
        if doc.revision() != job.revision || doc.selection.head != job.caret {
            // Typed on, or moved away: typing asks again by itself.
            return;
        }
        let start = doc.text.line_to_char(doc.text.char_to_line(job.caret));
        let before = doc.text.slice_to_string(start..job.caret);
        let typed = before[job.prompt.start..].chars().count();
        let items: Vec<StructuredCompletion> = answer
            .unwrap_or_default()
            .into_iter()
            .filter_map(|hit| key_item(&hit, &job.prompt))
            .collect();
        if items.is_empty() {
            let _ = self.request_server_completion(job.doc, job.trigger);
        } else {
            self.start_structured_completion(job.doc, typed, false, items);
        }
        events.push(super::IdeEvent::Changed);
    }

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
        let state = &self.semantic.relations;
        state.own.is_some() || state.usages.is_some() || state.keys.is_some()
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
        self.key_completion_tick(events);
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
            // A search of the whole project can take longer than the limit.
            let searching =
                self.semantic_pending(ide_languages::lsp::semantic::SemanticOp::References);
            let since = if searching { Instant::now() } else { since };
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
