//! Reading a unified patch (the `patch` of a GitHub file, the `diff` of a
//! GitLab one) into hunks a diff view shows. Text only; nothing is
//! applied.

/// One line of a hunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineKind {
    Context,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PatchLine {
    pub kind: LineKind,
    /// The line in the old version (context and removed lines), from 1.
    pub old: Option<u32>,
    /// The line in the new version (context and added lines), from 1.
    pub new: Option<u32>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    /// The text after the second `@@` (often the enclosing function).
    pub section: String,
    pub lines: Vec<PatchLine>,
}

/// The hunks of `patch`, keeping at most `max_lines` lines in total;
/// `true` when lines were left out. Lines before the first hunk header
/// (`diff --git`, `---`, `+++`) are skipped, and so is `\ No newline at
/// end of file`. A malformed header ends the reading.
pub fn parse(patch: &str, max_lines: usize) -> (Vec<Hunk>, bool) {
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut kept = 0usize;
    let (mut old, mut new) = (0u32, 0u32);
    for raw in patch.lines() {
        if let Some(header) = raw.strip_prefix("@@ ") {
            let Some(hunk) = header_of(header) else {
                break;
            };
            old = hunk.old_start;
            new = hunk.new_start;
            hunks.push(hunk);
            continue;
        }
        let Some(hunk) = hunks.last_mut() else {
            continue;
        };
        let (kind, text) = match raw.as_bytes().first() {
            Some(b' ') => (LineKind::Context, &raw[1..]),
            Some(b'+') => (LineKind::Added, &raw[1..]),
            Some(b'-') => (LineKind::Removed, &raw[1..]),
            // An empty context line some services send without its space.
            None => (LineKind::Context, ""),
            _ => continue,
        };
        if kept >= max_lines {
            return (hunks, true);
        }
        let line = match kind {
            LineKind::Context => {
                let l = PatchLine {
                    kind,
                    old: Some(old),
                    new: Some(new),
                    text: text.to_owned(),
                };
                old = old.saturating_add(1);
                new = new.saturating_add(1);
                l
            }
            LineKind::Added => {
                let l = PatchLine {
                    kind,
                    old: None,
                    new: Some(new),
                    text: text.to_owned(),
                };
                new = new.saturating_add(1);
                l
            }
            LineKind::Removed => {
                let l = PatchLine {
                    kind,
                    old: Some(old),
                    new: None,
                    text: text.to_owned(),
                };
                old = old.saturating_add(1);
                l
            }
        };
        hunk.lines.push(line);
        kept += 1;
    }
    (hunks, false)
}

/// `-a,b +c,d @@ section` (the counts default to 1).
fn header_of(header: &str) -> Option<Hunk> {
    let (ranges, section) = header.split_once(" @@").unwrap_or((header, ""));
    let mut parts = ranges.split(' ');
    let old = parts.next()?.strip_prefix('-')?;
    let new = parts.next()?.strip_prefix('+')?;
    let range = |r: &str| -> Option<(u32, u32)> {
        match r.split_once(',') {
            Some((s, n)) => Some((s.parse().ok()?, n.parse().ok()?)),
            None => Some((r.parse().ok()?, 1)),
        }
    };
    let (old_start, old_lines) = range(old)?;
    let (new_start, new_lines) = range(new)?;
    Some(Hunk {
        old_start,
        old_lines,
        new_start,
        new_lines,
        section: section.trim().to_owned(),
        lines: Vec::new(),
    })
}

/// Lines added and removed in `hunks`.
pub fn counts(hunks: &[Hunk]) -> (u32, u32) {
    let mut added = 0u32;
    let mut removed = 0u32;
    for line in hunks.iter().flat_map(|h| &h.lines) {
        match line.kind {
            LineKind::Added => added = added.saturating_add(1),
            LineKind::Removed => removed = removed.saturating_add(1),
            LineKind::Context => {}
        }
    }
    (added, removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_carry_old_and_new_line_numbers() {
        let patch = "@@ -1,3 +1,4 @@ fn main()\n a\n-b\n+B\n+C\n c\n\\ No newline at end of file\n@@ -10 +11 @@\n-x\n+y";
        let (hunks, cut) = parse(patch, 100);
        assert!(!cut);
        assert_eq!(hunks.len(), 2);
        assert_eq!(hunks[0].section, "fn main()");
        let kinds: Vec<_> = hunks[0]
            .lines
            .iter()
            .map(|l| (l.kind, l.old, l.new))
            .collect();
        assert_eq!(
            kinds,
            vec![
                (LineKind::Context, Some(1), Some(1)),
                (LineKind::Removed, Some(2), None),
                (LineKind::Added, None, Some(2)),
                (LineKind::Added, None, Some(3)),
                (LineKind::Context, Some(3), Some(4)),
            ]
        );
        assert_eq!((hunks[1].old_start, hunks[1].old_lines), (10, 1));
        assert_eq!(hunks[1].lines[1].new, Some(11));
        assert_eq!(counts(&hunks), (3, 2));
    }

    #[test]
    fn a_long_patch_is_cut_and_a_bad_header_ends_it() {
        let mut patch = String::from("@@ -1,500 +1,500 @@\n");
        for i in 0..500 {
            patch.push_str(&format!(" line {i}\n"));
        }
        let (hunks, cut) = parse(&patch, 10);
        assert!(cut);
        assert_eq!(hunks[0].lines.len(), 10);
        let (hunks, _) = parse("@@ nonsense @@\n+a\n", 10);
        assert!(hunks.is_empty());
        let (hunks, _) = parse(
            "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -0,0 +1 @@\n+new\n",
            10,
        );
        assert_eq!(hunks[0].lines.len(), 1);
        assert_eq!(hunks[0].lines[0].new, Some(1));
    }
}
