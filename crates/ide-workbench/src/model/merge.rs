//! The three-way merge pane (NF-019): which conflict block the caret is
//! in, moving between blocks, the side lines that match a block, why a
//! file cannot be marked resolved yet, and a read-only source for one side
//! with the current block's lines marked. The core owns the sessions, the
//! sides, the blocks of the result and every edit; this is the WebView's
//! `mergeModel.ts`, ported with its tests.

use std::ops::Range;
use std::path::Path;

use ide_core::vcs::merge::{MergeBlock, MergeSide, MergeView};
use ide_editor_view::{LineDeco, LineMarks, Rgba, Source};
use ide_vcs::merge::Role;

/// The block containing 0-based `line`, else the next one after it, else
/// the last; `None` without blocks.
pub fn current_block(blocks: &[MergeBlock], line: usize) -> Option<usize> {
    if blocks.is_empty() {
        return None;
    }
    blocks
        .iter()
        .position(|b| b.lines.contains(&line))
        .or_else(|| blocks.iter().position(|b| b.lines.start > line))
        .or(Some(blocks.len() - 1))
}

/// The block to move to from `line`, forward or back (wrapping); `None`
/// without blocks.
pub fn step_block(blocks: &[MergeBlock], line: usize, forward: bool) -> Option<usize> {
    if blocks.is_empty() {
        return None;
    }
    if forward {
        return blocks.iter().position(|b| b.lines.start > line).or(Some(0));
    }
    blocks
        .iter()
        .rposition(|b| b.lines.end <= line)
        .or(Some(blocks.len() - 1))
}

/// The 0-based lines of `role` that block `index` came from, while the
/// blocks still match the automatic merge's conflicts one to one.
pub fn side_range(merge: &MergeView, index: Option<usize>, role: Role) -> Option<Range<usize>> {
    let index = index?;
    if merge.regions.len() != merge.blocks.len() {
        return None;
    }
    let r = merge.regions.get(index)?;
    Some(match role {
        Role::Base => r.base.clone(),
        Role::Ours => r.ours.clone(),
        Role::Theirs => r.theirs.clone(),
    })
}

/// Why Mark Resolved is not possible yet, or `None` when it is.
pub fn resolve_blocker(merge: &MergeView, dirty: bool) -> Option<String> {
    if merge.resolving {
        return Some("Marking it resolved…".into());
    }
    if merge.doc.is_none() {
        return Some("Open the file to review the result".into());
    }
    if let Some(first) = merge.unresolved.first() {
        let n = merge.unresolved.len();
        return Some(format!(
            "{n} conflict marker line{} left (line {})",
            if n == 1 { "" } else { "s" },
            first + 1
        ));
    }
    if dirty {
        return Some("Save the result first".into());
    }
    None
}

/// "Merge · Modified by both · src/a.rs" (the path inside the repository).
pub fn title(merge: &MergeView) -> String {
    let path = merge
        .path
        .strip_prefix(&merge.repo_root)
        .unwrap_or(&merge.path);
    format!(
        "{} · {} · {}",
        merge.operation.label,
        merge.kind.label,
        path.to_string_lossy()
    )
}

/// "Conflict 2 of 3", or what is left.
pub fn block_counter(merge: &MergeView, index: Option<usize>) -> String {
    let n = merge.blocks.len();
    match index {
        _ if n == 0 && merge.unresolved.is_empty() => "No conflicts left".into(),
        _ if n == 0 => "Conflict markers left".into(),
        Some(i) => format!("Conflict {} of {n}", i + 1),
        None => format!("{n} conflicts"),
    }
}

/// Words for a side's role.
pub fn role_words(role: Role) -> &'static str {
    match role {
        Role::Base => "Base",
        Role::Ours => "Ours",
        Role::Theirs => "Theirs",
    }
}

/// The sides in the order the pane shows them: ours, base, theirs.
pub fn shown_sides(merge: &MergeView) -> Vec<&MergeSide> {
    [Role::Ours, Role::Base, Role::Theirs]
        .iter()
        .filter_map(|r| merge.sides.iter().find(|s| s.role == *r))
        .collect()
}

