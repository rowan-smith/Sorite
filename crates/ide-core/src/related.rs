//! Source and test navigation, and related symbols (P4-012).
//!
//! **Source and test.** From a source file, its tests; from a test file,
//! the source it tests. Candidates are files of the open folders whose
//! names follow a test naming convention for the file's name
//! (`cart_test.go`, `CartTests.cs`, `test_cart.py`, `cart.spec.ts`), with
//! the same extension. A pairing by name is a convention, so every
//! result is labelled approximate; the test index (Phase 3 033) adds the
//! tests it knows in each file, and tests found in the file itself (Rust
//! `mod tests`). Uses the folder listing (Quick Open's); while it loads
//! the answer waits for it, never walking the tree a second time.
//!
//! **Related symbols.** Every declaration in the symbol index with the
//! exact name at the caret: overloads, partial definitions, the same name
//! in other types. A name match, so labelled approximate; usages are Find
//! Usages' job.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crossbeam_channel::{Receiver, bounded};
use ide_text::Utf16Position;

use super::{LocationItem, LocationList, ResultClass};
use crate::Ide;
use crate::documents::DocumentId;
use crate::indexing::declarations::DeclarationHits;

/// Name endings of test files, longest first within a family.
const TEST_SUFFIXES: &[&str] = &[
    "_tests", "_test", "_spec", "-tests", "-test", "-spec", ".tests", ".test", ".spec", "Tests",
    "Test", "Spec",
];
/// Name beginnings of test files.
const TEST_PREFIXES: &[&str] = &["test_", "Test"];
/// Results kept for one source or test query.
const MAX_RELATED: usize = 200;

/// A related-symbols lookup running on a worker.
#[derive(Debug)]
pub(super) struct RelatedSymbols {
    name: String,
    epoch: u64,
    cancel: Arc<AtomicBool>,
    rx: Receiver<Result<DeclarationHits, String>>,
}

/// Work waiting for something else to arrive.
#[derive(Debug, Default)]
pub(super) struct RelatedState {
    /// Source/test navigation waiting for the folder listing.
    due: Option<(DocumentId, u64)>,
    symbols: Option<RelatedSymbols>,
}

/// The name a test file's stem tests, if the stem follows a convention.
pub fn tested_name(stem: &str) -> Option<&str> {
    for suffix in TEST_SUFFIXES {
        if let Some(base) = stem.strip_suffix(suffix)
            && !base.is_empty()
        {
            return Some(base);
        }
    }
    for prefix in TEST_PREFIXES {
        if let Some(base) = stem.strip_prefix(prefix)
            && base
                .chars()
                .next()
                .is_some_and(|c| *prefix == "test_" || c.is_uppercase())
        {
            return Some(base);
        }
    }
    None
}

/// Stems a test of `stem` may have.
fn test_stems(stem: &str) -> Vec<String> {
    let mut out: Vec<String> = TEST_SUFFIXES.iter().map(|s| format!("{stem}{s}")).collect();
    out.extend(TEST_PREFIXES.iter().map(|p| format!("{p}{stem}")));
    out
}

fn stem_and_extension(path: &Path) -> Option<(&str, &str)> {
    Some((path.file_stem()?.to_str()?, path.extension()?.to_str()?))
}

