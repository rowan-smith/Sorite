//! Streams and measurements (DS-003, ADR 0067): text a resource keeps
//! writing, and numbers it has over time.
//!
//! A stream runs while somebody looks at it, [`STREAM_GRACE`] longer, or
//! until the person no longer keeps it open. Its lines are cleaned and
//! known secrets hidden on the provider's thread, before anything keeps
//! them; the session moves them into an output channel at most once per
//! [`STREAM_INTERVAL`]. What comes faster than that is dropped, oldest
//! first, and the numbers of the lines say how much. Hiding known secrets is no promise
//! about what a program writes.
//!
//! Measuring runs only while a chart is on screen: one sampler for each
//! connection, over the resources shown.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::services::{LineCleaner, LineSink, SampleSink, ServiceProvider};
use ide_contracts::{
    CancelToken, ContractError, LineLevel, MetricUnit, NodeId, ServiceClass, ServiceConnectionId,
    service_line,
};

use ide_process::redaction::{LineRedactor, Profile};

use super::{ConnectionState, Follows, IDLE_GRACE, ServicesState};
use crate::Ide;
use crate::invalidations::{Invalidation, RegistryKind};
use crate::subsystem::Cx;

/// Streams of one connection, those that ended and still show their text
/// included.
pub const MAX_STREAMS: usize = 16;
/// Streams running over every connection: half of the output channels, so
/// services cannot push out everything else.
pub const MAX_STREAMS_ALL: usize = 32;
/// Threads of streams, those told to stop that did not return included.
const MAX_STREAM_THREADS: usize = 40;
/// Lines are moved to the output channel at most this often.
pub const STREAM_INTERVAL: Duration = Duration::from_millis(100);
/// A stream nobody looks at goes on for this long, so that a glance
/// elsewhere does not start it again.
pub const STREAM_GRACE: Duration = Duration::from_secs(5);
/// Longest line kept, in bytes: as long as the output channels keep.
const MAX_LINE: usize = 2000;
/// Measurements kept of one series.
pub const MAX_SAMPLES: usize = 120;
/// Series of one connection.
pub const MAX_SERIES: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamState {
    Following,
    /// Nobody looked: what was read is still there. Opening it again
    /// starts over.
    Left,
    /// The service has no more to say.
    Ended,
    Failed(String),
}

/// A stream as a view shows it. Its text is the output channel `channel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamView {
    pub id: u64,
    pub connection: ServiceConnectionId,
    pub node: NodeId,
    /// The declared stream.
    pub stream: String,
    pub title: String,
    /// With its connection and resource, as the channel is called.
    pub label: String,
    pub channel: String,
    /// Grows when it starts over: what was read before is gone.
    pub run: u64,
    pub state: StreamState,
    /// It goes on while nobody looks.
    pub kept: bool,
}

struct Stream {
    view: StreamView,
    viewed: bool,
    live: Option<(u64, CancelToken)>,
    sink: Option<LineSink>,
    next_take: Option<Instant>,
    leave_at: Option<Instant>,
}

/// Every stream, and the output channels to forget.
#[derive(Default)]
pub(super) struct Streams {
    all: BTreeMap<u64, Stream>,
    emptied: Vec<String>,
    closed: Vec<String>,
}

impl Streams {
    /// Whether the person keeps a running stream of `id` open.
    pub(super) fn kept(&self, id: ServiceConnectionId) -> bool {
        self.all
            .values()
            .any(|s| s.view.connection == id && s.view.kept && s.live.is_some())
    }

    pub(super) fn next_deadline(&self) -> Option<Instant> {
        self.all
            .values()
            .flat_map(|s| {
                let lines = s
                    .sink
                    .as_ref()
                    .filter(|sink| sink.has_lines())
                    .and(s.next_take);
                [lines, s.leave_at]
            })
            .flatten()
            .min()
    }

    fn remove(&mut self, id: u64) {
        if let Some(s) = self.all.remove(&id) {
            if let Some((_, cancel)) = s.live {
                cancel.cancel();
            }
            self.closed.push(s.view.channel);
        }
    }

