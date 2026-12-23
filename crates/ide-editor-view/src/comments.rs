//! Comment toggling (P4-023): line comments on the lines of every
//! selection, block comments around each selection, with the tokens the
//! document's language declares.
//!
//! Like the line operations, a toggle is computed from the text the view
//! reads through [`Source`] and handed to the host as one
//! [`Intent::Replace`], so it is one transaction and one undo step. Every
//! change stays within one line, so line terminators are never touched.

use crate::{Change, Intent, Pos, Sel, Source};

/// The comment tokens of a language (`//` and `/* */` for Rust).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommentTokens {
    pub line: Option<String>,
    pub block: Option<(String, String)>,
}

/// Which toggle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentKind {
    /// Comment or uncomment the lines of every selection.
    Line,
    /// Wrap each selection in a block comment, or unwrap it.
    Block,
}

/// One change inside a line: `remove` bytes at `byte` replaced by
/// `insert`. `push` moves a position exactly at `byte` past an insertion
/// (an opening token), otherwise it stays before it (a closing token).
#[derive(Debug, Clone)]
struct Edit {
    line: usize,
    byte: usize,
    remove: usize,
    insert: String,
    push: bool,
}

/// The lines `from..=to` touched by each selection, merged where they
/// overlap or touch. A selection ending at the start of a line leaves
/// that line out, as the line operations do.
fn line_blocks(sels: &[Sel]) -> Vec<(usize, usize)> {
    let mut spans: Vec<(usize, usize)> = sels
        .iter()
        .map(|s| {
            let from = s.start().line;
            let mut to = s.end().line;
            if !s.is_empty() && s.end().byte == 0 && to > from {
                to -= 1;
            }
            (from, to)
        })
        .collect();
    spans.sort_unstable();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (from, to) in spans {
        match out.last_mut() {
            Some(last) if from <= last.1 + 1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

fn line_text(src: &dyn Source, line: usize) -> String {
    let mut out = String::new();
    src.read(line, 0..src.line_len(line), &mut out);
    out
}

fn indent_of(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t']).len()
}

/// Toggle comments over `sels` (primary first). `None` when the language
/// has no token for the toggle or nothing would change.
pub fn comment_op(
    src: &dyn Source,
    sels: &[Sel],
    tokens: &CommentTokens,
    kind: CommentKind,
) -> Option<Intent> {
    if sels.is_empty() || src.len_lines() == 0 {
        return None;
    }
    let edits = match (kind, &tokens.line, &tokens.block) {
        (CommentKind::Line, Some(token), _) => line_edits(src, sels, token),
        // A language without line comments comments each line block with
        // its block tokens instead, as other editors do.
        (CommentKind::Line, None, Some((open, close))) => {
            let blocks: Vec<Sel> = line_blocks(sels)
                .into_iter()
                .map(|(from, to)| Sel::new(Pos::new(from, 0), Pos::new(to, src.line_len(to))))
                .collect();
            block_edits(src, &blocks, open, close, true)
        }
        (CommentKind::Block, _, Some((open, close))) => block_edits(src, sels, open, close, false),
        _ => return None,
    }?;
    if edits.is_empty() {
        return None;
    }
    let changes = edits
        .iter()
        .map(|e| Change {
            start: Pos::new(e.line, e.byte),
            end: Pos::new(e.line, e.byte + e.remove),
            text: e.insert.clone(),
        })
        .collect();
    let empty_open = match (kind, &tokens.block) {
        (CommentKind::Block, Some((open, _))) => Some(open.as_str()),
        _ => None,
    };
    let selections = sels
        .iter()
        .map(|s| match empty_open {
            // An empty selection's caret goes inside its new comment.
            Some(open) if s.is_empty() => Sel::caret(empty_block_caret(map(s.head, &edits), open)),
            _ => Sel {
                anchor: map(s.anchor, &edits),
                head: map(s.head, &edits),
                upstream: s.upstream,
            },
        })
        .collect();
    Some(Intent::Replace {
        changes,
        selections,
    })
}

/// Where `pos` is after `edits` (each within one line, ascending).
fn map(pos: Pos, edits: &[Edit]) -> Pos {
    let mut byte = pos.byte;
    let mut shift: isize = 0;
    for e in edits.iter().filter(|e| e.line == pos.line) {
        let end = e.byte + e.remove;
        let moved = if pos.byte > end || (pos.byte == end && (e.remove > 0 || e.push)) {
            Some(pos.byte as isize - e.remove as isize + e.insert.len() as isize)
        } else if pos.byte > e.byte {
            // Inside removed text: to where it was.
            Some(e.byte as isize)
        } else {
            None
        };
        if let Some(to) = moved {
            byte = (to + shift) as usize;
        }
        shift += e.insert.len() as isize - e.remove as isize;
    }
    Pos::new(pos.line, byte)
}

/// Line comments: if every non-blank line of the selections starts with
/// the token (after its indentation), remove it and one space after it;
/// otherwise add the token and a space at each block's least indentation.
fn line_edits(src: &dyn Source, sels: &[Sel], token: &str) -> Option<Vec<Edit>> {
    let blocks = line_blocks(sels);
    let mut lines: Vec<(usize, String)> = Vec::new();
    for &(from, to) in &blocks {
        for line in from..=to.min(src.len_lines() - 1) {
            lines.push((line, line_text(src, line)));
        }
    }
    let filled: Vec<&(usize, String)> =
        lines.iter().filter(|(_, t)| !t.trim().is_empty()).collect();
    let commented = !filled.is_empty()
        && filled
            .iter()
            .all(|(_, t)| t.trim_start().starts_with(token));
    let mut edits = Vec::new();
    if commented {
        for (line, text) in filled {
            let at = indent_of(text);
            let after = &text[at + token.len()..];
            let remove = token.len() + usize::from(after.starts_with(' '));
            edits.push(Edit {
                line: *line,
                byte: at,
                remove,
                insert: String::new(),
                push: false,
            });
        }
        return Some(edits);
    }
    for &(from, to) in &blocks {
        let block: Vec<&(usize, String)> = lines
            .iter()
            .filter(|(l, t)| (from..=to).contains(l) && !t.trim().is_empty())
            .collect();
        if block.is_empty() {
            // Only blank lines: comment the first, at its end, so the
            // caret can carry on typing the comment.
            let line = from;
            edits.push(Edit {
                line,
                byte: src.line_len(line),
                remove: 0,
                insert: format!("{token} "),
                push: true,
            });
            continue;
        }
        let column = block.iter().map(|(_, t)| indent_of(t)).min().unwrap_or(0);
        for (line, _) in block {
            edits.push(Edit {
                line: *line,
                byte: column,
                remove: 0,
                insert: format!("{token} "),
                push: true,
            });
        }
    }
    Some(edits)
}

/// The text between `start` and `end`, with the byte offset each of its
/// lines starts at.
fn read_span(src: &dyn Source, start: Pos, end: Pos) -> (String, Vec<(usize, usize)>) {
    let mut text = String::new();
    let mut starts = Vec::new();
    for line in start.line..=end.line {
        let from = if line == start.line { start.byte } else { 0 };
        let to = if line == end.line {
            end.byte
        } else {
            src.line_len(line)
        };
        starts.push((text.len(), line));
        src.read(line, from..to.max(from), &mut text);
        if line < end.line {
            text.push_str(src.line_break(line));
        }
    }
    (text, starts)
}

/// The position of byte `offset` of a span read by [`read_span`].
fn span_pos(start: Pos, starts: &[(usize, usize)], offset: usize) -> Pos {
    let (at, line) = starts
        .iter()
        .rev()
        .find(|(at, _)| *at <= offset)
        .copied()
        .unwrap_or((0, start.line));
    let base = if line == start.line { start.byte } else { 0 };
    Pos::new(line, base + offset - at)
}

/// Block comments: unwrap a selection whose text (ignoring surrounding
/// whitespace) is one comment, or that sits right inside one; wrap it
/// otherwise. An empty selection gets an empty comment around the caret.
/// With `whole_lines` the selections are whole line blocks, wrapped
/// from their first non-blank character.
fn block_edits(
    src: &dyn Source,
    sels: &[Sel],
    open: &str,
    close: &str,
    whole_lines: bool,
) -> Option<Vec<Edit>> {
    let mut order: Vec<Sel> = sels.to_vec();
    order.sort_by_key(|s| s.start());
    let mut edits = Vec::new();
    for s in order {
        let (start, end) = (s.start(), s.end());
        if s.is_empty() {
            edits.push(Edit {
                line: start.line,
                byte: start.byte,
                remove: 0,
                insert: format!("{open}  {close}"),
                push: false,
            });
            // The caret goes between the spaces.
            continue;
        }
        let (text, starts) = read_span(src, start, end);
        let lead = text.len() - text.trim_start().len();
        let trail = text.len() - text.trim_end().len();
        let inner = text.trim();
        if inner.len() >= open.len() + close.len()
            && inner.starts_with(open)
            && inner.ends_with(close)
        {
            let open_at = span_pos(start, &starts, lead);
            let close_end = text.len() - trail;
            let body = &inner[open.len()..inner.len() - close.len()];
            let open_len = open.len() + usize::from(body.starts_with(' '));
            let close_len = close.len() + usize::from(body.len() > 1 && body.ends_with(' '));
            let close_at = span_pos(start, &starts, close_end - close_len);
            edits.push(Edit {
                line: open_at.line,
                byte: open_at.byte,
                remove: open_len,
                insert: String::new(),
                push: false,
            });
            edits.push(Edit {
                line: close_at.line,
                byte: close_at.byte,
                remove: close_len,
                insert: String::new(),
                push: false,
            });
            continue;
        }
        // Right inside a comment: the tokens just outside the selection.
        let before = line_text(src, start.line);
        let after = line_text(src, end.line);
        let head = &before[..start.byte];
        let tail = &after[end.byte..];
        let head_trim = head.trim_end_matches(' ');
        let tail_trim = tail.trim_start_matches(' ');
        if !whole_lines && head_trim.ends_with(open) && tail_trim.starts_with(close) {
            let open_at = head_trim.len() - open.len();
            let close_at = end.byte + (tail.len() - tail_trim.len());
            edits.push(Edit {
                line: start.line,
                byte: open_at,
                remove: start.byte - open_at,
                insert: String::new(),
                push: false,
            });
            edits.push(Edit {
                line: end.line,
                byte: end.byte,
                remove: close_at + close.len() - end.byte,
                insert: String::new(),
                push: false,
            });
            continue;
        }
        let open_at = span_pos(start, &starts, if whole_lines { lead } else { 0 });
        let close_at = span_pos(
            start,
            &starts,
            if whole_lines {
                text.len() - trail
            } else {
                text.len()
            },
        );
        edits.push(Edit {
            line: open_at.line,
            byte: open_at.byte,
            remove: 0,
            insert: format!("{open} "),
            push: true,
        });
        edits.push(Edit {
            line: close_at.line,
            byte: close_at.byte,
            remove: 0,
            insert: format!(" {close}"),
            push: false,
        });
    }
    edits.sort_by_key(|e| (e.line, e.byte));
    for pair in edits.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if a.line == b.line && b.byte < a.byte + a.remove {
            return None; // overlapping selections: leave the text alone
        }
    }
    Some(edits)
}

/// The caret inside an empty block comment just inserted at `at`.
fn empty_block_caret(at: Pos, open: &str) -> Pos {
    Pos::new(at.line, at.byte + open.len() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Lines;

    fn rust() -> CommentTokens {
        CommentTokens {
            line: Some("//".into()),
            block: Some(("/*".into(), "*/".into())),
        }
    }

    fn run(
        text: &str,
        sels: &[Sel],
        tokens: &CommentTokens,
        kind: CommentKind,
    ) -> (String, Vec<Sel>) {
        let mut src = Lines::new(text);
        match comment_op(&src, sels, tokens, kind) {
            Some(Intent::Replace {
                changes,
                selections,
            }) => {
                src.apply(&changes);
                (src.text(), selections)
            }
            None => (src.text(), sels.to_vec()),
            Some(other) => panic!("unexpected {other:?}"),
        }
    }

    fn caret(line: usize, byte: usize) -> Sel {
        Sel::caret(Pos::new(line, byte))
    }

    fn sel(a: (usize, usize), b: (usize, usize)) -> Sel {
        Sel::new(Pos::new(a.0, a.1), Pos::new(b.0, b.1))
    }

    #[test]
    fn line_comments_go_at_the_least_indentation_and_come_off_again() {
        let text = "fn f() {\n    let a = 1;\n\n        let b = 2;\n}";
        let all = sel((1, 0), (3, 18));
        let (t, s) = run(text, &[all], &rust(), CommentKind::Line);
        assert_eq!(
            t, "fn f() {\n    // let a = 1;\n\n    //     let b = 2;\n}",
            "blank lines stay blank"
        );
        assert_eq!(s, [sel((1, 0), (3, 21))]);
        let (back, s) = run(&t, &s, &rust(), CommentKind::Line);
        assert_eq!(back, text);
        assert_eq!(s, [all]);
    }

    #[test]
    fn a_partly_commented_block_is_commented_further() {
        let text = "// a\nb";
        let (t, _) = run(text, &[sel((0, 0), (1, 1))], &rust(), CommentKind::Line);
        assert_eq!(t, "// // a\n// b");
    }

    #[test]
    fn the_caret_follows_its_text() {
        let (t, s) = run("    x", &[caret(0, 5)], &rust(), CommentKind::Line);
        assert_eq!(t, "    // x");
        assert_eq!(s, [caret(0, 8)]);
        let (t, s) = run(&t, &s, &rust(), CommentKind::Line);
        assert_eq!(t, "    x");
        assert_eq!(s, [caret(0, 5)]);
        // A caret inside the removed token goes to where it started.
        let (_, s) = run("// x", &[caret(0, 1)], &rust(), CommentKind::Line);
        assert_eq!(s, [caret(0, 0)]);
    }

    #[test]
    fn several_carets_and_crlf_lines() {
        let text = "a\r\nb\r\nc";
        let (t, s) = run(
            text,
            &[caret(0, 0), caret(2, 1)],
            &rust(),
            CommentKind::Line,
        );
        assert_eq!(t, "// a\r\nb\r\n// c", "terminators kept");
        assert_eq!(s, [caret(0, 3), caret(2, 4)]);
    }

    #[test]
    fn block_comments_wrap_and_unwrap_a_selection() {
        let (t, s) = run(
            "let x = a + b;",
            &[sel((0, 8), (0, 13))],
            &rust(),
            CommentKind::Block,
        );
        assert_eq!(t, "let x = /* a + b */;");
        assert_eq!(
            s,
            [sel((0, 11), (0, 16))],
            "the original text stays selected"
        );
        // Unwrapped from inside...
        let (u, s2) = run(&t, &s, &rust(), CommentKind::Block);
        assert_eq!(u, "let x = a + b;");
        assert_eq!(s2, [sel((0, 8), (0, 13))]);
        // ...or with the tokens selected.
        let (u, _) = run(&t, &[sel((0, 8), (0, 19))], &rust(), CommentKind::Block);
        assert_eq!(u, "let x = a + b;");
    }

    #[test]
    fn a_block_comment_over_several_lines_and_an_empty_one() {
        let (t, _) = run("a\nb", &[sel((0, 0), (1, 1))], &rust(), CommentKind::Block);
        assert_eq!(t, "/* a\nb */");
        let (u, _) = run(&t, &[sel((0, 0), (1, 4))], &rust(), CommentKind::Block);
        assert_eq!(u, "a\nb");
        let (t, s) = run("f()", &[caret(0, 2)], &rust(), CommentKind::Block);
        assert_eq!(t, "f(/*  */)");
        assert_eq!(s, [caret(0, 5)], "the caret goes inside");
    }

    #[test]
    fn languages_without_a_token_fall_back_or_do_nothing() {
        let block_only = CommentTokens {
            line: None,
            block: Some(("<!--".into(), "-->".into())),
        };
        let (t, _) = run("  <p>x</p>", &[caret(0, 3)], &block_only, CommentKind::Line);
        assert_eq!(t, "  <!-- <p>x</p> -->");
        let (u, _) = run(&t, &[caret(0, 3)], &block_only, CommentKind::Line);
        assert_eq!(u, "  <p>x</p>");
        let line_only = CommentTokens {
            line: Some("#".into()),
            block: None,
        };
        let (t, _) = run("x", &[sel((0, 0), (0, 1))], &line_only, CommentKind::Block);
        assert_eq!(t, "x", "no block token: nothing changes");
        assert!(
            comment_op(
                &Lines::new("x"),
                &[caret(0, 0)],
                &CommentTokens::default(),
                CommentKind::Line
            )
            .is_none()
        );
    }
}
