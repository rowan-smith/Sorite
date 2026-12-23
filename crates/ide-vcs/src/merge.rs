//! Shared conflicts and three-way merge (`sorite.vcs.conflicts`).
//!
//! A provider says which files are in conflict ([`crate::Change::Conflicted`]),
//! supplies the three sides of one ([`ConflictInfo`]): the common base and
//! the two versions being combined, each labelled for the operation in
//! progress, and marks a file resolved once the person is done
//! ([`crate::VcsProvider::resolve_conflict`]). Everything in between is
//! shared and the same for every provider: the line merge ([`merge`]), the
//! conflict blocks in the editable result ([`blocks`]), taking one side,
//! the other or both for a block ([`take`]), and the check that nothing
//! unresolved is left ([`unresolved_lines`]).
//!
//! The result is the file in the working tree, edited as an ordinary
//! document (so undo, recovery and unsaved-change protection apply).
//! Conflict blocks use the common marker lines (`<<<<<<<`, `|||||||`,
//! `=======`, `>>>>>>>`); a provider that writes no markers leaves the
//! file as it is, and the core can fill it with [`render`].

use std::ops::Range;
use std::path::PathBuf;

use crate::diff::{DiffLimits, Line, Snapshot, diff_lines, split_lines};
use crate::model::{Label, VcsError};
use crate::provider::Cancel;

/// Conflict blocks looked at in one file, at most.
pub const MAX_BLOCKS: usize = 10_000;
/// Width of a conflict marker (Git's default `conflict-marker-size`).
pub const MARKER: usize = 7;

/// Which version a side is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// The common ancestor.
    Base,
    /// The version the operation applies changes to (Git: stage 2).
    Ours,
    /// The version being brought in (Git: stage 3).
    Theirs,
}

impl Role {
    pub fn id(self) -> &'static str {
        match self {
            Role::Base => "base",
            Role::Ours => "ours",
            Role::Theirs => "theirs",
        }
    }
}

/// One side of a conflict, as the provider names it for the operation in
/// progress (a rebase's "ours" is the branch being rebased onto).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictSide {
    pub role: Role,
    /// Short name (`main`, `Upstream (onto 1a2b3c4)`).
    pub label: String,
    /// A sentence for people (a commit id and subject).
    pub detail: Option<String>,
    pub content: Snapshot,
}

/// One conflicted file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictInfo {
    /// Absolute path in the working tree.
    pub path: PathBuf,
    /// What is in progress (`git.merge`, "Merge").
    pub operation: Label,
    /// How the sides disagree (`Modified by both`, `Deleted by them`).
    pub kind: Label,
    /// Base, ours, theirs (in that order). A side that does not have the
    /// file has [`crate::diff::Content::Missing`].
    pub sides: Vec<ConflictSide>,
    /// Changes whenever any side does; resolving names the token the
    /// person reviewed and is refused when it moved on.
    pub token: String,
}

impl ConflictInfo {
    pub fn side(&self, role: Role) -> Option<&ConflictSide> {
        self.sides.iter().find(|s| s.role == role)
    }

    /// Whether a line merge is meaningful: ours and theirs are text (the
    /// base may be missing when both added the file).
    pub fn textual(&self) -> bool {
        [Role::Ours, Role::Theirs].iter().all(|r| {
            self.side(*r)
                .is_some_and(|s| s.content.content.text().is_some())
        }) && self.side(Role::Base).is_none_or(|s| {
            matches!(
                s.content.content,
                crate::diff::Content::Text(_) | crate::diff::Content::Missing
            )
        })
    }
}

/// Part of a three-way merge, as line ranges of each side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Region {
    /// No side changed these lines.
    Stable { base: Range<usize> },
    /// Only ours changed them: ours is taken.
    Ours {
        base: Range<usize>,
        ours: Range<usize>,
    },
    /// Only theirs changed them: theirs is taken.
    Theirs {
        base: Range<usize>,
        theirs: Range<usize>,
    },
    /// Both changed them the same way.
    Same {
        base: Range<usize>,
        ours: Range<usize>,
        theirs: Range<usize>,
    },
    /// Both changed them differently.
    Conflict {
        base: Range<usize>,
        ours: Range<usize>,
        theirs: Range<usize>,
    },
}

