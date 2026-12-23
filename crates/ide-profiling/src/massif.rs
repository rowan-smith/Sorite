//! Valgrind Massif heap snapshots (`massif.out.<pid>`, P4-025): a text
//! file of snapshots, some of them with a tree of the heap bytes live at
//! that moment by allocation stack:
//!
//! ```text
//! snapshot=9
//! #-----------
//! time=9270741
//! mem_heap_B=9900000
//! heap_tree=peak
//! n2: 9900000 (heap allocation functions) malloc/new/new[], --alloc-fns, etc.
//!  n1: 9000000 0x109187: make_buffers (a.c:4)
//!   n0: 9000000 0x109218: main (a.c:6)
//!  n0: 900000 in 3 places, below massif's threshold (1.00%)
//! ```
//!
//! The peak snapshot's tree is read (Massif marks it `peak`); when no
//! tree is marked peak, the detailed tree with the most heap bytes is.
//! Weights are bytes. Each line of the tree is a caller of the line above
//! it, so a stack runs from the deepest line back to the top; the bytes a
//! node holds beyond its children are allocated there.

use crate::{Builder, Format, Frame, MAX_DEPTH, Profile, ReadError, Unit, err};

/// Most lines of the heap tree read (Massif's trees are far smaller: its
/// default threshold folds every site under 1% into one line).
const MAX_TREE_LINES: usize = 200_000;

/// Whether `start` begins like a Massif file (`desc:` then `cmd:`).
pub(crate) fn detect(start: &str) -> bool {
    let mut lines = start.lines().take(3);
    lines.next().is_some_and(|l| l.starts_with("desc:"))
        && lines.next().is_some_and(|l| l.starts_with("cmd:"))
}

struct Tree<'a> {
    snapshot: u32,
    heap: u64,
    peak: bool,
    lines: Vec<&'a str>,
}

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    let mut command = None;
    let mut trees: Vec<Tree> = Vec::new();
    let mut snapshot = 0u32;
    let mut heap = 0u64;
    let mut current: Option<Tree> = None;
    for line in text.lines() {
        if let Some(tree) = current.as_mut() {
            if line.trim_start().starts_with('n') && line.contains(':') {
                if tree.lines.len() >= MAX_TREE_LINES {
                    return err("the heap tree has more nodes than the bound");
                }
                tree.lines.push(line);
                continue;
            }
            trees.extend(current.take());
        }
        if let Some(c) = line.strip_prefix("cmd: ") {
            command = Some(c.trim().to_owned());
        } else if let Some(n) = line.strip_prefix("snapshot=") {
            snapshot = n
                .trim()
                .parse()
                .map_err(|_| ReadError(format!("snapshot `{n}` is not a number")))?;
            heap = 0;
        } else if let Some(n) = line.strip_prefix("mem_heap_B=") {
            heap = n.trim().parse().unwrap_or(0);
        } else if let Some(kind) = line.strip_prefix("heap_tree=")
            && matches!(kind.trim(), "peak" | "detailed")
        {
            current = Some(Tree {
                snapshot,
                heap,
                peak: kind.trim() == "peak",
                lines: Vec::new(),
            });
        }
    }
    trees.extend(current);
    if command.is_none() {
        return err("not a Massif file (no `cmd:` line)");
    }
    let chosen = trees
        .iter()
        .rev()
        .find(|t| t.peak)
        .or_else(|| trees.iter().max_by_key(|t| (t.heap, t.snapshot)))
        .ok_or_else(|| {
            ReadError("the Massif file has no detailed snapshot (did the program allocate?)".into())
        })?;
    let mut b = Builder::new(Format::Massif, Unit::Bytes);
    // Per line: (stack, bytes, children's bytes, depth).
    let mut stacks: Vec<(Vec<u32>, u64, u64, usize)> = Vec::new();
    // The open path from the top line (allocation functions): (depth,
    // frame, line index).
    let mut open: Vec<(usize, Option<u32>, usize)> = Vec::new();
    for line in &chosen.lines {
        let depth = line.len() - line.trim_start().len();
        if depth > MAX_DEPTH {
            b.dropped(1);
            continue;
        }
        let (bytes, label) = parse_line(line.trim_start())?;
        while open.last().is_some_and(|(d, ..)| *d >= depth) {
            open.pop();
        }
        if let Some((_, _, parent)) = open.last() {
            let p = &mut stacks[*parent];
            p.2 = p.2.saturating_add(bytes);
        }
        // The top line stands for the allocation functions themselves: it
        // is not a frame.
        let frame = if depth == 0 {
            None
        } else {
            b.frame(frame_of(label))
        };
        if depth > 0 && frame.is_none() {
            b.dropped(1);
        }
        open.push((depth, frame, stacks.len()));
        // `open` runs from the allocation site out to its callers; the
        // tree wants the outermost caller first.
        let stack: Vec<u32> = open.iter().rev().filter_map(|(_, f, _)| *f).collect();
        stacks.push((stack, bytes, 0, depth));
    }
    // Each node's own bytes (its bytes less its children's) were
    // allocated with that node innermost.
    for (stack, bytes, children, depth) in &stacks {
        let own = bytes.saturating_sub(*children);
        if *depth > 0 && own > 0 {
            b.add(stack, own)?;
        }
    }
    let name = format!(
        "{} snapshot {}",
        if chosen.peak { "peak" } else { "largest" },
        chosen.snapshot
    );
    Ok(b.finish(Some(name), None))
}

