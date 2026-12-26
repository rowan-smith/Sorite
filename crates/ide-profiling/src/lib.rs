//! CPU profiles and benchmark results (Phase 3 031).
//!
//! Profilers and benchmark frameworks already write established formats;
//! this crate reads them into one model:
//!
//! - **CPU profiles** ([`Profile`]): folded stacks (`perf` with
//!   `stackcollapse`, `inferno`, py-spy, async-profiler), Chrome
//!   `.cpuprofile` (Node `--cpu-prof`, Chromium, Deno) and speedscope JSON
//!   (dotnet-trace, py-spy, rbspy, many converters). A profile is a call
//!   tree of weighted samples, with hotspots, a flame-graph layout and
//!   comparison of two profiles.
//! - **Heap profiles**: V8 sampling heap profiles (Node `--heap-prof`,
//!   DevTools allocation sampling), in the same model with byte weights
//!   (Phase 3 037); never compared with CPU profiles.
//! - **Benchmarks** ([`bench`]): Google Benchmark JSON, pytest-benchmark
//!   JSON and Criterion's `estimates.json`, with the workload, environment
//!   and configuration they ran under; two runs are compared only when
//!   those match.
//!
//! Captures come from tools running workspace code or from files the
//! person imports, so they are untrusted: every size is bounded, a capture
//! that cannot be read is refused with a reason, and what a bound dropped
//! is counted. A frame without a usable name or location is marked
//! unknown, never guessed. Paths stay as the capture wrote them; resolving
//! them to workspace files is the host's job.

use std::collections::HashMap;
use std::fmt;

pub mod bench;
mod chrome;
mod folded;
mod heap;
mod jfr;
mod massif;
mod perf;
mod speedscope;

/// Largest capture read, in bytes.
pub const MAX_CAPTURE_BYTES: usize = 128 * 1024 * 1024;
/// Most distinct frames kept; samples through more are cut at the bound.
pub const MAX_FRAMES: usize = 500_000;
/// Most call-tree nodes kept.
pub const MAX_NODES: usize = 2_000_000;
/// Deepest stack kept; deeper frames are cut and counted.
pub const MAX_DEPTH: usize = 1_024;
/// Most stacks (samples or folded lines) read.
pub const MAX_STACKS: usize = 10_000_000;
/// Longest frame name or path kept, in bytes.
pub const MAX_NAME: usize = 1_024;
/// Most rectangles one flame-graph layout returns.
pub const MAX_FLAME_RECTS: usize = 100_000;
/// Most threads a profile names; the weight of the rest is counted in
/// [`Profile::threads_cut`] (P4-025).
pub const MAX_THREADS: usize = 1_024;
/// Most runtime events (GC pauses, lock waits) kept in a timeline; more
/// are counted in [`Profile::timeline_dropped`] (P4-025).
pub const MAX_EVENTS: usize = 10_000;

/// The format a capture was written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    Folded,
    ChromeCpuProfile,
    Speedscope,
    /// Java Flight Recorder samples printed by `jfr print`, as text or
    /// JSON.
    JfrJson,
    /// Linux `perf` samples printed by `perf script`.
    PerfScript,
    /// V8 sampling heap profile (`.heapprofile`, Phase 3 037): weights
    /// are bytes of sampled allocations.
    V8HeapProfile,
    /// Valgrind Massif heap snapshots (`massif.out`, P4-025): the bytes
    /// live at the peak snapshot, by allocation stack.
    Massif,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::Folded => "Folded stacks",
            Format::ChromeCpuProfile => "Chrome CPU profile",
            Format::Speedscope => "speedscope",
            Format::JfrJson => "Java Flight Recorder",
            Format::PerfScript => "perf",
            Format::V8HeapProfile => "V8 sampling heap profile",
            Format::Massif => "Valgrind Massif",
        }
    }

    /// Whether a frame's line is the one that was running, so one function
    /// has a frame for each of its lines. V8 gives the line a function
    /// starts at, which tells two functions of the same name apart.
    fn lines_are_places(self) -> bool {
        matches!(self, Format::JfrJson | Format::PerfScript | Format::Massif)
    }
}

/// What the weights count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    /// Samples (or folded-line counts).
    Samples,
    /// Nanoseconds of CPU or wall time.
    Nanoseconds,
    /// Bytes of sampled allocations (heap profiles, Phase 3 037).
    Bytes,
}

impl Unit {
    pub fn label(self) -> &'static str {
        match self {
            Unit::Samples => "samples",
            Unit::Nanoseconds => "ns",
            Unit::Bytes => "bytes",
        }
    }
}