/// The accessible name of a side's text.
pub fn side_name(side: &MergeSide, file: &Path) -> String {
    format!(
        "{} side: {}, {} (read-only)",
        role_words(side.role),
        side.label,
        file.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    )
}

/// One side of a merge, read-only, numbered, with the lines of the
/// current block marked.
#[derive(Debug)]
pub struct SideSource {
    lines: Vec<String>,
    /// Bytes of the number before each line's text.
    prefix: usize,
    marked: Range<usize>,
    number: Rgba,
    mark: Rgba,
    revision: u64,
}

impl SideSource {
    pub fn new(text: &str, number: Rgba, mark: Rgba, revision: u64) -> Self {
        let mut raw: Vec<&str> = text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        if text.ends_with('\n') {
            raw.pop();
        }
        let width = raw.len().max(1).to_string().len();
        let lines = raw
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{:>width$}  {l}", i + 1))
            .collect();
        Self {
            lines,
            prefix: width + 2,
            marked: 0..0,
            number,
            mark,
            revision,
        }
    }

    /// Mark `lines` (0-based) as the current block's; a change is a new
    /// revision so the view repaints.
    pub fn mark(&mut self, lines: Range<usize>) {
        if self.marked != lines {
            self.marked = lines;
            self.revision += 1;
        }
    }

    pub fn marked(&self) -> Range<usize> {
        self.marked.clone()
    }

    pub fn line(&self, line: usize) -> &str {
        self.lines.get(line).map_or("", String::as_str)
    }
}

