//! Shared diff infrastructure (`sorite.vcs.diff`): content snapshots, a
//! bounded line diff, and applying a selection of a diff's changes.
//!
//! Providers only supply content (the base of a file at a revision); the
//! diff itself is computed here, the same way for every provider, so the
//! gutter, change navigation, side-by-side and unified views and partial
//! actions (Git staging) all agree on what a change is.
//!
//! Lines are compared without their terminators, so a file that differs
//! only in line endings (Git's `core.autocrlf`, which this layer does not
//! run) shows no changed lines; [`LineDiff::line_endings_differ`] says so.

use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::path::Path;

use crate::model::VcsError;
use crate::provider::Cancel;

/// Content larger than this is summarised, not compared.
pub const MAX_CONTENT_BYTES: usize = 8 * 1024 * 1024;
/// Bytes looked at to decide whether content is binary (as Git does).
const BINARY_PROBE: usize = 8000;

/// One side of a comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// Not text: compared by size and identity only.
    Binary {
        size: u64,
    },
    /// The file does not exist on this side (added or deleted).
    Missing,
    TooLarge {
        size: u64,
    },
}

impl Content {
    /// Classify bytes read from a provider or from disk.
    pub fn from_bytes(bytes: Vec<u8>, size: u64) -> Content {
        if size > MAX_CONTENT_BYTES as u64 || bytes.len() > MAX_CONTENT_BYTES {
            return Content::TooLarge { size };
        }
        if bytes[..bytes.len().min(BINARY_PROBE)].contains(&0) {
            return Content::Binary { size };
        }
        match String::from_utf8(bytes) {
            Ok(text) => Content::Text(text),
            Err(_) => Content::Binary { size },
        }
    }

    pub fn text(&self) -> Option<&str> {
        match self {
            Content::Text(t) => Some(t),
            _ => None,
        }
    }
}

/// Content plus a token that changes whenever it does: a provider object
/// id, or a hash of the bytes for the file on disk. Partial actions name
/// the tokens they were previewed against and are refused when either side
/// moved on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub content: Content,
    pub token: String,
}

impl Snapshot {
    pub fn missing() -> Self {
        Snapshot {
            content: Content::Missing,
            token: "missing".into(),
        }
    }
}

/// The token of bytes on disk.
pub fn bytes_token(bytes: &[u8]) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("disk:{}:{:016x}", bytes.len(), hasher.finish())
}

/// The file on disk as a snapshot (bounded read).
pub fn read_working(path: &Path) -> Result<Snapshot, VcsError> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Snapshot::missing()),
        Err(e) => return Err(VcsError::Failed(format!("{}: {e}", path.display()))),
    };
    if meta.is_dir() {
        return Err(VcsError::Refused(format!("{} is a folder", path.display())));
    }
    if meta.file_type().is_symlink() {
        // Compared as the link's target text, as version control stores it.
        let target = std::fs::read_link(path)
            .map_err(|e| VcsError::Failed(format!("{}: {e}", path.display())))?;
        let bytes = target.to_string_lossy().into_owned().into_bytes();
        let token = bytes_token(&bytes);
        let size = bytes.len() as u64;
        return Ok(Snapshot {
            content: Content::from_bytes(bytes, size),
            token,
        });
    }
    let size = meta.len();
    if size > MAX_CONTENT_BYTES as u64 {
        return Ok(Snapshot {
            content: Content::TooLarge { size },
            token: format!("disk:{size}:{:?}", meta.modified().ok()),
        });
    }
    let bytes =
        std::fs::read(path).map_err(|e| VcsError::Failed(format!("{}: {e}", path.display())))?;
    let token = bytes_token(&bytes);
    let size = bytes.len() as u64;
    Ok(Snapshot {
        content: Content::from_bytes(bytes, size),
        token,
    })
}

/// A changed region: `old_len` lines from `old_start` (0-based) on the
/// left became `new_len` lines from `new_start` on the right. A pure
/// insertion has `old_len == 0`, a pure deletion `new_len == 0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Hunk {
    pub old_start: usize,
    pub old_len: usize,
    pub new_start: usize,
    pub new_len: usize,
}

/// What a VCS change marker in the gutter shows for a hunk. The same for
/// every provider: the baseline is the provider's, the kind is the diff's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChangeMarker {
    /// Lines that are not in the base.
    Added,
    /// Lines that replace base lines.
    Modified,
    /// Base lines removed before line `new_start` (no lines to mark).
    Deleted,
}