/// `n2: 4000 rest` → (4000, rest).
fn parse_line(line: &str) -> Result<(u64, &str), ReadError> {
    let (_, rest) = line
        .split_once(": ")
        .ok_or_else(|| ReadError(format!("`{line}` is not a heap tree line")))?;
    let (bytes, label) = rest.split_once(' ').unwrap_or((rest, ""));
    let bytes = bytes
        .parse()
        .map_err(|_| ReadError(format!("`{bytes}` is not a byte count")))?;
    Ok((bytes, label))
}

/// `0x109187: make_buffers (a.c:4)`, `0x4005: foo (in /lib/x.so)`,
/// `in 3 places, below massif's threshold (1.00%)`.
fn frame_of(label: &str) -> Frame {
    if label.starts_with("in ") && label.contains("below massif's threshold") {
        return Frame::new("(below Massif's threshold)", None, None);
    }
    let rest = match label.split_once(": ") {
        Some((addr, rest)) if addr.starts_with("0x") => rest,
        _ => label,
    };
    if let Some(open) = rest.rfind(" (") {
        let name = &rest[..open];
        let place = rest[open + 2..].trim_end_matches(')');
        // `(in /lib/x.so)`: a library without line tables.
        if place.starts_with("in ") {
            return Frame::new(name, None, None);
        }
        if let Some((file, line)) = place.rsplit_once(':')
            && let Ok(line) = line.parse()
        {
            return Frame::new(name, Some(file), Some(line));
        }
        return Frame::new(name, None, None);
    }
    Frame::new(rest, None, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "desc: --massif-out-file=m.out
cmd: ./a
time_unit: i
#-----------
snapshot=0
#-----------
time=0
mem_heap_B=0
heap_tree=empty
#-----------
snapshot=1
#-----------
time=10
mem_heap_B=10010000
heap_tree=detailed
n2: 10010000 (heap allocation functions) malloc/new/new[], --alloc-fns, etc.
 n1: 10000000 0x109187: make_buffers (a.c:4)
  n0: 10000000 0x109218: main (a.c:6)
 n0: 10000 in 10 places, below massif's threshold (1.00%)
#-----------
snapshot=2
#-----------
time=20
mem_heap_B=10000
heap_tree=detailed
n1: 10000 (heap allocation functions) malloc/new/new[], --alloc-fns, etc.
 n1: 10000 0x1091A0: small (a.c:5)
  n0: 10000 0x109218: main (a.c:6)
";

    #[test]
    fn the_largest_tree_is_read_as_bytes_by_allocation_stack() {
        let p = crate::read(FILE.as_bytes(), "massif.out.1").unwrap();
        assert_eq!(p.format, Format::Massif);
        assert_eq!(p.unit, Unit::Bytes);
        assert_eq!(p.total(), 10_010_000);
        assert_eq!(p.name.as_deref(), Some("largest snapshot 1"));
        let top = &p.hotspots(1)[0];
        let f = p.frame(top.frame);
        assert_eq!(f.name, "make_buffers");
        assert_eq!(f.file.as_deref(), Some("a.c"));
        assert_eq!(f.line, Some(4));
        assert_eq!(top.self_weight, 10_000_000);
        // main is the outermost caller.
        let root = &p.nodes[0];
        assert_eq!(root.children.len(), 2);
        let peak = FILE.replacen(
            "heap_tree=detailed\nn1: 10000",
            "heap_tree=peak\nn1: 10000",
            1,
        );
        let p = crate::read(peak.as_bytes(), "m").unwrap();
        assert_eq!(p.total(), 10_000);
        assert_eq!(p.name.as_deref(), Some("peak snapshot 2"));
    }

    #[test]
    fn broken_and_empty_files_are_refused() {
        for (text, why) in [
            (
                "desc: x\ncmd: y\nsnapshot=0\nheap_tree=empty\n",
                "no detailed snapshot",
            ),
            (
                "desc: x\ncmd: y\nsnapshot=0\nheap_tree=detailed\nn0: lots here\n",
                "not a byte count",
            ),
            ("desc: x\ncmd: y\nsnapshot=zero\n", "not a number"),
        ] {
            let e = crate::read(text.as_bytes(), "m").unwrap_err().0;
            assert!(e.contains(why), "{e}");
        }
    }
}