impl Ide {
    /// Go from a source file to its tests, or from a test file to the
    /// source it tests (one result navigates, several make a list).
    pub fn go_to_test_or_source(&mut self, id: DocumentId) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        if doc.untitled || stem_and_extension(&doc.path).is_none() {
            return Err("This file has no name to match tests by".into());
        }
        if self.workspace().is_none() {
            return Err("Open a folder to find tests".into());
        }
        self.semantic.related.due = Some((id, self.permission_epoch));
        if !self.file_list_ready() {
            self.request_file_list().map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Show every declaration with the name at the caret of `id`.
    pub fn show_related_symbols(&mut self, id: DocumentId) -> Result<(), String> {
        let doc = self.documents.get(&id).ok_or("no document")?;
        let name = word_at(doc, doc.selection.head).ok_or("No name at the caret")?;
        let lookup = self
            .declaration_lookup(&name, false)
            .ok_or("The symbol index is off or not ready (Settings, search.symbol_index)")?;
        if let Some(old) = self.semantic.related.symbols.take() {
            old.cancel.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        let (tx, rx) = bounded(1);
        let waker = self.waker_handle();
        let stop = Arc::clone(&cancel);
        std::thread::Builder::new()
            .name("related-symbols".into())
            .spawn(move || {
                let answer = lookup.run(&stop);
                if !stop.load(Ordering::Relaxed) {
                    let _ = tx.send(answer);
                    waker();
                }
            })
            .map_err(|e| format!("could not start the lookup: {e}"))?;
        self.semantic.related.symbols = Some(RelatedSymbols {
            name,
            epoch: self.permission_epoch,
            cancel,
            rx,
        });
        Ok(())
    }

    /// Finish what waits: called every poll (two checks when idle).
    pub(super) fn related_tick(&mut self, events: &mut Vec<super::IdeEvent>) {
        if let Some((id, epoch)) = self.semantic.related.due
            && self.file_list_ready()
        {
            self.semantic.related.due = None;
            if epoch == self.permission_epoch && self.documents.contains_key(&id) {
                self.finish_test_or_source(id, events);
            }
        }
        let answer = match &self.semantic.related.symbols {
            Some(job) => match job.rx.try_recv() {
                Ok(answer) => Some(answer),
                Err(crossbeam_channel::TryRecvError::Empty) => return,
                Err(crossbeam_channel::TryRecvError::Disconnected) => {
                    Some(Err("the lookup stopped".into()))
                }
            },
            None => return,
        };
        let job = self.semantic.related.symbols.take().expect("checked");
        let Some(answer) = answer else { return };
        if job.epoch != self.permission_epoch {
            return;
        }
        match answer {
            Err(err) => events.push(super::IdeEvent::Notice(super::Notice::Error(err))),
            Ok(hits) => {
                let mut items: Vec<LocationItem> = hits
                    .items
                    .iter()
                    .filter(|h| h.declaration.name == job.name)
                    .map(|h| LocationItem {
                        path: h.path.clone(),
                        position: Utf16Position {
                            line: h.declaration.line,
                            character: h.declaration.character,
                        },
                        preview: Some(match &h.declaration.container {
                            Some(c) => format!("{} in {c}", h.declaration.kind.label()),
                            None => h.declaration.kind.label().to_owned(),
                        }),
                        class: ResultClass::Approximate,
                        ..Default::default()
                    })
                    .collect();
                if items.is_empty() {
                    events.push(super::IdeEvent::Notice(super::Notice::Info(format!(
                        "No declarations named {} in the symbol index",
                        job.name
                    ))));
                    return;
                }
                self.label_projects(&mut items);
                let mut partial = vec![
                    "Matched by name from the symbol index: overloads, partial definitions and the same name in other types. Find Usages lists the usages."
                        .to_owned(),
                ];
                if hits.truncated {
                    partial.push("More declarations matched than are listed".into());
                }
                let context = self.context_notes(&items);
                self.semantic.locations = Some(LocationList {
                    title: format!("{} declarations named {}", items.len(), job.name),
                    references: true,
                    items,
                    partial,
                    context,
                    ..Default::default()
                });
                self.semantic.touched = true;
                events.push(super::IdeEvent::Changed);
            }
        }
    }

    fn finish_test_or_source(&mut self, id: DocumentId, events: &mut Vec<super::IdeEvent>) {
        let path = self.documents[&id].path.clone();
        let Some((stem, ext)) = stem_and_extension(&path) else {
            return;
        };
        let (stem, ext) = (stem.to_owned(), ext.to_owned());
        let classified_test = self.project_model().file_classification(&path) == Some("role.test");
        let base = tested_name(&stem);
        let to_tests = !(classified_test || base.is_some());
        let wanted: Vec<String> = if to_tests {
            test_stems(&stem)
        } else {
            match base {
                Some(b) => vec![b.to_owned()],
                None => Vec::new(),
            }
        };
        let mut items: Vec<LocationItem> = self
            .listed_files()
            .iter()
            .filter(|p| **p != path)
            .filter(|p| {
                stem_and_extension(p)
                    .is_some_and(|(s, e)| e == ext && wanted.iter().any(|w| w == s))
            })
            .take(MAX_RELATED)
            .map(|p| LocationItem {
                path: p.clone(),
                class: ResultClass::Approximate,
                preview: Some("matched by its name".into()),
                ..Default::default()
            })
            .collect();
        let mut basis = vec!["Paired by file name (a naming convention)".to_owned()];
        if to_tests {
            // Tests the index knows: in the files found, and in this one.
            let mut known = 0;
            for project in self.test_projects() {
                for node in self.test_nodes(&project.id) {
                    let Some((file, line)) = &node.location else {
                        continue;
                    };
                    if node.item.kind != ide_languages::testing::TestKind::Test {
                        continue;
                    }
                    if *file == path || items.iter().any(|i| i.path == *file) {
                        known += 1;
                        if items.len() < MAX_RELATED {
                            items.push(LocationItem {
                                path: file.clone(),
                                position: Utf16Position {
                                    line: line.saturating_sub(1),
                                    character: 0,
                                },
                                preview: Some(format!("test {}", node.item.label)),
                                class: ResultClass::Exact,
                                ..Default::default()
                            });
                        }
                    }
                }
            }
            if known > 0 {
                basis.push(format!("{known} tests from the test index"));
            }
        }
        items.sort_by(|a, b| {
            (a.path.as_path(), a.position.line).cmp(&(b.path.as_path(), b.position.line))
        });
        items.dedup_by(|a, b| a.path == b.path && a.position == b.position);
        let what = if to_tests { "tests" } else { "tested source" };
        let mut paths: Vec<&Path> = items.iter().map(|i| i.path.as_path()).collect();
        paths.dedup();
        // Several tests of one file: go to the file (its first entry).
        let count = if paths.len() == 1 { 1 } else { items.len() };
        match count {
            0 => events.push(super::IdeEvent::Notice(super::Notice::Info(format!(
                "No {what} found for {}",
                path.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            )))),
            1 => {
                let item = items.into_iter().next().expect("one");
                self.go_to_path(&item.path, item.position, events);
            }
            n => {
                self.label_projects(&mut items);
                self.semantic.locations = Some(LocationList {
                    title: format!(
                        "{n} {} for {}",
                        if to_tests { "tests" } else { "sources" },
                        path.file_name()
                            .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                    ),
                    references: true,
                    items,
                    partial: basis,
                    ..Default::default()
                });
                self.semantic.touched = true;
                events.push(super::IdeEvent::Changed);
            }
        }
    }
}

/// The identifier at (or just before) char offset `at`.
pub(crate) fn word_at(doc: &crate::documents::OpenDocument, at: usize) -> Option<String> {
    let text = &doc.text;
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let mut start = at.min(text.len_chars());
    while start > 0 && text.char_at(start - 1).is_some_and(is_word) {
        start -= 1;
    }
    let mut end = at.min(text.len_chars());
    while end < text.len_chars() && text.char_at(end).is_some_and(is_word) && end - start < 256 {
        end += 1;
    }
    (end > start).then(|| text.slice_to_string(start..end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_names_follow_the_common_conventions() {
        assert_eq!(tested_name("cart_test"), Some("cart"));
        assert_eq!(tested_name("CartTests"), Some("Cart"));
        assert_eq!(tested_name("test_cart"), Some("cart"));
        assert_eq!(tested_name("cart.spec"), Some("cart"));
        assert_eq!(tested_name("TestCart"), Some("Cart"));
        // Not a test name.
        assert_eq!(tested_name("testing"), None);
        assert_eq!(tested_name("Testament"), None);
        assert_eq!(tested_name("cart"), None);
        assert!(test_stems("cart").contains(&"cart_test".to_owned()));
        assert!(test_stems("Cart").contains(&"CartTests".to_owned()));
    }
}