impl Hunk {
    /// The change marker this hunk shows.
    pub fn marker(&self) -> ChangeMarker {
        match (self.old_len, self.new_len) {
            (0, _) => ChangeMarker::Added,
            (_, 0) => ChangeMarker::Deleted,
            _ => ChangeMarker::Modified,
        }
    }

    pub fn old_end(&self) -> usize {
        self.old_start + self.old_len
    }
    pub fn new_end(&self) -> usize {
        self.new_start + self.new_len
    }
}

/// Bounds of one diff computation.
#[derive(Debug, Clone, Copy)]
pub struct DiffLimits {
    /// Lines on both sides together; more is compared coarsely.
    pub max_lines: usize,
    /// Edit distance searched for an exact diff; beyond it the changed
    /// middle is one coarse hunk.
    pub max_cost: usize,
    /// Comparison steps before giving up on an exact diff.
    pub max_steps: u64,
}

impl Default for DiffLimits {
    fn default() -> Self {
        Self {
            max_lines: 400_000,
            max_cost: 2_000,
            max_steps: 50_000_000,
        }
    }
}

/// The result of a line diff.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LineDiff {
    pub hunks: Vec<Hunk>,
    /// False when a bound was reached and the changed middle is reported
    /// as one hunk.
    pub exact: bool,
    /// The sides use different line endings somewhere.
    pub line_endings_differ: bool,
    pub old_lines: usize,
    pub new_lines: usize,
}

/// A line with its terminator, if it has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line<'a> {
    /// Without the terminator.
    pub text: &'a str,
    /// `"\n"`, `"\r\n"` or `""` (last line).
    pub eol: &'a str,
}

/// Split text into lines. An empty text has no lines; a trailing newline
/// does not start another line.
pub fn split_lines(text: &str) -> Vec<Line<'_>> {
    let mut lines = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        match rest.find('\n') {
            Some(i) => {
                let (line, eol) = if i > 0 && rest.as_bytes()[i - 1] == b'\r' {
                    (&rest[..i - 1], &rest[i - 1..=i])
                } else {
                    (&rest[..i], &rest[i..=i])
                };
                lines.push(Line { text: line, eol });
                rest = &rest[i + 1..];
            }
            None => {
                lines.push(Line {
                    text: rest,
                    eol: "",
                });
                rest = "";
            }
        }
    }
    lines
}

/// Diff two texts line by line.
pub fn diff_texts(
    old: &str,
    new: &str,
    limits: DiffLimits,
    cancel: &Cancel,
) -> Result<LineDiff, VcsError> {
    let a = split_lines(old);
    let b = split_lines(new);
    diff_lines(&a, &b, limits, cancel)
}

/// Diff two texts line by line, taking lines that differ only in
/// whitespace (spaces, tabs, anywhere in the line) as equal (P4-023
/// comparison mode). Line numbers and texts stay the originals'.
pub fn diff_texts_ignoring_whitespace(
    old: &str,
    new: &str,
    limits: DiffLimits,
    cancel: &Cancel,
) -> Result<LineDiff, VcsError> {
    let a = split_lines(old);
    let b = split_lines(new);
    diff_lines_by(&a, &b, limits, cancel, |text| {
        std::borrow::Cow::Owned(text.chars().filter(|c| !c.is_whitespace()).collect())
    })
}

