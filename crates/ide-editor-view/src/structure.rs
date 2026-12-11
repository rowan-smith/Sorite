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
}