impl Region {
    pub fn is_conflict(&self) -> bool {
        matches!(self, Region::Conflict { .. })
    }
}

/// A three-way line merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merge {
    pub regions: Vec<Region>,
    /// False when a diff bound was reached (changes are coarser).
    pub exact: bool,
}

impl Merge {
    pub fn conflicts(&self) -> usize {
        self.regions.iter().filter(|r| r.is_conflict()).count()
    }
}

#[derive(Clone, Copy)]
struct Change {
    theirs: bool,
    base: (usize, usize),
    side: (usize, usize),
}

/// Merge `ours` and `theirs`, both derived from `base`. Changes that
/// overlap or touch are a conflict (as Git does) unless they are equal.
pub fn merge(
    base: &str,
    ours: &str,
    theirs: &str,
    limits: DiffLimits,
    cancel: &Cancel,
) -> Result<Merge, VcsError> {
    let (b, o, t) = (split_lines(base), split_lines(ours), split_lines(theirs));
    let to_ours = diff_lines(&b, &o, limits, cancel)?;
    let to_theirs = diff_lines(&b, &t, limits, cancel)?;
    let mut changes: Vec<Change> = to_ours
        .hunks
        .iter()
        .map(|h| Change {
            theirs: false,
            base: (h.old_start, h.old_end()),
            side: (h.new_start, h.new_end()),
        })
        .chain(to_theirs.hunks.iter().map(|h| Change {
            theirs: true,
            base: (h.old_start, h.old_end()),
            side: (h.new_start, h.new_end()),
        }))
        .collect();
    changes.sort_by_key(|c| (c.base.0, c.base.1, c.theirs));
    let mut regions = Vec::new();
    // Base line reached, and how far each side's line numbers run ahead
    // of the base's at that point.
    let (mut at, mut ours_shift, mut theirs_shift) = (0usize, 0isize, 0isize);
    let shifted = |line: usize, shift: isize| (line as isize + shift) as usize;
    let mut i = 0;
    while i < changes.len() {
        let start = changes[i].base.0;
        let mut end = changes[i].base.1;
        let mut j = i + 1;
        while j < changes.len() && changes[j].base.0 <= end {
            end = end.max(changes[j].base.1);
            j += 1;
        }
        if start > at {
            regions.push(Region::Stable { base: at..start });
        }
        let group = &changes[i..j];
        let side_range = |theirs: bool, shift: isize| -> (Range<usize>, isize) {
            let mine: Vec<&Change> = group.iter().filter(|c| c.theirs == theirs).collect();
            if mine.is_empty() {
                return (shifted(start, shift)..shifted(end, shift), shift);
            }
            let first = mine[0];
            let last = mine[mine.len() - 1];
            // The side's lines from the group's base start to its end,
            // through the side's own hunks.
            let from = first.side.0 - (first.base.0 - start);
            let to = last.side.1 + (end - last.base.1);
            (from..to, to as isize - end as isize)
        };
        let (ours, next_ours) = side_range(false, ours_shift);
        let (theirs, next_theirs) = side_range(true, theirs_shift);
        let has_ours = group.iter().any(|c| !c.theirs);
        let has_theirs = group.iter().any(|c| c.theirs);
        let base_range = start..end;
        regions.push(match (has_ours, has_theirs) {
            (true, false) => Region::Ours {
                base: base_range,
                ours,
            },
            (false, true) => Region::Theirs {
                base: base_range,
                theirs,
            },
            _ => {
                let same = ours.len() == theirs.len()
                    && o[ours.clone()]
                        .iter()
                        .zip(&t[theirs.clone()])
                        .all(|(a, b)| a.text == b.text);
                if same {
                    Region::Same {
                        base: base_range,
                        ours,
                        theirs,
                    }
                } else {
                    Region::Conflict {
                        base: base_range,
                        ours,
                        theirs,
                    }
                }
            }
        });
        at = end;
        ours_shift = next_ours;
        theirs_shift = next_theirs;
        i = j;
    }
    if at < b.len() {
        regions.push(Region::Stable { base: at..b.len() });
    }
    Ok(Merge {
        regions,
        exact: to_ours.exact && to_theirs.exact,
    })
}

/// Labels written on the marker lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkerLabels {
    pub ours: String,
    pub base: String,
    pub theirs: String,
}