/// One function (or code location) in a profile.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Frame {
    /// The name the profiler gave; `[unknown]` when it gave none usable.
    pub name: String,
    /// The source file or URL, as written.
    pub file: Option<String>,
    /// One-based line, when known.
    pub line: Option<u32>,
    /// `false` when the profiler could not name it (no symbol, a bare
    /// address): shown as unknown and never navigated to.
    pub known: bool,
}

impl Frame {
    /// A frame from a name and location, marking unusable names unknown.
    pub fn new(name: &str, file: Option<&str>, line: Option<u32>) -> Self {
        let name = clip(name.trim());
        let file = file.map(str::trim).filter(|f| !f.is_empty()).map(clip);
        let known = !unknown_name(&name);
        Self {
            name: if known { name } else { UNKNOWN.to_owned() },
            file: if known { file } else { None },
            line: line.filter(|l| *l > 0 && known),
            known,
        }
    }
}

/// How an unnamed frame is shown.
pub const UNKNOWN: &str = "[unknown]";

/// Names profilers give frames they could not resolve.
fn unknown_name(name: &str) -> bool {
    if name.is_empty() || name == UNKNOWN || name == "??" || name == "(unknown)" {
        return true;
    }
    // A bare address: 0x7f3a…, or a hex string as perf prints it.
    let hex = name.strip_prefix("0x").unwrap_or(name);
    name.starts_with("0x") && !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit())
}

fn clip(s: &str) -> String {
    if s.len() <= MAX_NAME {
        return s.to_owned();
    }
    let mut end = MAX_NAME;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

/// A node of the call tree: one frame reached by one path from the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub frame: u32,
    pub parent: Option<u32>,
    pub children: Vec<u32>,
    /// Weight of samples whose innermost frame is this node.
    pub self_weight: u64,
    /// Weight of samples through this node.
    pub total_weight: u64,
}

/// A CPU profile: frames, a call tree with weights, and what bounds
/// dropped.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub format: Format,
    pub unit: Unit,
    /// The profile's own name (a thread or process), when it has one.
    pub name: Option<String>,
    pub frames: Vec<Frame>,
    /// Node 0 is the root (frame [`ROOT_FRAME`]); its total is the
    /// profile's total weight.
    pub nodes: Vec<Node>,
    /// Stacks read.
    pub stacks: u64,
    /// Stacks or frames a bound cut or dropped; non-zero means the profile
    /// is incomplete.
    pub dropped: u64,
    /// Wall time the capture covers, when it says.
    pub duration_ns: Option<u64>,
    /// Weight per thread, heaviest first, when the capture says which
    /// thread each stack ran on (P4-025); empty when it does not.
    pub threads: Vec<ThreadShare>,
    /// Weight of threads past [`MAX_THREADS`].
    pub threads_cut: u64,
    /// Runtime events the capture recorded beside its stacks (GC pauses,
    /// lock waits), in time order (P4-025).
    pub timeline: Vec<RuntimeEvent>,
    /// Events past [`MAX_EVENTS`].
    pub timeline_dropped: u64,
}

/// One thread's share of a profile's weight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadShare {
    pub name: String,
    pub weight: u64,
}

/// What a runtime event is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    /// A garbage collection (its pause time).
    GcPause,
    /// A thread waited to enter a monitor or lock another thread held.
    LockWait,
}

impl EventKind {
    pub fn label(self) -> &'static str {
        match self {
            EventKind::GcPause => "GC pause",
            EventKind::LockWait => "Lock wait",
        }
    }
}

/// A runtime event on the profile's timeline, as the runtime recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeEvent {
    pub kind: EventKind,
    /// From the first event of the capture.
    pub start_ns: u64,
    pub duration_ns: u64,
    /// The thread it happened on, when known.
    pub thread: Option<String>,
    /// The collector and cause, or the lock's class, as recorded.
    pub detail: String,
    /// Where the waiting thread was (frame ids, outermost first), when
    /// recorded.
    pub stack: Vec<u32>,
}

/// The root's frame index (a synthetic "all" frame).
pub const ROOT_FRAME: u32 = 0;

/// Why a capture could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError(pub String);

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReadError {}

fn err<T>(why: impl Into<String>) -> Result<T, ReadError> {
    Err(ReadError(why.into()))
}

/// Builds a profile from stacks, outermost frame first.
pub(crate) struct Builder {
    format: Format,
    unit: Unit,
    frames: Vec<Frame>,
    frame_ids: HashMap<Frame, u32>,
    nodes: Vec<Node>,
    edges: HashMap<(u32, u32), u32>,
    stacks: u64,
    dropped: u64,
    threads: HashMap<String, u64>,
    threads_cut: u64,
    timeline: Vec<RuntimeEvent>,
    timeline_dropped: u64,
}