impl Source for SideSource {
    fn revision(&self) -> u64 {
        self.revision
    }
    fn len_lines(&self) -> usize {
        self.lines.len().max(1)
    }
    fn line_len(&self, line: usize) -> usize {
        self.line(line).len()
    }
    fn floor_boundary(&self, line: usize, byte: usize) -> usize {
        let text = self.line(line);
        let mut b = byte.min(text.len());
        while !text.is_char_boundary(b) {
            b -= 1;
        }
        b
    }
    fn read(&self, line: usize, range: Range<usize>, out: &mut String) {
        if let Some(s) = self.line(line).get(range) {
            out.push_str(s);
        }
    }
    fn decorate(&self, line: usize, range: Range<usize>, out: &mut LineDeco) {
        let end = self.prefix.min(self.line_len(line));
        if range.start < end {
            out.spans.push((0..end, self.number));
        }
    }
    fn marks(&self, line: usize, out: &mut LineMarks) {
        // An empty range (lines added only on the other sides) marks the
        // line it sits before.
        let shown = if self.marked.is_empty() && self.marked.start > 0 {
            self.marked.start - 1..self.marked.start
        } else {
            self.marked.clone()
        };
        if shown.contains(&line) {
            out.background = Some(self.mark);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use ide_core::vcs::merge::SideRanges;
    use ide_vcs::Label;

    use super::*;

    thread_local! {
        /// A real document id (ids are the core's to make).
        static DOC: ide_core::documents::DocumentId = {
            let dir = tempfile::tempdir().unwrap();
            let mut ide = ide_core::Ide::new(ide_core::IdeOptions::new(
                ide_core::config::ConfigPaths::at(dir.path().join("config")),
            ));
            ide.new_untitled()
        };
    }

    fn block(from: usize, to: usize) -> MergeBlock {
        MergeBlock {
            lines: from..to,
            ours_label: "main".into(),
            theirs_label: "topic".into(),
            has_base: false,
        }
    }

    fn merge() -> MergeView {
        MergeView {
            path: PathBuf::from("/r/src/a.txt"),
            provider: "git".into(),
            repo_root: PathBuf::from("/r"),
            operation: Label::new("git.merge", "Merge"),
            kind: Label::new("git.both-modified", "Modified by both"),
            sides: Vec::new(),
            textual: true,
            regions: vec![
                SideRanges {
                    base: 1..2,
                    ours: 1..2,
                    theirs: 1..3,
                },
                SideRanges {
                    base: 8..9,
                    ours: 8..9,
                    theirs: 9..10,
                },
            ],
            automatic: Some(String::new()),
            doc: Some(DOC.with(|d| *d)),
            revision: 4,
            blocks: vec![block(2, 7), block(12, 17)],
            unresolved: vec![2, 6, 12, 16],
            resolving: false,
        }
    }

    #[test]
    fn finds_the_block_at_or_after_the_caret() {
        let blocks = merge().blocks;
        assert_eq!(current_block(&blocks, 0), Some(0));
        assert_eq!(current_block(&blocks, 4), Some(0));
        assert_eq!(current_block(&blocks, 9), Some(1));
        assert_eq!(current_block(&blocks, 30), Some(1));
        assert_eq!(current_block(&[], 3), None);
    }

    #[test]
    fn moves_between_blocks_and_wraps() {
        let blocks = merge().blocks;
        assert_eq!(step_block(&blocks, 0, true), Some(0));
        assert_eq!(step_block(&blocks, 3, true), Some(1));
        assert_eq!(step_block(&blocks, 14, true), Some(0));
        assert_eq!(step_block(&blocks, 14, false), Some(0));
        assert_eq!(step_block(&blocks, 3, false), Some(1));
        assert_eq!(step_block(&[], 3, true), None);
    }

    #[test]
    fn matches_side_lines_only_while_blocks_match_the_automatic_merge() {
        assert_eq!(side_range(&merge(), Some(1), Role::Theirs), Some(9..10));
        let one = MergeView {
            blocks: vec![block(2, 7)],
            ..merge()
        };
        assert_eq!(side_range(&one, Some(0), Role::Ours), None);
        assert_eq!(side_range(&merge(), None, Role::Ours), None);
    }

    #[test]
    fn says_why_it_cannot_be_resolved_yet() {
        assert_eq!(
            resolve_blocker(&merge(), false).as_deref(),
            Some("4 conflict marker lines left (line 3)")
        );
        let clean = MergeView {
            unresolved: Vec::new(),
            ..merge()
        };
        assert_eq!(
            resolve_blocker(&clean, true).as_deref(),
            Some("Save the result first")
        );
        let closed = MergeView {
            doc: None,
            ..clean.clone()
        };
        assert_eq!(
            resolve_blocker(&closed, false).as_deref(),
            Some("Open the file to review the result")
        );
        let resolving = MergeView {
            resolving: true,
            ..clean.clone()
        };
        assert_eq!(
            resolve_blocker(&resolving, false).as_deref(),
            Some("Marking it resolved…")
        );
        assert_eq!(resolve_blocker(&clean, false), None);
    }

    #[test]
    fn titles_and_counts() {
        assert_eq!(title(&merge()), "Merge · Modified by both · src/a.txt");
        assert_eq!(block_counter(&merge(), Some(1)), "Conflict 2 of 2");
        let none = MergeView {
            blocks: Vec::new(),
            unresolved: Vec::new(),
            ..merge()
        };
        assert_eq!(block_counter(&none, None), "No conflicts left");
        let markers = MergeView {
            blocks: Vec::new(),
            unresolved: vec![3],
            ..merge()
        };
        assert_eq!(block_counter(&markers, None), "Conflict markers left");
    }

    #[test]
    fn a_side_is_numbered_and_marks_the_current_block() {
        let rgba = |v| -> Rgba { [v, v, v, 255] };
        let mut s = SideSource::new("a\nb\nc\n", rgba(1), rgba(2), 1);
        assert_eq!(s.len_lines(), 3);
        assert_eq!(s.line(1), "2  b");
        s.mark(1..2);
        assert_eq!(s.revision(), 2);
        let mut marks = LineMarks::default();
        s.marks(1, &mut marks);
        assert_eq!(marks.background, Some(rgba(2)));
        let mut marks = LineMarks::default();
        s.marks(0, &mut marks);
        assert_eq!(marks.background, None);
        // An empty range marks the line before it.
        s.mark(2..2);
        let mut marks = LineMarks::default();
        s.marks(1, &mut marks);
        assert_eq!(marks.background, Some(rgba(2)));
    }
}