    /// The stream to give up for a new one: the oldest nobody looks at or
    /// keeps.
    fn spare(&self, which: impl Fn(&Stream) -> bool) -> Option<u64> {
        self.all
            .iter()
            .find(|(_, s)| !s.viewed && !s.view.kept && which(s))
            .map(|(id, _)| *id)
    }
}

/// What a connection measures.
pub(super) struct Sampler {
    nodes: Vec<NodeId>,
    live: Option<(u64, CancelToken)>,
    sink: SampleSink,
    series: BTreeMap<(NodeId, String), VecDeque<f64>>,
    ended: Option<String>,
}

/// A metric of one resource over time, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesView {
    pub metric: String,
    pub title: String,
    pub unit: MetricUnit,
    pub samples: Vec<f64>,
}

/// The measurements of one resource.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MeasuredView {
    pub series: Vec<SeriesView>,
    /// Why nothing more comes, when so.
    pub ended: Option<String>,
}

/// Escape sequences of terminals, and what a carriage return overwrote,
/// taken out.
fn plain(text: &str) -> String {
    let text = text.trim_end_matches(['\r', '\n']);
    let text = text.rsplit('\r').next().unwrap_or(text);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // A title or link: to the bell, or to `ESC \`.
                Some(']') => {
                    let mut escape = false;
                    for c in chars.by_ref() {
                        if c == '\u{7}' || (escape && c == '\\') {
                            break;
                        }
                        escape = c == '\u{1b}';
                    }
                }
                _ => {}
            },
            '\t' => out.push(c),
            '\n' => out.push(' '),
            c if c.is_control() || ide_contracts::reorders_text(c) => {}
            c => out.push(c),
        }
    }
    out
}

/// What cleans a stream's lines, in order: it knows when it is inside a
/// private key.
fn cleaner() -> LineCleaner {
    /// Longest line looked at; the rest is not kept.
    const LOOKED_AT: usize = 16 * 1024;
    let mut redactor = LineRedactor::new(Profile::Log);
    Box::new(move |text| {
        let mut end = text.len().min(LOOKED_AT);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        let mut line = redactor.line(&plain(&text[..end]))?;
        if line.len() > MAX_LINE || end < text.len() {
            let mut end = line.len().min(MAX_LINE - '…'.len_utf8());
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            line.truncate(end);
            line.push('…');
        }
        Some(line)
    })
}

impl ServicesState {
    // ---- streams ----------------------------------------------------------

    fn open_stream(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        node: &NodeId,
        stream: &str,
    ) -> Result<u64, ContractError> {
        let known =
            self.streams.all.values().find(|s| {
                s.view.connection == id && s.view.node == *node && s.view.stream == stream
            });
        if let Some(s) = known {
            let known = s.view.id;
            if s.view.state == StreamState::Left {
                self.start_stream(cx, known)?;
            }
            return Ok(known);
        }
        let c = self.connections.get(&id).ok_or(ContractError::Stale)?;
        let n = c.node(node).ok_or(ContractError::Stale)?;
        let declared = self
            .descriptor(&c.kind)
            .and_then(|k| k.stream(stream))
            .filter(|s| s.kinds.contains(&n.kind))
            .ok_or(ContractError::Unsupported)?;
        let label = format!("{}: {}, {}", c.name, n.label, declared.title);
        let title = declared.title.clone();
        let of = |s: &Stream| s.view.connection == id;
        if self.streams.all.values().filter(|s| of(s)).count() >= MAX_STREAMS {
            let spare = self
                .streams
                .spare(of)
                .ok_or_else(|| ContractError::limit("streams of one service"))?;
            self.streams.remove(spare);
        }
        let number = self.id();
        self.streams.all.insert(
            number,
            Stream {
                view: StreamView {
                    label,
                    id: number,
                    connection: id,
                    node: node.clone(),
                    stream: stream.to_owned(),
                    title,
                    channel: format!("services/{}/{number}", id.0),
                    run: 0,
                    state: StreamState::Left,
                    kept: false,
                },
                viewed: false,
                live: None,
                sink: None,
                next_take: None,
                leave_at: None,
            },
        );
        self.start_stream(cx, number).inspect_err(|_| {
            self.streams.all.remove(&number);
        })?;
        Ok(number)
    }

