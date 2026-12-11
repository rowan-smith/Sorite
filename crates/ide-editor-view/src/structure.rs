//! Line structure read from the text: indentation, the lines an indented
//! block folds, and indentation guide levels. The WebView editor's rules
//! (`folding.ts`, `guides.ts`), on the view's [`Source`], bounded.

use crate::Source;

/// Lines scanned below a line to find the end of its indented block
/// (the WebView editor's `MAX_SCAN_LINES`).
pub const MAX_FOLD_SCAN: usize = 5000;

/// Bytes of a line read to measure its indentation.
const INDENT_READ: usize = 1024;

/// The indentation of `line` in columns (tabs to the next multiple of
/// `tab`), or `None` for a blank line (only spaces and tabs).
pub fn indent_of(src: &dyn Source, line: usize, tab: usize) -> Option<usize> {
    let tab = tab.max(1);
    let len = src.line_len(line);
    let mut text = String::new();
    src.read(
        line,
        0..src.floor_boundary(line, len.min(INDENT_READ)),
        &mut text,
    );
    let mut col = 0;
    for ch in text.chars() {
        match ch {
            ' ' => col += 1,
            '\t' => col += tab - (col % tab),
            _ => return Some(col),
        }
    }
    // Indentation longer than the read: treat as indented that far.
    (len > INDENT_READ).then_some(col)
}

/// The last line of the block that `line` folds by indentation: the
/// following lines indented deeper than it (blank lines inside count,
/// trailing ones do not). `None` when nothing is deeper.
pub fn indent_fold_end(src: &dyn Source, line: usize, tab: usize) -> Option<usize> {
    let base = indent_of(src, line, tab)?;
    let mut end = line;
    let lines = src.len_lines();
    for n in line + 1..lines.min(line + 1 + MAX_FOLD_SCAN) {
        match indent_of(src, n, tab) {
            None => continue,
            Some(indent) if indent <= base => break,
            Some(_) => end = n,
        }
    }
    (end > line).then_some(end)
}

/// Headers pinned by sticky scroll at most (the WebView's `MAX_STICKY`).
pub const MAX_STICKY: usize = 5;

/// Lines looked at above the top line for its enclosing scopes.
pub const MAX_STICKY_SCAN: usize = 500;

/// The header lines of the indented scopes enclosing line `top`,
/// outermost first, at most `max` (the innermost kept): each line above
/// with less indentation than the scope inside it. A blank top line takes
/// the indentation of the next line with text. The WebView editor's
/// `stickyLines` without an outline.
pub fn sticky_lines(src: &dyn Source, top: usize, tab: usize, max: usize) -> Vec<usize> {
    if top == 0 || top >= src.len_lines() {
        return Vec::new();
    }
    let mut indent = (top..src.len_lines().min(top + 51))
        .find_map(|l| indent_of(src, l, tab))
        .unwrap_or(usize::MAX);
    let mut out = Vec::new();
    let mut n = top;
    while n > top.saturating_sub(MAX_STICKY_SCAN) && n > 0 && indent > 0 {
        n -= 1;
        if let Some(i) = indent_of(src, n, tab)
            && i < indent
        {
            out.push(n);
            indent = i;
        }
    }
    out.reverse();
    let skip = out.len().saturating_sub(max);
    out.split_off(skip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Lines;

    #[test]
    fn indented_blocks_fold_to_their_last_deeper_line() {
        let src = Lines::new("fn a() {\n    one\n\n    two\n}\n\nfn b() {}");
        assert_eq!(indent_fold_end(&src, 0, 4), Some(3));
        assert_eq!(indent_fold_end(&src, 1, 4), None);
        assert_eq!(
            indent_fold_end(&src, 2, 4),
            None,
            "blank lines fold nothing"
        );
        assert_eq!(indent_fold_end(&src, 6, 4), None);
        let tabs = Lines::new("a:\n\tb\n\t\tc\nd");
        assert_eq!(indent_fold_end(&tabs, 0, 4), Some(2));
        assert_eq!(indent_fold_end(&tabs, 1, 4), Some(2));
        assert_eq!(indent_of(&tabs, 2, 4), Some(8));
    }

    #[test]
    fn sticky_headers_are_the_enclosing_scopes() {
        let src = Lines::new("mod m {\n    fn f() {\n        a;\n\n        b;\n    }\n}");
        assert_eq!(sticky_lines(&src, 4, 4, MAX_STICKY), vec![0, 1]);
        assert_eq!(
            sticky_lines(&src, 3, 4, MAX_STICKY),
            vec![0, 1],
            "blank: next line's scope"
        );
        assert_eq!(sticky_lines(&src, 5, 4, MAX_STICKY), vec![0]);
        assert_eq!(sticky_lines(&src, 4, 4, 1), vec![1], "innermost kept");
        assert!(sticky_lines(&src, 0, 4, MAX_STICKY).is_empty());
    }
}