impl Builder {
    pub(crate) fn new(format: Format, unit: Unit) -> Self {
        let root = Frame {
            name: "all".into(),
            file: None,
            line: None,
            known: true,
        };
        Self {
            format,
            unit,
            frame_ids: HashMap::from([(root.clone(), ROOT_FRAME)]),
            frames: vec![root],
            nodes: vec![Node {
                frame: ROOT_FRAME,
                parent: None,
                children: Vec::new(),
                self_weight: 0,
                total_weight: 0,
            }],
            edges: HashMap::new(),
            stacks: 0,
            dropped: 0,
            threads: HashMap::new(),
            threads_cut: 0,
            timeline: Vec::new(),
            timeline_dropped: 0,
        }
    }

    /// Weight added so far.
    pub(crate) fn total(&self) -> u64 {
        self.nodes[0].total_weight
    }

    /// Count `weight` for the thread `name`.
    pub(crate) fn thread(&mut self, name: &str, weight: u64) {
        if let Some(w) = self.threads.get_mut(name) {
            *w = w.saturating_add(weight);
        } else if self.threads.len() < MAX_THREADS {
            self.threads.insert(clip(name), weight);
        } else {
            self.threads_cut = self.threads_cut.saturating_add(weight);
        }
    }

    /// Keep a runtime event, while there is room.
    pub(crate) fn event(&mut self, event: RuntimeEvent) {
        if self.timeline.len() < MAX_EVENTS {
            self.timeline.push(event);
        } else {
            self.timeline_dropped += 1;
        }
    }

    /// The id of `frame`, or `None` when the frame bound is reached.
    pub(crate) fn frame(&mut self, frame: Frame) -> Option<u32> {
        if let Some(id) = self.frame_ids.get(&frame) {
            return Some(*id);
        }
        if self.frames.len() >= MAX_FRAMES {
            return None;
        }
        let id = u32::try_from(self.frames.len()).ok()?;
        self.frame_ids.insert(frame.clone(), id);
        self.frames.push(frame);
        Some(id)
    }

    /// Add `weight` along `stack` (frame ids, outermost first).
    pub(crate) fn add(&mut self, stack: &[u32], weight: u64) -> Result<(), ReadError> {
        if self.stacks >= MAX_STACKS as u64 {
            self.dropped += 1;
            return Ok(());
        }
        self.stacks += 1;
        if weight == 0 {
            return Ok(());
        }
        let mut node = 0u32;
        self.nodes[0].total_weight = self.nodes[0].total_weight.saturating_add(weight);
        let mut cut = false;
        for (depth, frame) in stack.iter().enumerate() {
            if depth >= MAX_DEPTH {
                cut = true;
                break;
            }
            let next = match self.edges.get(&(node, *frame)) {
                Some(n) => *n,
                None => {
                    if self.nodes.len() >= MAX_NODES {
                        cut = true;
                        break;
                    }
                    let id = u32::try_from(self.nodes.len())
                        .map_err(|_| ReadError("too many nodes".into()))?;
                    self.nodes.push(Node {
                        frame: *frame,
                        parent: Some(node),
                        children: Vec::new(),
                        self_weight: 0,
                        total_weight: 0,
                    });
                    self.nodes[node as usize].children.push(id);
                    self.edges.insert((node, *frame), id);
                    id
                }
            };
            node = next;
            let n = &mut self.nodes[node as usize];
            n.total_weight = n.total_weight.saturating_add(weight);
        }
        if cut {
            self.dropped += 1;
        }
        let n = &mut self.nodes[node as usize];
        n.self_weight = n.self_weight.saturating_add(weight);
        Ok(())
    }

    pub(crate) fn dropped(&mut self, count: u64) {
        self.dropped = self.dropped.saturating_add(count);
    }

    pub(crate) fn finish(self, name: Option<String>, duration_ns: Option<u64>) -> Profile {
        let mut threads: Vec<ThreadShare> = self
            .threads
            .into_iter()
            .map(|(name, weight)| ThreadShare { name, weight })
            .collect();
        threads.sort_by(|a, b| b.weight.cmp(&a.weight).then_with(|| a.name.cmp(&b.name)));
        let mut timeline = self.timeline;
        timeline.sort_by_key(|e| e.start_ns);
        Profile {
            threads,
            threads_cut: self.threads_cut,
            timeline,
            timeline_dropped: self.timeline_dropped,
            format: self.format,
            unit: self.unit,
            name: name.map(|n| clip(&n)),
            frames: self.frames,
            nodes: self.nodes,
            stacks: self.stacks,
            dropped: self.dropped,
            duration_ns,
        }
    }
}