    /// Start `number`, or start it over.
    fn start_stream(&mut self, cx: &mut Cx<'_>, number: u64) -> Result<(), ContractError> {
        let Some(s) = self.streams.all.get(&number) else {
            return Err(ContractError::Stale);
        };
        let (id, node, stream) = (
            s.view.connection,
            s.view.node.clone(),
            s.view.stream.clone(),
        );
        let c = self.connections.get(&id).ok_or(ContractError::Stale)?;
        if !matches!(c.state, ConnectionState::Connected(_)) {
            return Err(ContractError::Unavailable {
                reason: format!("{} is not connected", c.name),
            });
        }
        if !c.holds(ServiceClass::Inspect) {
            return Err(ContractError::Denied {
                reason: format!("{} may not be read", c.name),
                needs: None,
            });
        }
        if let Some((_, cancel)) = self
            .streams
            .all
            .get_mut(&number)
            .and_then(|s| s.live.take())
        {
            cancel.cancel();
        }
        if self
            .streams
            .all
            .values()
            .filter(|s| s.live.is_some())
            .count()
            >= MAX_STREAMS_ALL
        {
            let spare = self
                .streams
                .spare(|s| s.live.is_some())
                .ok_or_else(|| ContractError::limit("streams"))?;
            self.streams.remove(spare);
        }
        if self.following(|f| matches!(f, Follows::Stream(_))) >= MAX_STREAM_THREADS {
            return Err(ContractError::limit("streams that did not stop yet"));
        }
        let sink = LineSink::new(Arc::clone(cx.waker), cleaner());
        let lines = sink.clone();
        let live = self.follow(
            cx,
            id,
            Follows::Stream(number),
            move |provider: &dyn ServiceProvider, context, to| {
                provider.stream(context, to, &node, &stream, &lines)
            },
        )?;
        let s = self.streams.all.get_mut(&number).expect("found above");
        s.live = Some(live);
        s.sink = Some(sink);
        s.view.state = StreamState::Following;
        s.view.run += 1;
        // Until a view says it shows it, only for as long as a glance.
        s.leave_at = (!s.viewed && !s.view.kept).then(|| cx.now + STREAM_GRACE);
        if s.view.run > 1 {
            let channel = s.view.channel.clone();
            self.streams.emptied.push(channel);
        }
        cx.mark(Invalidation::ServiceSamples { connection: id });
        Ok(())
    }

    /// The streams on screen now; the others are left after a while.
    pub(super) fn view_streams(&mut self, cx: &mut Cx<'_>, shown: &BTreeSet<u64>) {
        for (id, s) in &mut self.streams.all {
            let viewed = shown.contains(id);
            if viewed != s.viewed {
                s.viewed = viewed;
                s.leave_at =
                    (!viewed && !s.view.kept && s.live.is_some()).then(|| cx.now + STREAM_GRACE);
            }
        }
    }

    fn keep_stream(&mut self, cx: &mut Cx<'_>, number: u64, keep: bool) {
        let Some(s) = self.streams.all.get_mut(&number) else {
            return;
        };
        if s.view.kept == keep {
            return;
        }
        s.view.kept = keep;
        s.leave_at = (!keep && !s.viewed && s.live.is_some()).then(|| cx.now + STREAM_GRACE);
        cx.mark(Invalidation::ServiceSamples {
            connection: s.view.connection,
        });
        self.idle_after_streams(cx);
    }

    /// With nothing shown, a connection was held only by a kept stream.
    fn idle_after_streams(&mut self, cx: &Cx<'_>) {
        if !self.shown && self.idle_at.is_none() {
            self.idle_at = Some(cx.now + IDLE_GRACE);
        }
    }

    pub(super) fn leave_streams(&mut self, cx: &mut Cx<'_>) {
        for s in self.streams.all.values_mut() {
            if s.leave_at.is_some_and(|at| cx.now >= at) {
                s.leave_at = None;
                if let Some((_, cancel)) = s.live.take() {
                    cancel.cancel();
                    s.view.state = StreamState::Left;
                    cx.mark(Invalidation::ServiceSamples {
                        connection: s.view.connection,
                    });
                }
            }
        }
    }

