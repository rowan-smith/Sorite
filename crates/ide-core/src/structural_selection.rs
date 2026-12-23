//! Structural selection (P4-023): Expand Selection grows every selection
//! to the next syntax node around it, Shrink Selection goes back.
//!
//! Two sources, both asked off the owner thread: the syntax worker's
//! tree (for languages with a built-in grammar) and the language server's
//! `textDocument/selectionRange` where it offers it. When both answer,
//! the candidates are merged, so each step is the smallest range either
//! source knows that contains the selection. An answer for an older
//! revision or for selections that moved since is dropped; an edit or a
//! caret moved elsewhere forgets the history Shrink walks back.

use std::ops::Range;

use ide_languages::Enclosing;
use ide_languages::lsp::lsp_types;
use ide_languages::lsp::semantic::{SemanticOp, SemanticRequest};
use ide_text::{Revision, Selection, SelectionSet};

use crate::Ide;
use crate::documents::DocumentId;
use crate::semantics::Purpose;

/// Expansions kept for Shrink Selection.
pub const MAX_STEPS: usize = 64;

/// The state of structural selection, in the core's semantic state.
#[derive(Debug, Default)]
pub(crate) struct SelectionSteps {
    /// Selections before each expansion, and the document, revision and
    /// selections they lead to (Shrink only walks back from there).
    history: Vec<SelectionSet>,
    at: Option<(DocumentId, Revision, SelectionSet)>,
    pending: Option<Pending>,
}

#[derive(Debug)]
struct Pending {
    doc: DocumentId,
    revision: Revision,
    asked: SelectionSet,
    /// Candidate ranges (chars) per selection, from each source.
    syntax: Option<Vec<Vec<Range<usize>>>>,
    server: Option<Vec<Vec<Range<usize>>>>,
    waiting_syntax: bool,
    waiting_server: bool,
}

fn selections(set: &SelectionSet) -> Vec<Selection> {
    std::iter::once(set.primary)
        .chain(set.secondary.iter().copied())
        .collect()
}

/// The smallest candidate strictly containing `sel`.
fn next_range(sel: Selection, candidates: &[Range<usize>]) -> Option<Range<usize>> {
    let r = sel.range();
    candidates
        .iter()
        .filter(|c| c.start <= r.start && c.end >= r.end && **c != r)
        .min_by_key(|c| c.end - c.start)
        .cloned()
}

impl Ide {
    /// Grow every selection of `doc` to the next syntax node around it.
    /// The answer arrives in a later poll; an error says why nothing can
    /// grow (no grammar and no server ranges).
    pub fn expand_selection(&mut self, doc: DocumentId) -> Result<(), String> {
        let d = self.documents.get(&doc).ok_or("open a document first")?;
        let revision = d.revision();
        let asked = SelectionSet::new(d.selection, d.secondary_selections.clone());
        let has_syntax = d.syntax.as_ref().is_some_and(|s| s.failed.is_none());
        let ranges: Vec<Range<usize>> = selections(&asked)
            .iter()
            .map(|s| d.text.char_to_byte(s.start())..d.text.char_to_byte(s.end()))
            .collect();
        let positions: Vec<lsp_types::Position> = selections(&asked)
            .iter()
            .map(|s| {
                let p = d.text.char_to_utf16(s.start());
                lsp_types::Position::new(p.line, p.character)
            })
            .collect();
        let steps = &mut self.semantic.selection_steps;
        if steps.at.as_ref() != Some(&(doc, revision, asked.clone())) {
            steps.history.clear();
            steps.at = None;
        }
        let server = self
            .semantic_target(doc, SemanticOp::SelectionRanges)
            .ok()
            .is_some_and(|(key, _)| self.services.supports(&key, SemanticOp::SelectionRanges));
        if !has_syntax && !server {
            return Err("No structure is known for this file: it has no grammar and its language server offers no selection ranges".into());
        }
        self.semantic.selection_steps.pending = Some(Pending {
            doc,
            revision,
            asked,
            syntax: None,
            server: None,
            waiting_syntax: has_syntax,
            waiting_server: server,
        });
        if has_syntax {
            self.syntax.request_enclosing(doc.0, revision.0, ranges);
        }
        if server {
            let request = SemanticRequest::SelectionRanges { positions };
            if self.send_semantic(doc, request, Purpose::Plain).is_err()
                && let Some(p) = &mut self.semantic.selection_steps.pending
            {
                p.waiting_server = false;
            }
        }
        self.finish_expansion();
        Ok(())
    }