/// Read a capture, telling the format from its content (and `name`'s
/// extension when the content alone does not say).
pub fn read(bytes: &[u8], name: &str) -> Result<Profile, ReadError> {
    if bytes.len() > MAX_CAPTURE_BYTES {
        return err(format!(
            "the capture is {} MiB; at most {} MiB is read",
            bytes.len() / (1024 * 1024),
            MAX_CAPTURE_BYTES / (1024 * 1024)
        ));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| ReadError("not UTF-8 text".into()))?;
    let start = text.trim_start();
    if start.starts_with('{') {
        if start.contains("\"$schema\"") && start.contains("speedscope") {
            return speedscope::read(text);
        }
        if name.ends_with(".speedscope.json") {
            return speedscope::read(text);
        }
        if heap::detect(start) || name.ends_with(".heapprofile") {
            return heap::read(text);
        }
        if jfr::detect(start) {
            return jfr::read(text);
        }
        return chrome::read(text);
    }
    if start.starts_with('[') {
        return err("a JSON array is not a CPU profile (a trace-event file is not supported)");
    }
    if jfr::detect_text(start) {
        return jfr::read_text(text);
    }
    if massif::detect(start) {
        return massif::read(text);
    }
    if perf::detect(text) {
        return perf::read(text);
    }
    folded::read(text)
}

/// A function's share of a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotspot {
    pub frame: u32,
    /// Weight of samples where it was the innermost frame.
    pub self_weight: u64,
    /// Weight of samples it was on the stack for, counted once per sample
    /// even when it recurses.
    pub total_weight: u64,
}

impl Profile {
    pub fn total(&self) -> u64 {
        self.nodes[0].total_weight
    }

    pub fn frame(&self, id: u32) -> &Frame {
        &self.frames[id as usize]
    }

    /// Functions by self weight (then total), heaviest first, at most
    /// `limit`. A function that ran at several lines is one entry, whose
    /// frame is its heaviest line.
    pub fn hotspots(&self, limit: usize) -> Vec<Hotspot> {
        let functions = self.functions();
        let mut self_w: HashMap<u32, u64> = HashMap::new();
        let mut total_w: HashMap<u32, u64> = HashMap::new();
        // Each frame's own (total, self), to name a function's heaviest.
        let mut places: HashMap<u32, (u64, u64)> = HashMap::new();
        // Depth-first, counting how often each function is on the current
        // path, so a recursive one's total is counted once per path.
        let mut on_path: HashMap<u32, u32> = HashMap::new();
        let mut place_on_path: HashMap<u32, u32> = HashMap::new();
        // (node, entering): leave events undo the path count.
        let mut stack: Vec<(u32, bool)> = vec![(0, true)];
        while let Some((id, entering)) = stack.pop() {
            let node = &self.nodes[id as usize];
            let function = functions[node.frame as usize];
            if !entering {
                if let Some(c) = on_path.get_mut(&function) {
                    *c -= 1;
                }
                if let Some(c) = place_on_path.get_mut(&node.frame) {
                    *c -= 1;
                }
                continue;
            }
            if id != 0 {
                *self_w.entry(function).or_default() += node.self_weight;
                let place = places.entry(node.frame).or_default();
                place.1 += node.self_weight;
                let count = place_on_path.entry(node.frame).or_default();
                if *count == 0 {
                    place.0 += node.total_weight;
                }
                *count += 1;
                let count = on_path.entry(function).or_default();
                if *count == 0 {
                    *total_w.entry(function).or_default() += node.total_weight;
                }
                *count += 1;
                stack.push((id, false));
            }
            for child in &node.children {
                stack.push((*child, true));
            }
        }
        let mut heaviest: HashMap<u32, ((u64, u64), u32)> = HashMap::new();
        for (frame, weight) in places {
            let best = heaviest
                .entry(functions[frame as usize])
                .or_insert((weight, frame));
            if weight > best.0 || (weight == best.0 && frame < best.1) {
                *best = (weight, frame);
            }
        }
        let mut out: Vec<Hotspot> = total_w
            .into_iter()
            .map(|(function, total_weight)| Hotspot {
                frame: heaviest.get(&function).map_or(function, |(_, f)| *f),
                self_weight: self_w.get(&function).copied().unwrap_or(0),
                total_weight,
            })
            .collect();
        out.sort_by(|a, b| {
            b.self_weight
                .cmp(&a.self_weight)
                .then(b.total_weight.cmp(&a.total_weight))
                .then(a.frame.cmp(&b.frame))
        });
        out.truncate(limit);
        out
    }