    pub(super) fn stream_ended(
        &mut self,
        cx: &mut Cx<'_>,
        number: u64,
        ticket: u64,
        result: Result<(), ContractError>,
    ) {
        let Some(s) = self
            .streams
            .all
            .get_mut(&number)
            .filter(|s| s.live.as_ref().is_some_and(|(t, _)| *t == ticket))
        else {
            return; // Left, or started over.
        };
        s.live = None;
        s.leave_at = None;
        s.view.state = match result {
            Ok(()) => StreamState::Ended,
            Err(err) => StreamState::Failed(service_line(&err.to_string())),
        };
        cx.mark(Invalidation::ServiceSamples {
            connection: s.view.connection,
        });
        self.idle_after_streams(cx);
    }

    /// The connection was let go: its streams stop and their text goes.
    pub(super) fn close_streams(&mut self, id: ServiceConnectionId) {
        let of: Vec<u64> = self
            .streams
            .all
            .iter()
            .filter(|(_, s)| s.view.connection == id)
            .map(|(n, _)| *n)
            .collect();
        for number in of {
            self.streams.remove(number);
        }
    }

    // ---- measuring --------------------------------------------------------

    fn measure(&mut self, cx: &mut Cx<'_>, id: ServiceConnectionId, nodes: &[NodeId]) {
        let Some(c) = self.connections.get(&id) else {
            return;
        };
        let Some(kind) = self.descriptor(&c.kind) else {
            return;
        };
        let mut wanted: Vec<NodeId> = Vec::new();
        let mut series = 0;
        if self.shown
            && matches!(c.state, ConnectionState::Connected(_))
            && c.holds(ServiceClass::Inspect)
        {
            for node in nodes {
                let Some(n) = c.node(node) else { continue };
                let has = kind
                    .metrics
                    .iter()
                    .filter(|m| m.kinds.contains(&n.kind))
                    .count();
                if has == 0 || wanted.contains(node) {
                    continue;
                }
                if series + has > MAX_SERIES {
                    break;
                }
                series += has;
                wanted.push(node.clone());
            }
        }
        if c.sampler.as_ref().map_or(&[][..], |s| &s.nodes) == wanted {
            return;
        }
        // What stays on screen keeps its past.
        let series = self
            .connections
            .get_mut(&id)
            .and_then(|c| c.sampler.as_mut())
            .map(|s| std::mem::take(&mut s.series))
            .unwrap_or_default()
            .into_iter()
            .filter(|((node, _), _)| wanted.contains(node))
            .collect();
        self.stop_measuring(id);
        cx.mark(Invalidation::ServiceSamples { connection: id });
        if wanted.is_empty() {
            return;
        }
        let sink = SampleSink::new(Arc::clone(cx.waker));
        let (reports, of) = (sink.clone(), wanted.clone());
        let live = self.follow(
            cx,
            id,
            Follows::Samples,
            move |provider: &dyn ServiceProvider, context, to| {
                provider.sample(context, to, &of, &reports)
            },
        );
        if let Some(c) = self.connections.get_mut(&id) {
            let ended = live.as_ref().err().map(|e| service_line(&e.to_string()));
            c.sampler = Some(Sampler {
                nodes: wanted,
                live: live.ok(),
                sink,
                series,
                ended,
            });
        }
    }

    pub(super) fn stop_measuring(&mut self, id: ServiceConnectionId) {
        if let Some((_, cancel)) = self
            .connections
            .get_mut(&id)
            .and_then(|c| c.sampler.take())
            .and_then(|s| s.live)
        {
            cancel.cancel();
        }
    }