    /// Go back to the selections before the last expansion, if the
    /// selections are still the ones it made.
    pub fn shrink_selection(&mut self, doc: DocumentId) -> Result<(), String> {
        let d = self.documents.get(&doc).ok_or("open a document first")?;
        let now = (
            doc,
            d.revision(),
            SelectionSet::new(d.selection, d.secondary_selections.clone()),
        );
        let steps = &mut self.semantic.selection_steps;
        steps.pending = None;
        if steps.at.as_ref() != Some(&now) {
            steps.history.clear();
            steps.at = None;
            return Ok(());
        }
        let Some(previous) = steps.history.pop() else {
            return Ok(());
        };
        steps.at = Some((doc, now.1, previous.clone()));
        self.set_selections(doc, previous);
        Ok(())
    }

    /// The syntax worker's enclosing nodes for a document.
    pub(crate) fn selection_syntax_answer(&mut self, doc: DocumentId, answer: Enclosing) {
        let Some(d) = self.documents.get(&doc) else {
            return;
        };
        let Some(p) = &mut self.semantic.selection_steps.pending else {
            return;
        };
        if p.doc != doc || p.revision.0 != answer.revision || d.revision() != p.revision {
            return;
        }
        let text = &d.text;
        p.syntax = Some(
            answer
                .chains
                .iter()
                .map(|chain| {
                    chain
                        .iter()
                        .map(|r| text.byte_to_char(r.start)..text.byte_to_char(r.end))
                        .collect()
                })
                .collect(),
        );
        p.waiting_syntax = false;
        self.finish_expansion();
    }

    /// The server's selection ranges (`None`: it failed or refused).
    pub(crate) fn selection_server_answer(
        &mut self,
        doc: DocumentId,
        revision: Revision,
        chains: Option<Vec<Vec<lsp_types::Range>>>,
    ) {
        let Some(d) = self.documents.get(&doc) else {
            return;
        };
        let Some(p) = &mut self.semantic.selection_steps.pending else {
            return;
        };
        if p.doc != doc || p.revision != revision || d.revision() != revision {
            return;
        }
        let text = &d.text;
        let at = |pos: lsp_types::Position| {
            text.checked_utf16_to_char(ide_text::Utf16Position {
                line: pos.line,
                character: pos.character,
            })
        };
        p.server = chains.map(|chains| {
            chains
                .iter()
                .map(|chain| {
                    chain
                        .iter()
                        .filter_map(|r| Some(at(r.start)?..at(r.end)?))
                        .collect()
                })
                .collect()
        });
        p.waiting_server = false;
        self.finish_expansion();
    }

    /// Apply the expansion once every source asked has answered.
    fn finish_expansion(&mut self) {
        let steps = &mut self.semantic.selection_steps;
        let Some(p) = &steps.pending else {
            return;
        };
        if p.waiting_syntax || p.waiting_server {
            return;
        }
        let p = steps.pending.take().expect("checked");
        let Some(d) = self.documents.get(&p.doc) else {
            return;
        };
        let current = SelectionSet::new(d.selection, d.secondary_selections.clone());
        if d.revision() != p.revision || current != p.asked {
            return; // moved or edited meanwhile
        }
        let sels = selections(&p.asked);
        let grown: Vec<Selection> = sels
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let mut candidates: Vec<Range<usize>> = Vec::new();
                for source in [&p.syntax, &p.server].into_iter().flatten() {
                    candidates.extend(source.get(i).into_iter().flatten().cloned());
                }
                next_range(*s, &candidates).map_or(*s, |r| Selection::new(r.start, r.end))
            })
            .collect();
        if grown == sels {
            return; // nothing larger: the whole document already
        }
        let next = SelectionSet::new(grown[0], grown[1..].to_vec());
        let steps = &mut self.semantic.selection_steps;
        steps.history.push(p.asked);
        if steps.history.len() > MAX_STEPS {
            steps.history.remove(0);
        }
        steps.at = Some((p.doc, p.revision, next.clone()));
        self.set_selections(p.doc, next.clone());
        // `set_selections` normalises; remember what it kept.
        if let Some(d) = self.documents.get(&p.doc) {
            let kept = SelectionSet::new(d.selection, d.secondary_selections.clone());
            self.semantic.selection_steps.at = Some((p.doc, p.revision, kept));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_range_is_the_smallest_strictly_larger_one() {
        let candidates = [0..20, 4..9, 4..6, 2..12];
        assert_eq!(next_range(Selection::new(4, 6), &candidates), Some(4..9));
        assert_eq!(next_range(Selection::caret(5), &candidates), Some(4..6));
        assert_eq!(next_range(Selection::new(0, 20), &candidates), None);
        assert_eq!(next_range(Selection::new(3, 10), &candidates), Some(2..12));
    }
}