/// The merged text: resolved regions taken, conflicts written as marker
/// blocks with the base (diff3 style).
pub fn render(
    base: &str,
    ours: &str,
    theirs: &str,
    merge: &Merge,
    labels: &MarkerLabels,
) -> String {
    let (b, o, t) = (split_lines(base), split_lines(ours), split_lines(theirs));
    let eol = if o.iter().any(|l| l.eol == "\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut out = String::with_capacity(ours.len().max(theirs.len()) + 64);
    let push = |out: &mut String, lines: &[Line<'_>]| {
        for l in lines {
            out.push_str(l.text);
            out.push_str(if l.eol.is_empty() { eol } else { l.eol });
        }
    };
    let marker = |out: &mut String, c: char, label: &str| {
        out.extend(std::iter::repeat_n(c, MARKER));
        if !label.is_empty() {
            out.push(' ');
            out.push_str(&one_line(label));
        }
        out.push_str(eol);
    };
    for region in &merge.regions {
        match region {
            Region::Stable { base } => push(&mut out, &b[base.clone()]),
            Region::Ours { ours, .. } | Region::Same { ours, .. } => {
                push(&mut out, &o[ours.clone()])
            }
            Region::Theirs { theirs, .. } => push(&mut out, &t[theirs.clone()]),
            Region::Conflict { base, ours, theirs } => {
                marker(&mut out, '<', &labels.ours);
                push(&mut out, &o[ours.clone()]);
                marker(&mut out, '|', &labels.base);
                push(&mut out, &b[base.clone()]);
                marker(&mut out, '=', "");
                push(&mut out, &t[theirs.clone()]);
                marker(&mut out, '>', &labels.theirs);
            }
        }
    }
    // Keep the last line's terminator as the merged side had it.
    let ends_open = |lines: &[Line<'_>]| lines.last().is_some_and(|l| l.eol.is_empty());
    let last_region_side = merge.regions.last().map(|r| match r {
        Region::Stable { .. } => ends_open(&b),
        Region::Ours { .. } | Region::Same { .. } => ends_open(&o),
        Region::Theirs { .. } => ends_open(&t),
        Region::Conflict { .. } => false,
    });
    if last_region_side == Some(true) && out.ends_with(eol) {
        out.truncate(out.len() - eol.len());
    }
    out
}

fn one_line(label: &str) -> String {
    label
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect()
}

/// A conflict block in a result text. Lines are 0-based; byte ranges
/// cover whole lines with their terminators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    /// The `<<<<<<<` line to the `>>>>>>>` line, inclusive.
    pub lines: Range<usize>,
    pub bytes: Range<usize>,
    pub ours_label: String,
    pub base_label: Option<String>,
    pub theirs_label: String,
    /// The text of each section (whole lines).
    pub ours: Range<usize>,
    pub base: Option<Range<usize>>,
    pub theirs: Range<usize>,
}

fn marker_kind(text: &str) -> Option<(char, &str)> {
    let c = text.chars().next()?;
    if !matches!(c, '<' | '|' | '=' | '>') {
        return None;
    }
    let run = text.chars().take_while(|x| *x == c).count();
    if run != MARKER {
        return None;
    }
    let rest = &text[MARKER..];
    match c {
        '=' if rest.trim().is_empty() => Some((c, "")),
        '=' => None,
        _ if rest.is_empty() => Some((c, "")),
        _ if rest.starts_with(' ') => Some((c, rest[1..].trim())),
        _ => None,
    }
}

/// The complete conflict blocks in `text`, in order. A block missing any
/// of its marker lines is not one (see [`unresolved_lines`]).
pub fn blocks(text: &str) -> Vec<Block> {
    let mut found = Vec::new();
    let mut offset = 0;
    struct Open {
        line: usize,
        byte: usize,
        ours_label: String,
        ours_from: usize,
        base: Option<(String, usize, usize)>,
        theirs_from: Option<(usize, usize)>,
    }
    let mut open: Option<Open> = None;
    for (n, line) in split_lines(text).iter().enumerate() {
        let start = offset;
        offset += line.text.len() + line.eol.len();
        let Some((kind, label)) = marker_kind(line.text) else {
            continue;
        };
        match (kind, open.as_mut()) {
            ('<', _) => {
                open = Some(Open {
                    line: n,
                    byte: start,
                    ours_label: label.to_owned(),
                    ours_from: offset,
                    base: None,
                    theirs_from: None,
                });
            }
            ('|', Some(o)) if o.base.is_none() && o.theirs_from.is_none() => {
                o.base = Some((label.to_owned(), start, offset));
            }
            ('=', Some(o)) if o.theirs_from.is_none() => {
                o.theirs_from = Some((start, offset));
            }
            ('>', Some(_)) => {
                let o = open.take().expect("checked");
                let Some((separator, theirs_from)) = o.theirs_from else {
                    continue;
                };
                let (ours_to, base) = match o.base {
                    Some((label, at, from)) => (at, Some((label, from..separator))),
                    None => (separator, None),
                };
                found.push(Block {
                    lines: o.line..n + 1,
                    bytes: o.byte..offset,
                    ours_label: o.ours_label,
                    base_label: base.as_ref().map(|(l, _)| l.clone()),
                    theirs_label: label.to_owned(),
                    ours: o.ours_from..ours_to,
                    base: base.map(|(_, r)| r),
                    theirs: theirs_from..start,
                });
                if found.len() >= MAX_BLOCKS {
                    break;
                }
            }
            _ => {}
        }
    }
    found
}

/// What to keep of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Take {
    Ours,
    Theirs,
    /// Ours, then theirs.
    Both,
    /// The common base (only for a block that has one).
    Base,
}

