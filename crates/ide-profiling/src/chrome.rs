//! Chrome `.cpuprofile` (V8): a node table with call frames and parent to
//! child links, then the sampled node of each sample and the time between
//! samples. Written by Node `--cpu-prof`, Chromium's DevTools and Deno.

use std::collections::HashMap;

use serde::Deserialize;

use crate::{Builder, Format, Frame, MAX_DEPTH, Profile, ReadError, Unit, err};

#[derive(Deserialize)]
struct CpuProfile {
    nodes: Vec<RawNode>,
    #[serde(default)]
    samples: Vec<u64>,
    #[serde(default, rename = "timeDeltas")]
    time_deltas: Vec<i64>,
    #[serde(default, rename = "startTime")]
    start_time: Option<i64>,
    #[serde(default, rename = "endTime")]
    end_time: Option<i64>,
}

#[derive(Deserialize)]
struct RawNode {
    id: u64,
    #[serde(rename = "callFrame")]
    call_frame: CallFrame,
    #[serde(default)]
    children: Vec<u64>,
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

fn minus_one() -> i64 {
    -1
}

/// V8's own pseudo-frames: shown under their names, but not code anyone
/// can navigate to.
fn pseudo(name: &str) -> bool {
    matches!(
        name,
        "(root)" | "(program)" | "(idle)" | "(garbage collector)"
    )
}

pub(crate) fn read(text: &str) -> Result<Profile, ReadError> {
    let raw: CpuProfile = serde_json::from_str(text)
        .map_err(|e| ReadError(format!("not a Chrome CPU profile: {e}")))?;
    if raw.nodes.is_empty() {
        return err("the profile has no nodes");
    }
    let mut b = Builder::new(Format::ChromeCpuProfile, Unit::Nanoseconds);
    let index: HashMap<u64, usize> = raw
        .nodes
        .iter()
        .enumerate()
        .map(|(i, n)| (n.id, i))
        .collect();
    let mut parent: HashMap<u64, u64> = HashMap::new();
    for n in &raw.nodes {
        for c in &n.children {
            if !index.contains_key(c) {
                return err(format!(
                    "node {} lists a child {c} that does not exist",
                    n.id
                ));
            }
            if parent.insert(*c, n.id).is_some() {
                return err(format!("node {c} has two parents"));
            }
        }
    }
    // Frame ids per V8 node, the root's `(root)` frame left out.
    let mut frame_of: HashMap<u64, Option<u32>> = HashMap::new();
    for n in &raw.nodes {
        let name = if n.call_frame.function_name.is_empty() {
            if n.call_frame.url.is_empty() {
                ""
            } else {
                "(anonymous)"
            }
        } else {
            n.call_frame.function_name.as_str()
        };
        if name == "(root)" && !parent.contains_key(&n.id) {
            frame_of.insert(n.id, None);
            continue;
        }
        let line = u32::try_from(n.call_frame.line_number + 1).ok();
        let url =
            (!n.call_frame.url.is_empty() && !pseudo(name)).then_some(n.call_frame.url.as_str());
        let mut frame = Frame::new(name, url, line);
        if pseudo(name) {
            frame.file = None;
            frame.line = None;
        }
        frame_of.insert(n.id, b.frame(frame));
    }
    // The stack of each node, outermost first, cached.
    let mut stacks: HashMap<u64, Option<Vec<u32>>> = HashMap::new();
    let mut stack_of = |id: u64| -> Result<Option<Vec<u32>>, ReadError> {
        if let Some(s) = stacks.get(&id) {
            return Ok(s.clone());
        }
        let mut out = Vec::new();
        let mut at = Some(id);
        let mut steps = 0usize;
        let mut complete = true;
        while let Some(n) = at {
            steps += 1;
            if steps > raw.nodes.len() {
                return err("the node links form a cycle");
            }
            match frame_of.get(&n) {
                Some(Some(f)) => out.push(*f),
                Some(None) => {}
                None => complete = false,
            }
            at = parent.get(&n).copied();
        }
        out.reverse();
        if out.len() > MAX_DEPTH {
            out.truncate(MAX_DEPTH);
        }
        let s = complete.then_some(out);
        stacks.insert(id, s.clone());
        Ok(s)
    };
    let mut dropped = 0u64;
    if raw.samples.is_empty() {
        return err("the profile has no samples");
    }
    for (i, sample) in raw.samples.iter().enumerate() {
        if !index.contains_key(sample) {
            return err(format!(
                "sample {i} names node {sample}, which does not exist"
            ));
        }
        // V8 records the time before each sample; a sample weighs the time
        // until the next one, and the last sample its own delta.
        let delta_us = raw
            .time_deltas
            .get(i + 1)
            .or_else(|| raw.time_deltas.get(i))
            .copied()
            .unwrap_or(0)
            .max(0) as u64;
        match stack_of(*sample)? {
            Some(stack) => b.add(&stack, delta_us.saturating_mul(1_000))?,
            None => dropped += 1,
        }
    }
    b.dropped(dropped);
    let duration = raw
        .start_time
        .zip(raw.end_time)
        .and_then(|(s, e)| u64::try_from(e - s).ok())
        .map(|us| us.saturating_mul(1_000));
    Ok(b.finish(None, duration))
}