    /// For each frame, the first frame of the same function.
    fn functions(&self) -> Vec<u32> {
        let places = self.format.lines_are_places();
        let mut first: HashMap<(&str, Option<&str>), u32> = HashMap::new();
        (0u32..)
            .zip(&self.frames)
            .map(|(id, f)| {
                if places {
                    *first.entry((&f.name, f.file.as_deref())).or_insert(id)
                } else {
                    id
                }
            })
            .collect()
    }

    /// The flame graph: one rectangle per node at least `min_fraction` of
    /// the total wide, as offsets and widths in weight units (the
    /// frontend scales them), children ordered by frame name. At most
    /// [`MAX_FLAME_RECTS`]; the flag says whether more were left out.
    pub fn flame(&self, min_fraction: f64) -> (Vec<FlameRect>, bool) {
        let total = self.total();
        let min = (total as f64 * min_fraction.max(0.0)).ceil() as u64;
        let mut out = Vec::new();
        let mut more = false;
        let mut stack = vec![(0u32, 0u32, 0u64)];
        while let Some((id, depth, x)) = stack.pop() {
            let node = &self.nodes[id as usize];
            if node.total_weight < min.max(1) && id != 0 {
                continue;
            }
            if out.len() >= MAX_FLAME_RECTS {
                more = true;
                break;
            }
            out.push(FlameRect {
                node: id,
                depth,
                x,
                width: node.total_weight,
            });
            let mut children = node.children.clone();
            children.sort_by(|a, b| {
                let fa = self.frame(self.nodes[*a as usize].frame);
                let fb = self.frame(self.nodes[*b as usize].frame);
                fa.name.cmp(&fb.name).then(a.cmp(b))
            });
            let mut offset = x;
            let mut placed = Vec::new();
            for child in children {
                placed.push((child, depth + 1, offset));
                offset += self.nodes[child as usize].total_weight;
            }
            // Pushed in reverse so the layout comes out left to right.
            stack.extend(placed.into_iter().rev());
        }
        (out, more)
    }

    /// The path of frames from the root to `node` (outermost first).
    pub fn path(&self, node: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut at = Some(node);
        while let Some(id) = at {
            if id == 0 {
                break;
            }
            let n = &self.nodes[id as usize];
            out.push(n.frame);
            at = n.parent;
        }
        out.reverse();
        out
    }
}

/// One rectangle of a flame graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlameRect {
    pub node: u32,
    /// 0 for the root.
    pub depth: u32,
    /// Offset from the left, in weight units.
    pub x: u64,
    pub width: u64,
}

/// One function's share in two profiles.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameDelta {
    pub name: String,
    pub file: Option<String>,
    /// Self weight as a fraction of each profile's total.
    pub before: f64,
    pub after: f64,
}

/// Why two profiles are not compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incomparable(pub Vec<String>);

impl fmt::Display for Incomparable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.join("; "))
    }
}

/// Compare two profiles by each function's share of its profile's total
/// self weight, largest change first. Refused when they count different
/// things or one is empty.
pub fn compare(before: &Profile, after: &Profile) -> Result<Vec<FrameDelta>, Incomparable> {
    let mut why = Vec::new();
    if before.unit != after.unit {
        why.push(format!(
            "one counts {} and the other {}",
            before.unit.label(),
            after.unit.label()
        ));
    }
    if before.total() == 0 || after.total() == 0 {
        why.push("a profile has no samples".into());
    }
    if !why.is_empty() {
        return Err(Incomparable(why));
    }
    let shares = |p: &Profile| -> HashMap<(String, Option<String>), f64> {
        let total = p.total() as f64;
        let mut out: HashMap<(String, Option<String>), f64> = HashMap::new();
        for h in p.hotspots(usize::MAX) {
            let f = p.frame(h.frame);
            *out.entry((f.name.clone(), f.file.clone())).or_default() +=
                h.self_weight as f64 / total;
        }
        out
    };
    let a = shares(before);
    let b = shares(after);
    let mut keys: Vec<_> = a.keys().chain(b.keys()).cloned().collect();
    keys.sort();
    keys.dedup();
    let mut out: Vec<FrameDelta> = keys
        .into_iter()
        .map(|k| FrameDelta {
            before: a.get(&k).copied().unwrap_or(0.0),
            after: b.get(&k).copied().unwrap_or(0.0),
            name: k.0,
            file: k.1,
        })
        .collect();
    out.sort_by(|x, y| {
        (y.after - y.before)
            .abs()
            .total_cmp(&(x.after - x.before).abs())
            .then_with(|| x.name.cmp(&y.name))
    });
    Ok(out)
}