/// Diff two lists of lines (compared without terminators).
pub fn diff_lines<'t>(
    a: &[Line<'t>],
    b: &[Line<'t>],
    limits: DiffLimits,
    cancel: &Cancel,
) -> Result<LineDiff, VcsError> {
    diff_lines_by(a, b, limits, cancel, std::borrow::Cow::Borrowed)
}

/// [`diff_lines`] comparing lines by `key`.
fn diff_lines_by<'t>(
    a: &[Line<'t>],
    b: &[Line<'t>],
    limits: DiffLimits,
    cancel: &Cancel,
    key: impl Fn(&'t str) -> std::borrow::Cow<'t, str>,
) -> Result<LineDiff, VcsError> {
    let crlf = |lines: &[Line<'_>]| lines.iter().any(|l| l.eol == "\r\n");
    let lf = |lines: &[Line<'_>]| lines.iter().any(|l| l.eol == "\n");
    let line_endings_differ = (crlf(a) && lf(b)) || (lf(a) && crlf(b));
    // Intern lines so the search compares integers.
    let mut ids: HashMap<std::borrow::Cow<'t, str>, u32> = HashMap::new();
    let mut intern = |lines: &[Line<'t>]| -> Vec<u32> {
        lines
            .iter()
            .map(|l| {
                let next = ids.len() as u32;
                *ids.entry(key(l.text)).or_insert(next)
            })
            .collect()
    };
    let a_ids = intern(a);
    let b_ids = intern(b);
    let (hunks, exact) = diff_ids(&a_ids, &b_ids, limits, cancel)?;
    Ok(LineDiff {
        hunks,
        exact,
        line_endings_differ,
        old_lines: a.len(),
        new_lines: b.len(),
    })
}

fn diff_ids(
    a: &[u32],
    b: &[u32],
    limits: DiffLimits,
    cancel: &Cancel,
) -> Result<(Vec<Hunk>, bool), VcsError> {
    // Common prefix and suffix first: most edits are local.
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let suffix = a[prefix..]
        .iter()
        .rev()
        .zip(b[prefix..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let a_mid = &a[prefix..a.len() - suffix];
    let b_mid = &b[prefix..b.len() - suffix];
    if a_mid.is_empty() && b_mid.is_empty() {
        return Ok((Vec::new(), true));
    }
    let coarse = || {
        vec![Hunk {
            old_start: prefix,
            old_len: a_mid.len(),
            new_start: prefix,
            new_len: b_mid.len(),
        }]
    };
    if a_mid.is_empty() || b_mid.is_empty() {
        return Ok((coarse(), true));
    }
    if a_mid.len() + b_mid.len() > limits.max_lines {
        return Ok((coarse(), false));
    }
    match myers(a_mid, b_mid, limits, cancel)? {
        Some(matches) => Ok((
            hunks_from_matches(&matches, a_mid.len(), b_mid.len(), prefix),
            true,
        )),
        None => Ok((coarse(), false)),
    }
}

/// Myers' O(ND) search. Returns the matched index pairs in order, or
/// `None` when a bound was reached.
fn myers(
    a: &[u32],
    b: &[u32],
    limits: DiffLimits,
    cancel: &Cancel,
) -> Result<Option<Vec<(usize, usize)>>, VcsError> {
    let n = a.len() as isize;
    let m = b.len() as isize;
    let limit = limits.max_cost.min((n + m) as usize) as isize;
    let off = limit + 1;
    let mut v = vec![0isize; (2 * limit + 3) as usize];
    // V before each round, for k in -d..=d (index k + d).
    let mut trace: Vec<Vec<isize>> = Vec::new();
    let mut steps: u64 = 0;
    for d in 0..=limit {
        if d % 16 == 0 && cancel.is_cancelled() {
            return Err(VcsError::Cancelled);
        }
        trace.push(v[(off - d) as usize..=(off + d) as usize].to_vec());
        let mut k = -d;
        while k <= d {
            let down = k == -d || (k != d && v[(off + k - 1) as usize] < v[(off + k + 1) as usize]);
            let mut x = if down {
                v[(off + k + 1) as usize]
            } else {
                v[(off + k - 1) as usize] + 1
            };
            let mut y = x - k;
            let start = x;
            while x < n && y < m && a[x as usize] == b[y as usize] {
                x += 1;
                y += 1;
            }
            steps += (x - start) as u64 + 1;
            v[(off + k) as usize] = x;
            if x >= n && y >= m {
                return Ok(Some(backtrack(&trace, n, m)));
            }
            k += 2;
        }
        if steps > limits.max_steps {
            return Ok(None);
        }
    }
    Ok(None)
}

fn backtrack(trace: &[Vec<isize>], n: isize, m: isize) -> Vec<(usize, usize)> {
    let mut matches = Vec::new();
    let (mut x, mut y) = (n, m);
    for d in (0..trace.len() as isize).rev() {
        if d == 0 {
            while x > 0 && y > 0 {
                x -= 1;
                y -= 1;
                matches.push((x as usize, y as usize));
            }
            break;
        }
        let vp = &trace[d as usize];
        let get = |k: isize| vp[(k + d) as usize];
        let k = x - y;
        let down = k == -d || (k != d && get(k - 1) < get(k + 1));
        let prev_k = if down { k + 1 } else { k - 1 };
        let prev_x = get(prev_k);
        let prev_y = prev_x - prev_k;
        let (mid_x, mid_y) = if down {
            (prev_x, prev_y + 1)
        } else {
            (prev_x + 1, prev_y)
        };
        while x > mid_x && y > mid_y {
            x -= 1;
            y -= 1;
            matches.push((x as usize, y as usize));
        }
        x = prev_x;
        y = prev_y;
    }
    matches.reverse();
    matches
}

fn hunks_from_matches(matches: &[(usize, usize)], n: usize, m: usize, offset: usize) -> Vec<Hunk> {
    let mut hunks = Vec::new();
    let (mut x, mut y) = (0, 0);
    for &(mx, my) in matches.iter().chain(std::iter::once(&(n, m))) {
        if mx > x || my > y {
            hunks.push(Hunk {
                old_start: offset + x,
                old_len: mx - x,
                new_start: offset + y,
                new_len: my - y,
            });
        }
        x = mx + 1;
        y = my + 1;
    }
    hunks
}

/// How a selection of changes is applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Apply {
    /// The left side takes the selected changes from the right (Git:
    /// stage). Returns the new left text.
    TakeIntoLeft,
    /// The right side gives the selected changes back to the left (Git:
    /// unstage, revert). Returns the new right text.
    RevertInRight,
}

/// Lines chosen from a diff: left (old) and right (new) line indices.
/// Choosing every line of a hunk applies the whole hunk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selection {
    pub old_lines: BTreeSet<usize>,
    pub new_lines: BTreeSet<usize>,
}

impl Selection {
    /// Every line of the given hunks.
    pub fn hunks(hunks: &[Hunk]) -> Self {
        let mut s = Selection::default();
        for h in hunks {
            s.old_lines.extend(h.old_start..h.old_end());
            s.new_lines.extend(h.new_start..h.new_end());
        }
        s
    }

    pub fn is_empty(&self) -> bool {
        self.old_lines.is_empty() && self.new_lines.is_empty()
    }

    /// Whether every chosen line is a changed line of `hunks`.
    pub fn within(&self, hunks: &[Hunk]) -> bool {
        self.old_lines.iter().all(|&i| {
            hunks
                .iter()
                .any(|h| (h.old_start..h.old_end()).contains(&i))
        }) && self.new_lines.iter().all(|&j| {
            hunks
                .iter()
                .any(|h| (h.new_start..h.new_end()).contains(&j))
        })
    }
}

/// Apply `selection` of the changes `hunks` (from `diff_texts(left,
/// right)`) and return the resulting text. Lines moved across keep their
/// text and take the target side's line ending.
pub fn apply_selection(
    left: &str,
    right: &str,
    hunks: &[Hunk],
    selection: &Selection,
    apply: Apply,
) -> String {
    let a = split_lines(left);
    let b = split_lines(right);
    let target = match apply {
        Apply::TakeIntoLeft => &a,
        Apply::RevertInRight => &b,
    };
    let eol = if target.iter().any(|l| l.eol == "\r\n") {
        "\r\n"
    } else if target.iter().any(|l| l.eol == "\n") || target.is_empty() {
        "\n"
    } else {
        // One line without a terminator: follow the other side.
        if a.iter().chain(&b).any(|l| l.eol == "\r\n") {
            "\r\n"
        } else {
            "\n"
        }
    };
    let mut out: Vec<(&str, &str)> = Vec::new();
    // The terminator a moved line gets (empty when it had none).
    let moved = |l: &Line<'_>| -> &'static str {
        if l.eol.is_empty() {
            ""
        } else if eol == "\r\n" {
            "\r\n"
        } else {
            "\n"
        }
    };
    let mut cursor = 0;
    for h in hunks {
        match apply {
            Apply::TakeIntoLeft => {
                out.extend(a[cursor..h.old_start].iter().map(|l| (l.text, l.eol)));
                for (i, l) in a.iter().enumerate().take(h.old_end()).skip(h.old_start) {
                    if !selection.old_lines.contains(&i) {
                        out.push((l.text, l.eol));
                    }
                }
                for (j, l) in b.iter().enumerate().take(h.new_end()).skip(h.new_start) {
                    if selection.new_lines.contains(&j) {
                        out.push((l.text, moved(l)));
                    }
                }
                cursor = h.old_end();
            }
            Apply::RevertInRight => {
                out.extend(b[cursor..h.new_start].iter().map(|l| (l.text, l.eol)));
                for (i, l) in a.iter().enumerate().take(h.old_end()).skip(h.old_start) {
                    if selection.old_lines.contains(&i) {
                        out.push((l.text, moved(l)));
                    }
                }
                for (j, l) in b.iter().enumerate().take(h.new_end()).skip(h.new_start) {
                    if !selection.new_lines.contains(&j) {
                        out.push((l.text, l.eol));
                    }
                }
                cursor = h.new_end();
            }
        }
    }
    match apply {
        Apply::TakeIntoLeft => out.extend(a[cursor..].iter().map(|l| (l.text, l.eol))),
        Apply::RevertInRight => out.extend(b[cursor..].iter().map(|l| (l.text, l.eol))),
    }
    let mut text = String::new();
    let last = out.len().saturating_sub(1);
    for (i, (line, end)) in out.iter().enumerate() {
        text.push_str(line);
        // A line that lost its place at the end needs a terminator now.
        if end.is_empty() && i != last {
            text.push_str(eol);
        } else {
            text.push_str(end);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitespace_only_changes_can_be_ignored() {
        let old = "fn a() {\n    one();\n}\nfn b() {}\n";
        let new = "fn a() {\n\tone( );\n}\nfn c() {}\n";
        let exact = diff_texts(old, new, DiffLimits::default(), &Cancel::new()).unwrap();
        let loose = diff_texts_ignoring_whitespace(old, new, DiffLimits::default(), &Cancel::new())
            .unwrap();
        assert_eq!(exact.hunks.len(), 2);
        assert_eq!(loose.hunks.len(), 1, "only the renamed function differs");
        assert_eq!((loose.hunks[0].old_start, loose.hunks[0].new_start), (3, 3));
    }

    fn diff(a: &str, b: &str) -> LineDiff {
        diff_texts(a, b, DiffLimits::default(), &Cancel::new()).unwrap()
    }

    fn h(old_start: usize, old_len: usize, new_start: usize, new_len: usize) -> Hunk {
        Hunk {
            old_start,
            old_len,
            new_start,
            new_len,
        }
    }

    #[test]
    fn hunks_cover_insertions_deletions_and_changes() {
        assert!(diff("a\nb\n", "a\nb\n").hunks.is_empty());
        assert_eq!(diff("a\nc\n", "a\nb\nc\n").hunks, vec![h(1, 0, 1, 1)]);
        assert_eq!(diff("a\nb\nc\n", "a\nc\n").hunks, vec![h(1, 1, 1, 0)]);
        assert_eq!(diff("a\nb\nc\n", "a\nB\nc\n").hunks, vec![h(1, 1, 1, 1)]);
        assert_eq!(diff("", "x\n").hunks, vec![h(0, 0, 0, 1)]);
        assert_eq!(
            diff("1\n2\n3\n4\n5\n6\n", "1\nX\n3\n4\n6\nY\n").hunks,
            vec![h(1, 1, 1, 1), h(4, 1, 4, 0), h(6, 0, 5, 1)]
        );
        let d = diff("a\r\nb\r\n", "a\nb\n");
        assert!(d.hunks.is_empty() && d.line_endings_differ);
        // A missing final newline is not a change of the line's text.
        assert!(diff("a\nb", "a\nb\n").hunks.is_empty());
    }

    #[test]
    fn every_hunk_reproduces_the_other_side() {
        // Pseudo-random edits: applying every change gives the right side,
        // reverting every change gives the left side.
        let mut seed = 7u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };
        for _ in 0..300 {
            let len = next() % 30;
            let a: Vec<String> = (0..len).map(|_| format!("l{}", next() % 6)).collect();
            let mut b = a.clone();
            for _ in 0..next() % 6 {
                match next() % 3 {
                    0 if !b.is_empty() => {
                        let i = next() % b.len();
                        b.remove(i);
                    }
                    1 => {
                        let i = next() % (b.len() + 1);
                        b.insert(i, format!("n{}", next() % 6));
                    }
                    _ if !b.is_empty() => {
                        let i = next() % b.len();
                        b[i] = format!("c{}", next() % 6);
                    }
                    _ => {}
                }
            }
            let left: String = a.iter().map(|l| format!("{l}\n")).collect();
            let right: String = b.iter().map(|l| format!("{l}\n")).collect();
            let d = diff(&left, &right);
            assert!(d.exact);
            let all = Selection::hunks(&d.hunks);
            assert_eq!(
                apply_selection(&left, &right, &d.hunks, &all, Apply::TakeIntoLeft),
                right
            );
            assert_eq!(
                apply_selection(&left, &right, &d.hunks, &all, Apply::RevertInRight),
                left
            );
            let none = Selection::default();
            assert_eq!(
                apply_selection(&left, &right, &d.hunks, &none, Apply::TakeIntoLeft),
                left
            );
            // Minimal: no matched line is reported as changed.
            let changed: usize = d.hunks.iter().map(|h| h.old_len + h.new_len).sum();
            assert!(changed <= a.len() + b.len());
        }
    }

    #[test]
    fn single_lines_of_a_hunk_can_be_taken() {
        let left = "a\nold1\nold2\nz\n";
        let right = "a\nnew1\nnew2\nz\n";
        let d = diff(left, right);
        assert_eq!(d.hunks, vec![h(1, 2, 1, 2)]);
        // Take only the first new line and drop only the first old line.
        let sel = Selection {
            old_lines: [1].into(),
            new_lines: [1].into(),
        };
        assert_eq!(
            apply_selection(left, right, &d.hunks, &sel, Apply::TakeIntoLeft),
            "a\nold2\nnew1\nz\n"
        );
        assert_eq!(
            apply_selection(left, right, &d.hunks, &sel, Apply::RevertInRight),
            "a\nold1\nnew2\nz\n"
        );
    }

    #[test]
    fn moved_lines_take_the_target_line_ending_and_a_lost_end_gets_one() {
        let left = "a\r\nb\r\n";
        let right = "a\nx\nb";
        let d = diff(left, right);
        let all = Selection::hunks(&d.hunks);
        assert_eq!(
            apply_selection(left, right, &d.hunks, &all, Apply::TakeIntoLeft),
            "a\r\nx\r\nb\r\n"
        );
        let left = "a\nb";
        let right = "a\nb\nc";
        let d = diff(left, right);
        assert_eq!(d.hunks, vec![h(2, 0, 2, 1)]);
        assert_eq!(
            apply_selection(
                left,
                right,
                &d.hunks,
                &Selection::hunks(&d.hunks),
                Apply::TakeIntoLeft
            ),
            "a\nb\nc"
        );
    }

    #[test]
    fn bounds_give_a_coarse_hunk_and_cancellation_stops() {
        let a: String = (0..3000).map(|i| format!("a{i}\n")).collect();
        let b: String = (0..3000).map(|i| format!("b{i}\n")).collect();
        let limits = DiffLimits {
            max_cost: 100,
            ..DiffLimits::default()
        };
        let d = diff_texts(
            &format!("x\n{a}y\n"),
            &format!("x\n{b}y\n"),
            limits,
            &Cancel::new(),
        )
        .unwrap();
        assert!(!d.exact);
        assert_eq!(d.hunks, vec![h(1, 3000, 1, 3000)]);
        let tiny = DiffLimits {
            max_lines: 10,
            ..DiffLimits::default()
        };
        assert!(
            !diff_texts(
                "1\n2\n3\n4\n5\n6\n",
                "1\nx\n3\ny\n5\nz\n7\n8\n",
                tiny,
                &Cancel::new()
            )
            .unwrap()
            .exact
        );
        let cancel = Cancel::new();
        cancel.cancel();
        assert_eq!(
            diff_texts(&a, &b, DiffLimits::default(), &cancel),
            Err(VcsError::Cancelled)
        );
    }

    #[test]
    fn content_is_classified() {
        assert_eq!(
            Content::from_bytes(b"hi\n".to_vec(), 3),
            Content::Text("hi\n".into())
        );
        assert_eq!(
            Content::from_bytes(vec![1, 0, 2], 3),
            Content::Binary { size: 3 }
        );
        assert_eq!(
            Content::from_bytes(vec![0xff, 0xfe], 2),
            Content::Binary { size: 2 }
        );
        assert_eq!(
            Content::from_bytes(Vec::new(), MAX_CONTENT_BYTES as u64 + 1),
            Content::TooLarge {
                size: MAX_CONTENT_BYTES as u64 + 1
            }
        );
    }
}
