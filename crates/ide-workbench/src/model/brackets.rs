//! Bracket matching for the native editor (NF-013), as the WebView
//! editor's CodeMirror `bracketMatching()`: a bracket next to the caret
//! (the one after it first, then the one before) and its partner are
//! marked; a bracket without a partner within reach is marked as
//! unmatched. Brackets inside strings and comments (the core's syntax
//! spans) do not count.

use std::ops::Range;

use ide_core::Ide;
use ide_core::documents::DocumentId;
use ide_core::languages::HighlightClass;

/// Characters scanned for a partner (CodeMirror's `maxScanDistance`).
pub const MAX_SCAN: usize = 10_000;

/// A bracket at the caret and its partner, as char offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BracketMatch {
    pub at: usize,
    /// `None`: no partner within [`MAX_SCAN`] characters, or a partner of
    /// the wrong kind.
    pub other: Option<usize>,
}

fn partner(c: char) -> Option<(char, bool)> {
    Some(match c {
        '(' => (')', true),
        '[' => (']', true),
        '{' => ('}', true),
        ')' => ('(', false),
        ']' => ('[', false),
        '}' => ('{', false),
        _ => return None,
    })
}

/// The bracket match at `caret` (a char offset) in document `id`.
pub fn at_caret(ide: &Ide, id: DocumentId, caret: usize) -> Option<BracketMatch> {
    let rope = ide.document(id)?.text.rope();
    let len = rope.len_chars();
    let caret = caret.min(len);
    let from = caret.saturating_sub(MAX_SCAN);
    let to = (caret + MAX_SCAN).min(len);
    // Most carets are not next to a bracket (typing, moving): those ask
    // the core for no syntax at all. The spans of the scanned range are
    // read once, when a bracket is found.
    let candidates = [Some(caret), caret.checked_sub(1)];
    if !candidates
        .into_iter()
        .flatten()
        .any(|at| at < len && partner(rope.char(at)).is_some())
    {
        return None;
    }
    let lines = rope.char_to_line(from)..rope.char_to_line(to) + 1;
    let mut skip: Vec<Range<usize>> = ide
        .syntax_spans(id, lines)
        .into_iter()
        .filter(|(_, c)| {
            matches!(
                c,
                HighlightClass::String | HighlightClass::Comment | HighlightClass::Escape
            )
        })
        .map(|(r, _)| r)
        .collect();
    skip.sort_by_key(|r| r.start);
    let skipped = |i: usize| {
        let k = skip.partition_point(|r| r.end <= i);
        skip.get(k).is_some_and(|r| r.start <= i)
    };
    // The bracket after the caret first, then the one before it.
    for at in candidates.into_iter().flatten() {
        if at >= len || skipped(at) {
            continue;
        }
        let ch = rope.char(at);
        let Some((want, forward)) = partner(ch) else {
            continue;
        };
        let mut depth = 0usize;
        let mut other = None;
        if forward {
            for (i, c) in rope
                .chars_at(at + 1)
                .enumerate()
                .take(to.saturating_sub(at + 1))
            {
                let i = at + 1 + i;
                if skipped(i) {
                    continue;
                }
                match partner(c) {
                    Some((_, true)) => depth += 1,
                    Some(_) if depth > 0 => depth -= 1,
                    Some(_) => {
                        other = (c == want).then_some(i);
                        break;
                    }
                    None => {}
                }
            }
        } else {
            let mut chars = rope.chars_at(at);
            let mut i = at;
            while i > from {
                let Some(c) = chars.prev() else { break };
                i -= 1;
                if skipped(i) {
                    continue;
                }
                match partner(c) {
                    Some((_, false)) => depth += 1,
                    Some(_) if depth > 0 => depth -= 1,
                    Some(_) => {
                        other = (c == want).then_some(i);
                        break;
                    }
                    None => {}
                }
            }
        }
        return Some(BracketMatch { at, other });
    }
    None
}