/// The text that replaces `block` (its `bytes`) when `take` is chosen.
pub fn take(text: &str, block: &Block, take: Take) -> Result<String, VcsError> {
    let section = |r: &Range<usize>| text.get(r.clone()).unwrap_or_default().to_owned();
    Ok(match take {
        Take::Ours => section(&block.ours),
        Take::Theirs => section(&block.theirs),
        Take::Both => {
            let mut ours = section(&block.ours);
            let theirs = section(&block.theirs);
            if !ours.is_empty() && !ours.ends_with('\n') {
                ours.push('\n');
            }
            ours + &theirs
        }
        Take::Base => match &block.base {
            Some(r) => section(r),
            None => {
                return Err(VcsError::Refused(
                    "this conflict does not show the common base".into(),
                ));
            }
        },
    })
}

/// 0-based lines that still look like conflict markers: every line of a
/// complete block's markers, and any stray `<<<<<<<` or `>>>>>>>` line.
/// (A lone `=======` is ordinary text in many formats.) Resolving is
/// refused while any are left.
pub fn unresolved_lines(text: &str) -> Vec<usize> {
    let mut lines: Vec<usize> = Vec::new();
    let split = split_lines(text);
    for (n, line) in split.iter().enumerate() {
        if let Some((c, _)) = marker_kind(line.text)
            && matches!(c, '<' | '>')
        {
            lines.push(n);
        }
    }
    for b in blocks(text) {
        lines.push(b.lines.start);
        lines.push(b.lines.end - 1);
        // The separators inside a block (`|||||||` when it has a base,
        // then `=======`) are marker lines too: the count matches the
        // marker lines on screen. Outside a block a `=======` line is
        // ordinary text (a Markdown heading underline).
        let mut base = b.base_label.is_some();
        for n in b.lines.start + 1..b.lines.end - 1 {
            match split.get(n).and_then(|l| marker_kind(l.text)) {
                Some(('|', _)) if base => {
                    base = false;
                    lines.push(n);
                }
                Some(('=', _)) => {
                    lines.push(n);
                    break;
                }
                _ => {}
            }
        }
    }
    lines.sort_unstable();
    lines.dedup();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(base: &str, ours: &str, theirs: &str) -> (Merge, String) {
        let m = merge(base, ours, theirs, DiffLimits::default(), &Cancel::new()).unwrap();
        let labels = MarkerLabels {
            ours: "ours".into(),
            base: "base".into(),
            theirs: "theirs".into(),
        };
        let text = render(base, ours, theirs, &m, &labels);
        (m, text)
    }

    #[test]
    fn separate_changes_merge_cleanly() {
        let (m, text) = run("a\nb\nc\nd\ne\n", "A\nb\nc\nd\ne\n", "a\nb\nc\nd\nE\n");
        assert_eq!(m.conflicts(), 0);
        assert_eq!(text, "A\nb\nc\nd\nE\n");
        let (m, text) = run("a\nb\n", "a\nb\nc\n", "a\nb\nc\n");
        assert_eq!(m.conflicts(), 0, "the same change on both sides");
        assert_eq!(text, "a\nb\nc\n");
    }

    #[test]
    fn overlapping_and_touching_changes_conflict() {
        let (m, text) = run("a\nb\nc\n", "a\nX\nc\n", "a\nY\nc\n");
        assert_eq!(m.conflicts(), 1);
        assert_eq!(
            text,
            "a\n<<<<<<< ours\nX\n||||||| base\nb\n=======\nY\n>>>>>>> theirs\nc\n"
        );
        // Neighbouring lines changed on each side: Git conflicts too.
        let (m, _) = run("a\nb\nc\n", "A\nb\nc\n", "a\nB\nc\n");
        assert_eq!(m.conflicts(), 1);
        // Both added different files.
        let (m, text) = run("", "one\n", "two\n");
        assert_eq!(m.conflicts(), 1);
        assert!(text.starts_with("<<<<<<< ours\none\n||||||| base\n=======\ntwo\n"));
    }

    #[test]
    fn shifted_lines_stay_aligned() {
        // Ours inserts two lines early; theirs changes a later line.
        let base = "1\n2\n3\n4\n5\n6\n";
        let ours = "0\n0\n1\n2\n3\n4\n5\n6\n";
        let theirs = "1\n2\n3\n4\nfive\n6\n";
        let (m, text) = run(base, ours, theirs);
        assert_eq!(m.conflicts(), 0);
        assert_eq!(text, "0\n0\n1\n2\n3\n4\nfive\n6\n");
        // A conflict after a shift shows the right lines of each side.
        let theirs = "1\n2\n3\n4\nFIVE\n6\n";
        let ours = "0\n1\n2\n3\n4\nfive\n6\n";
        let (_, text) = run(base, ours, theirs);
        assert!(text.contains("<<<<<<< ours\nfive\n||||||| base\n5\n=======\nFIVE\n"));
        assert!(text.starts_with("0\n1\n"));
    }

    #[test]
    fn blocks_are_found_taken_and_checked() {
        let (_, text) = run("a\nb\nc\nd\ne\n", "a\nX\nc\nd\nP\n", "a\nY\nc\nd\nQ\n");
        let found = blocks(&text);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].ours_label, "ours");
        assert_eq!(found[0].base_label.as_deref(), Some("base"));
        assert_eq!(&text[found[0].ours.clone()], "X\n");
        assert_eq!(&text[found[0].theirs.clone()], "Y\n");
        assert_eq!(take(&text, &found[0], Take::Both).unwrap(), "X\nY\n");
        assert_eq!(take(&text, &found[0], Take::Base).unwrap(), "b\n");
        let mut resolved = text.clone();
        for b in found.iter().rev() {
            let with = take(&text, b, Take::Theirs).unwrap();
            resolved.replace_range(b.bytes.clone(), &with);
        }
        assert_eq!(resolved, "a\nY\nc\nd\nQ\n");
        assert!(unresolved_lines(&resolved).is_empty());
        assert_eq!(
            unresolved_lines(&text).len(),
            8,
            "every marker line of both blocks: start, base, separator, end"
        );
        // Git's default style has no base section.
        let git = "x\n<<<<<<< HEAD\nmine\n=======\nyours\n>>>>>>> feature\n";
        let b = blocks(git);
        assert_eq!(b.len(), 1);
        assert!(b[0].base.is_none());
        assert_eq!(b[0].theirs_label, "feature");
        assert!(take(git, &b[0], Take::Base).is_err());
        assert_eq!(
            unresolved_lines(git),
            vec![1, 3, 5],
            "three marker lines, three counted"
        );
        // A half-deleted block is still unresolved; `=======` alone is text.
        assert_eq!(unresolved_lines("a\n<<<<<<< HEAD\nb\n"), vec![1]);
        assert!(unresolved_lines("Title\n=======\n").is_empty());
        assert!(blocks("<<<<<<<< eight\n=======\n>>>>>>>\n").is_empty());
    }

    #[test]
    fn crlf_and_missing_final_newline_are_kept() {
        let (_, text) = run("a\r\nb\r\n", "A\r\nb\r\n", "a\r\nb\r\nc");
        assert_eq!(text, "A\r\nb\r\nc");
    }
}