    pub(super) fn stop_all_measuring(&mut self, cx: &mut Cx<'_>) {
        let ids: Vec<_> = self
            .connections
            .iter()
            .filter(|(_, c)| c.sampler.is_some())
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.stop_measuring(id);
            cx.mark(Invalidation::ServiceSamples { connection: id });
        }
    }

    pub(super) fn measuring_ended(
        &mut self,
        cx: &mut Cx<'_>,
        id: ServiceConnectionId,
        ticket: u64,
        result: Result<(), ContractError>,
    ) {
        if let Some(s) = self
            .connections
            .get_mut(&id)
            .and_then(|c| c.sampler.as_mut())
            .filter(|s| s.live.as_ref().is_some_and(|(t, _)| *t == ticket))
        {
            s.live = None;
            s.ended = Some(match result {
                Ok(()) => "The service stopped measuring.".into(),
                Err(ContractError::Unsupported) => "This service does not measure.".into(),
                Err(err) => service_line(&err.to_string()),
            });
            cx.mark(Invalidation::ServiceSamples { connection: id });
        }
    }

    pub(super) fn take_samples(&mut self, cx: &mut Cx<'_>) {
        for (id, c) in &mut self.connections {
            let Some(sampler) = &mut c.sampler else {
                continue;
            };
            let samples = sampler.sink.take();
            if samples.is_empty() {
                continue;
            }
            let metrics = self.kinds.get(&c.kind).map(|k| &k.descriptor.metrics);
            for s in samples {
                let declared = metrics.is_some_and(|m| m.iter().any(|m| m.id == s.metric));
                if !declared || !sampler.nodes.contains(&s.node) {
                    continue;
                }
                let ring = sampler.series.entry((s.node, s.metric)).or_default();
                if ring.len() == MAX_SAMPLES {
                    ring.pop_front();
                }
                ring.push_back(s.value);
            }
            cx.mark(Invalidation::ServiceSamples { connection: *id });
        }
    }
}

impl Ide {
    /// Follow a declared stream of a resource; one that is open already is
    /// returned as it is. It runs while [`Ide::service_streams_shown`]
    /// names it, or the person keeps it open.
    pub fn service_open_stream(
        &mut self,
        id: ServiceConnectionId,
        node: &NodeId,
        stream: &str,
    ) -> Result<u64, ContractError> {
        self.with_services(|state, cx| state.open_stream(cx, id, node, stream))
    }

    /// Read a stream from its start again.
    pub fn service_restart_stream(&mut self, stream: u64) -> Result<(), ContractError> {
        self.with_services(|state, cx| state.start_stream(cx, stream))
    }

    /// The streams on screen now, all of them.
    pub fn service_streams_shown(&mut self, streams: &BTreeSet<u64>) {
        let same = self
            .service_connections
            .streams
            .all
            .iter()
            .all(|(id, s)| s.viewed == streams.contains(id));
        if !same {
            self.with_services(|state, cx| state.view_streams(cx, streams));
        }
    }

    /// Go on with a stream while nobody looks, or no longer.
    pub fn service_keep_stream(&mut self, stream: u64, keep: bool) {
        self.with_services(|state, cx| state.keep_stream(cx, stream, keep));
    }

    pub fn service_stream(&self, stream: u64) -> Option<&StreamView> {
        self.service_connections
            .streams
            .all
            .get(&stream)
            .map(|s| &s.view)
    }

    pub fn service_streams(&self) -> impl Iterator<Item = &StreamView> {
        self.service_connections
            .streams
            .all
            .values()
            .map(|s| &s.view)
    }

    /// The resources of `id` whose measurements are on screen; none stops
    /// measuring at once and forgets what was measured. Cheap when nothing
    /// changed.
    pub fn service_measure(&mut self, id: ServiceConnectionId, nodes: &[NodeId]) {
        self.with_services(|state, cx| state.measure(cx, id, nodes));
    }

    pub fn service_measured(&self, id: ServiceConnectionId, node: &NodeId) -> MeasuredView {
        let state = &self.service_connections;
        let Some(c) = state.connections.get(&id) else {
            return MeasuredView::default();
        };
        let (Some(sampler), Some(kind)) = (&c.sampler, state.descriptor(&c.kind)) else {
            return MeasuredView::default();
        };
        let series = kind
            .metrics
            .iter()
            .filter_map(|m| {
                let ring = sampler.series.get(&(node.clone(), m.id.clone()))?;
                Some(SeriesView {
                    metric: m.id.clone(),
                    title: m.title.clone(),
                    unit: m.unit,
                    samples: ring.iter().copied().collect(),
                })
            })
            .collect();
        MeasuredView {
            series,
            ended: sampler.ended.clone(),
        }
    }

