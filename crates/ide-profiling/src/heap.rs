//! V8 sampling heap profiles (`.heapprofile`): a tree of call frames, each
//! with the bytes of sampled allocations made there that were still live
//! when the profile was taken (`selfSize`). Written by Node
//! `--heap-prof`, Chromium's DevTools ("Allocation sampling") and Deno
//! (Phase 3 037, P2 allocation profiles).
//!
//! The weights are bytes, so a heap profile is never compared with a CPU
//! profile ([`crate::compare`] refuses different units).

use serde::Deserialize;

use crate::{Builder, Format, Frame, MAX_DEPTH, MAX_NODES, Profile, ReadError, Unit, err};

#[derive(Deserialize)]
struct HeapProfile {
    head: RawNode,
}

#[derive(Deserialize)]
struct RawNode {
    #[serde(rename = "callFrame")]
    call_frame: CallFrame,
    #[serde(default, rename = "selfSize")]
    self_size: u64,
    #[serde(default)]
    children: Vec<RawNode>,
}

#[derive(Deserialize)]
struct CallFrame {
    #[serde(default, rename = "functionName")]
    function_name: String,
    #[serde(default)]
    url: String,
    /// Zero-based; -1 when unknown.
    #[serde(default = "minus_one", rename = "lineNumber")]
    line_number: i64,
}

/// Stands for V8's `(root)` node in the path; never a frame.
const ROOT: u32 = u32::MAX;

fn minus_one() -> i64 {
    -1
}

/// Whether `start` (a JSON object's text) begins like a sampling heap
/// profile: V8 writes the `head` member first.
pub(crate) fn detect(start: &str) -> bool {
    let head = &start[..start.len().min(64)];
    head.trim_start_matches('{')
        .trim_start()
        .starts_with("\"head\"")
}

fn pseudo(name: &str) -> bool {
    matches!(
        name,
        "(root)" | "(program)" | "(idle)" | "(garbage collector)" | "(V8 API)"
    )
}

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    // serde_json limits nesting to 128 levels, so a deeper tree is refused
    // as malformed rather than read recursively without a bound.
    let raw: HeapProfile = serde_json::from_str(text)
        .map_err(|e| ReadError(format!("not a V8 sampling heap profile: {e}")))?;
    let mut b = Builder::new(Format::V8HeapProfile, Unit::Bytes);
    // Depth-first with an explicit stack of (node, depth); `path` holds the
    // frame ids of the current node's ancestors, root left out.
    let mut path: Vec<Option<u32>> = Vec::new();
    let mut todo: Vec<(&RawNode, usize)> = vec![(&raw.head, 0)];
    let mut visited = 0usize;
    let mut any = false;
    while let Some((node, depth)) = todo.pop() {
        visited += 1;
        if visited > MAX_NODES * 4 {
            return err("the heap profile has too many nodes");
        }
        path.truncate(depth);
        let name = if node.call_frame.function_name.is_empty() {
            if node.call_frame.url.is_empty() {
                ""
            } else {
                "(anonymous)"
            }
        } else {
            node.call_frame.function_name.as_str()
        };
        let frame = if depth == 0 && name == "(root)" {
            Some(ROOT)
        } else {
            let line = u32::try_from(node.call_frame.line_number + 1).ok();
            let url = (!node.call_frame.url.is_empty() && !pseudo(name))
                .then_some(node.call_frame.url.as_str());
            let mut frame = Frame::new(name, url, line);
            if pseudo(name) {
                frame.file = None;
                frame.line = None;
            }
            b.frame(frame)
        };
        path.push(frame);
        if node.self_size > 0 {
            any = true;
            if path.iter().any(Option::is_none) {
                // The frame bound was reached: counted as dropped.
                b.dropped(1);
            } else {
                let stack: Vec<u32> = path
                    .iter()
                    .flatten()
                    .copied()
                    .filter(|f| *f != ROOT)
                    .take(MAX_DEPTH)
                    .collect();
                b.add(&stack, node.self_size)?;
            }
        }
        for child in node.children.iter().rev() {
            todo.push((child, depth + 1));
        }
    }
    if !any {
        return err("the heap profile has no sampled allocations");
    }
    Ok(b.finish(None, None))
}