    /// Forget the output of streams that are gone or start over.
    pub(crate) fn services_forget_output(&mut self) {
        let streams = &mut self.service_connections.streams;
        if streams.closed.is_empty() && streams.emptied.is_empty() {
            return;
        }
        let (closed, emptied) = (
            std::mem::take(&mut streams.closed),
            std::mem::take(&mut streams.emptied),
        );
        for channel in emptied {
            self.output.empty(&channel);
            self.mark(Invalidation::Output { channel });
        }
        for channel in closed {
            if self.output.remove(&channel) {
                self.mark(Invalidation::Registry {
                    registry: RegistryKind::OutputChannels,
                });
                self.mark(Invalidation::Output { channel });
            }
        }
    }

    /// Move what streams wrote into their output channels. Once per turn.
    pub(crate) fn services_stream_output(&mut self) {
        use crate::output::{MAX_LINE_BYTES, OutputLevel};
        const { assert!(MAX_LINE == MAX_LINE_BYTES) };
        self.services_forget_output();
        let now = Instant::now();
        let mut batches = Vec::new();
        for s in self.service_connections.streams.all.values_mut() {
            let Some(sink) = &s.sink else { continue };
            if s.view.state == StreamState::Left {
                s.sink = None; // What came after it was left is not wanted.
                continue;
            }
            if s.next_take.is_some_and(|at| now < at) || !sink.has_lines() {
                continue;
            }
            s.next_take = Some(now + STREAM_INTERVAL);
            batches.push((s.view.channel.clone(), s.view.label.clone(), sink.take()));
        }
        for (channel, label, pending) in batches {
            let lines = pending.lines.into_iter().map(|l| {
                let level = match l.level {
                    LineLevel::Normal => OutputLevel::Info,
                    LineLevel::Error => OutputLevel::Stderr,
                };
                (level, l.at, l.text)
            });
            let appended = self
                .output
                .extend_service(&channel, &label, pending.dropped, lines);
            if appended.registry_changed {
                self.mark(Invalidation::Registry {
                    registry: RegistryKind::OutputChannels,
                });
            }
            self.mark(Invalidation::Output { channel });
        }
    }

    /// End the time a stream goes on after nobody looks, now.
    #[cfg(any(test, feature = "testing"))]
    pub fn service_streams_leave_now_for_test(&mut self) {
        for s in self.service_connections.streams.all.values_mut() {
            if let Some(at) = &mut s.leave_at {
                *at = Instant::now();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_lose_terminal_codes_and_known_secrets() {
        let mut clean = cleaner();
        let mut c = |t: &str| clean(t);
        assert_eq!(c("\u{1b}[31mred\u{1b}[0m\tok\r\n").unwrap(), "red\tok");
        assert_eq!(c("10%\r55%\r100%").unwrap(), "100%");
        assert_eq!(
            c("\u{1b}]8;;http://x\u{1b}\\link\u{1b}]0;t\u{7}!").unwrap(),
            "link!"
        );
        assert_eq!(c("a\u{202e}b\nc").unwrap(), "ab c");
        let hidden = c("password=hunter2 user=mia").unwrap();
        assert!(!hidden.contains("hunter2"), "{hidden}");
        // A key goes with every line of it.
        assert!(
            c("-----BEGIN PRIVATE KEY-----")
                .unwrap()
                .contains("redacted")
        );
        assert_eq!(c("MIIEvQIBADANBg"), None);
        assert_eq!(c("-----END PRIVATE KEY-----"), None);
        assert_eq!(c("after").unwrap(), "after");
        // Long lines are cut at a character.
        let long = c(&"é".repeat(40_000)).unwrap();
        assert!(long.len() <= MAX_LINE && long.ends_with('…'));
    }
}
