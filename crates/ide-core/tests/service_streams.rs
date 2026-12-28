//! Streams and measurements of services (DS-003): bounded whatever a
//! service writes, running only while somebody looks or keeps them open,
//! and gone with their connection.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::{ContractError, Invalidation, NodeId, ServiceConnectionId};
use ide_core::output::{MAX_BYTES, MAX_LINES, MAX_PAGE, OutputKind, OutputLevel, OutputLine};
use ide_core::services::synthetic::Control;
use ide_core::services::{ConnectionState, MAX_SAMPLES, MAX_SERIES, MAX_STREAMS, StreamState};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    ide: Ide,
    control: Arc<Control>,
    c: ServiceConnectionId,
}

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

/// A connected service whose workers and jobs were read.
fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    let control = ide.register_synthetic_service();
    let c = ide.connect_synthetic_service("Farm");
    ide.services_shown(true);
    let mut f = Fixture {
        _dir: dir,
        ide,
        control,
        c,
    };
    f.read();
    f
}

impl Fixture {
    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(&mut self.ide) {
            assert!(Instant::now() < deadline, "never: {what}");
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn read(&mut self) {
        let c = self.c;
        self.wait("connected", |ide| {
            matches!(
                ide.service_connections()[0].state,
                ConnectionState::Connected(_)
            )
        });
        for parent in [None, Some(id("workers")), Some(id("jobs"))] {
            self.wait("a list", |ide| {
                ide.service_expand(c, parent.as_ref());
                ide.service_children(c, parent.as_ref())
                    .is_some_and(|l| !l.loading)
            });
        }
    }

    /// Open a stream that is on screen.
    fn stream(&mut self, node: &str, stream: &str) -> u64 {
        let s = self
            .ide
            .service_open_stream(self.c, &id(node), stream)
            .unwrap();
        self.ide.service_streams_shown(&BTreeSet::from([s]));
        s
    }

    fn state(&self, stream: u64) -> StreamState {
        self.ide.service_stream(stream).unwrap().state.clone()
    }
}

fn lines(ide: &Ide, stream: u64) -> Vec<OutputLine> {
    let Some(view) = ide.service_stream(stream) else {
        return Vec::new();
    };
    let mut all: Vec<OutputLine> = Vec::new();
    loop {
        let after = all.last().map_or(0, |l| l.seq);
        let page = ide
            .output_since(&view.channel, after, MAX_PAGE)
            .unwrap_or_default();
        if page.lines.is_empty() {
            return all;
        }
        all.extend(page.lines);
    }
}

#[test]
fn a_stream_is_an_output_channel_with_the_times_the_service_gave() {
    let mut f = fixture();
    let s = f.stream("workers/0", "log");
    f.wait("its lines", |ide| lines(ide, s).len() == 40);
    let got = lines(&f.ide, s);
    assert_eq!(got[0].text, "workers/0: handled job 00700 in 12 ms");
    assert_eq!(got[0].level, OutputLevel::Info);
    assert_eq!(got[9].level, OutputLevel::Stderr);
    let gap = got[1].at.duration_since(got[0].at).unwrap();
    assert_eq!(gap, Duration::from_millis(1370));
    let view = f.ide.service_stream(s).unwrap().clone();
    assert_eq!(view.channel, format!("services/{}/{s}", f.c.0));
    let channel = f
        .ide
        .output_channels()
        .into_iter()
        .find(|c| c.id == view.channel)
        .unwrap();
    assert_eq!(channel.kind, OutputKind::Service);
    assert_eq!(channel.label, "Farm: mailer, Log");

    // It goes on, and secrets do not reach the channel.
    f.control.write("connecting with password=hunter2");
    f.wait("the line", |ide| lines(ide, s).len() == 41);
    let last = lines(&f.ide, s).pop().unwrap().text;
    assert!(last.contains("connecting with") && !last.contains("hunter2"));
    // The same stream again is the one that is open.
    assert_eq!(f.stream("workers/0", "log"), s);
    assert_eq!(f.control.stream_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_flood_keeps_the_newest_lines_within_the_limits_and_says_what_went() {
    let mut f = fixture();
    f.control.flood.store(200_000, Ordering::SeqCst);
    let s = f.stream("workers/0", "log");
    let control = Arc::clone(&f.control);
    // A reader that is slow: nothing is taken until all is written.
    let deadline = Instant::now() + Duration::from_secs(20);
    while control.open_streams() == 0 {
        assert!(Instant::now() < deadline, "never written");
        std::thread::sleep(Duration::from_millis(5));
    }
    f.wait("the end of it", |ide| {
        lines(ide, s)
            .last()
            .is_some_and(|l| l.text == "flood line 199999")
    });
    let got = lines(&f.ide, s);
    assert!(got.len() <= MAX_LINES);
    assert!(got.iter().map(|l| l.text.len()).sum::<usize>() <= MAX_BYTES);
    // Every line has a number, whether or not it was kept.
    assert_eq!(got.last().unwrap().seq, 200_040);
    f.control.write("still here");
    f.wait("the next line", |ide| {
        lines(ide, s).last().is_some_and(|l| l.text == "still here")
    });
}

#[test]
fn dropped_lines_are_counted_where_they_are_missing() {
    let mut f = fixture();
    let s = f.stream("workers/0", "log");
    f.wait("its lines", |ide| lines(ide, s).len() == 40);
    for i in 0..MAX_LINES + 25 {
        f.control.write(&format!("{i}"));
    }
    f.wait("the end of it", |ide| {
        lines(ide, s)
            .last()
            .is_some_and(|l| l.text == format!("{}", MAX_LINES + 24))
    });
    let got = lines(&f.ide, s);
    assert_eq!(got.len(), MAX_LINES);
    assert_eq!(got[0].text, "25");
    // 40 lines before, 25 of these: all 65 took a number.
    assert_eq!(got[0].seq, 66);
    let channel = f.ide.service_stream(s).unwrap().channel.clone();
    let page = f.ide.output_since(&channel, 40, 10).unwrap();
    assert!(page.truncated, "a reader is told");
}

#[test]
fn a_stream_nobody_looks_at_stops_after_a_moment_and_starts_over() {
    let mut f = fixture();
    let s = f.stream("workers/0", "log");
    f.wait("its lines", |ide| lines(ide, s).len() == 40);
    f.ide.service_streams_shown(&BTreeSet::new());
    f.ide.poll(Instant::now());
    assert_eq!(f.state(s), StreamState::Following, "a glance elsewhere");
    f.ide.service_streams_leave_now_for_test();
    f.ide.poll(Instant::now());
    assert_eq!(f.state(s), StreamState::Left);
    f.wait("the provider to stop", |ide| {
        ide.service_counts().streams == 0
    });
    assert_eq!(f.control.open_streams(), 0);
    assert_eq!(lines(&f.ide, s).len(), 40, "what was read stays");

    assert_eq!(f.stream("workers/0", "log"), s);
    f.wait("its lines again", |ide| lines(ide, s).len() == 40);
    assert_eq!(f.ide.service_stream(s).unwrap().run, 2);
    assert!(
        lines(&f.ide, s)[0].seq > 40,
        "numbers go on, so no reader mistakes one text for the other"
    );
    f.wait("one stream", |ide| ide.service_counts().streams == 1);
}

#[test]
fn a_kept_stream_holds_its_connection_while_the_window_is_hidden() {
    let mut f = fixture();
    let s = f.stream("workers/0", "log");
    f.wait("its lines", |ide| lines(ide, s).len() == 40);
    f.ide.service_keep_stream(s, true);
    f.ide.services_shown(false);
    f.ide.services_idle_now_for_test();
    f.ide.service_streams_leave_now_for_test();
    f.ide.poll(Instant::now());
    assert_eq!(f.state(s), StreamState::Following);
    f.control.write("while hidden");
    f.wait("the line", |ide| lines(ide, s).len() == 41);

    // No longer kept: it stops, then the connection is let go.
    f.ide.service_keep_stream(s, false);
    f.ide.service_streams_leave_now_for_test();
    f.ide.poll(Instant::now());
    assert_eq!(f.state(s), StreamState::Left);
    f.ide.services_idle_now_for_test();
    f.ide.poll(Instant::now());
    assert_eq!(f.ide.service_connections()[0].state, ConnectionState::Idle);
    assert!(f.ide.service_stream(s).is_none());
    f.wait("everything to stop", |ide| {
        let n = ide.service_counts();
        (n.streams, n.samplers, n.watches) == (0, 0, 0)
    });
}

#[test]
fn a_stream_that_ends_or_fails_says_so_and_is_read_again_only_when_asked() {
    let mut f = fixture();
    let s = f.stream("workers/0", "history");
    f.wait("the end", |ide| {
        ide.service_stream(s).unwrap().state == StreamState::Ended && lines(ide, s).len() == 40
    });
    assert_eq!(f.stream("workers/0", "history"), s);
    assert_eq!(f.control.stream_calls.load(Ordering::SeqCst), 1);
    f.control.broken.store(true, Ordering::SeqCst);
    f.ide.service_restart_stream(s).unwrap();
    f.wait("the failure", |ide| {
        ide.service_stream(s).unwrap().state
            == StreamState::Failed("the log could not be opened".into())
    });
    f.wait("the old text to go", |ide| lines(ide, s).is_empty());
}

#[test]
fn removing_the_connection_ends_its_streams_and_forgets_their_text() {
    let mut f = fixture();
    let s = f.stream("workers/0", "log");
    f.ide.service_keep_stream(s, true);
    f.wait("its lines", |ide| lines(ide, s).len() == 40);
    let channel = f.ide.service_stream(s).unwrap().channel.clone();
    let c = f.c;
    f.ide.service_measure(c, &[id("workers/0")]);
    f.ide.remove_service_connection(c);
    assert!(f.ide.service_stream(s).is_none());
    assert!(f.ide.output_since(&channel, 0, 1).is_none(), "at once");
    f.wait("everything to stop", |ide| {
        let n = ide.service_counts();
        (n.streams, n.samplers) == (0, 0)
    });
    f.control.write("too late");
    f.ide.poll(Instant::now());
    assert!(f.ide.output_since(&channel, 0, 1).is_none());
}

#[test]
fn a_stream_that_does_not_stop_is_not_mistaken_for_the_next_one() {
    let mut f = fixture();
    let s = f.stream("workers/0", "log");
    f.wait("its lines", |ide| lines(ide, s).len() == 40);
    f.control.deaf.store(true, Ordering::SeqCst);
    f.control.hold();
    f.ide.service_restart_stream(s).unwrap();
    f.wait("the next run", |ide| lines(ide, s).len() == 40);
    assert_eq!(f.ide.service_counts().streams, 2);
    f.control.release();
    f.wait("the first to return", |ide| {
        ide.service_counts().streams == 1
    });
    assert_eq!(f.state(s), StreamState::Following);
}

#[test]
fn streams_are_limited_and_the_oldest_nobody_looks_at_goes_first() {
    let mut f = fixture();
    let c = f.c;
    let first = f.stream("jobs/0", "log");
    let mut shown = BTreeSet::from([first]);
    for i in 1..MAX_STREAMS {
        let s = f
            .ide
            .service_open_stream(c, &id(&format!("jobs/{i}")), "log")
            .unwrap();
        shown.insert(s);
    }
    f.ide.service_streams_shown(&shown);
    let refused = f.ide.service_open_stream(c, &id("jobs/50"), "log");
    assert!(
        matches!(refused, Err(ContractError::Limit { .. })),
        "{refused:?}"
    );
    shown.remove(&first);
    f.ide.service_streams_shown(&shown);
    f.ide.service_open_stream(c, &id("jobs/50"), "log").unwrap();
    assert!(f.ide.service_stream(first).is_none());
    assert_eq!(f.ide.service_streams().count(), MAX_STREAMS);
    // What a resource does not declare is not asked for.
    for (node, stream) in [("workers/0", "nothing"), ("jobs/1", "history")] {
        assert_eq!(
            f.ide.service_open_stream(c, &id(node), stream),
            Err(ContractError::Unsupported)
        );
    }
}

#[test]
fn measuring_runs_only_while_a_chart_is_shown() {
    let mut f = fixture();
    let c = f.c;
    let control = Arc::clone(&f.control);
    f.control.measure();
    f.ide.poll(Instant::now());
    assert_eq!(f.control.sample_calls.load(Ordering::SeqCst), 0);
    assert!(
        f.ide
            .service_measured(c, &id("workers/0"))
            .series
            .is_empty()
    );

    f.ide.service_measure(c, &[id("workers/0")]);
    f.wait("the sampler", |_| control.samplers() == 1);
    for _ in 0..MAX_SAMPLES + 30 {
        f.control.measure();
        f.ide.poll(Instant::now());
        f.ide.service_measure(c, &[id("workers/0")]);
    }
    assert_eq!(f.control.sample_calls.load(Ordering::SeqCst), 1, "one");
    let got = f.ide.service_measured(c, &id("workers/0"));
    assert_eq!(got.series.len(), 2);
    assert_eq!(got.series[1].title, "Memory");
    assert_eq!(got.series[1].samples.len(), MAX_SAMPLES);
    assert!(got.series[1].samples.is_sorted());

    // Hidden: it is told at once, whatever is still reported is dropped.
    f.ide.services_shown(false);
    f.wait("it to stop", |ide| ide.service_counts().samplers == 0);
    assert_eq!(f.control.samplers(), 0);
    f.control.measure();
    f.ide.service_measure(c, &[id("workers/0")]);
    f.ide.poll(Instant::now());
    assert_eq!(f.control.sample_calls.load(Ordering::SeqCst), 1);
    assert!(
        f.ide
            .service_measured(c, &id("workers/0"))
            .series
            .is_empty()
    );
}

/// DS-017: a second chart on screen does not empty the first one.
#[test]
fn what_stays_on_screen_keeps_its_past() {
    let mut f = fixture();
    let c = f.c;
    let control = Arc::clone(&f.control);
    let kept = |ide: &Ide, node: &str| {
        let series = ide.service_measured(c, &id(node)).series;
        series.first().map_or(0, |s| s.samples.len())
    };
    f.ide.service_measure(c, &[id("workers/0")]);
    f.wait("the sampler", |_| control.samplers() == 1);
    for _ in 0..5 {
        f.control.measure();
    }
    f.wait("five", |ide| kept(ide, "workers/0") == 5);
    f.ide
        .service_measure(c, &[id("workers/0"), id("workers/1")]);
    assert_eq!(kept(&f.ide, "workers/0"), 5);
    f.ide.service_measure(c, &[id("workers/1")]);
    assert_eq!(kept(&f.ide, "workers/0"), 0, "out of sight");
}

#[test]
fn a_measurement_marks_the_charts_only() {
    let mut f = fixture();
    let c = f.c;
    let control = Arc::clone(&f.control);
    f.ide.service_measure(c, &[id("workers/0"), id("jobs/0")]);
    f.wait("the sampler", |_| control.samplers() == 1);
    f.wait("quiet", |ide| ide.service_counts().running == 0);
    f.ide.take_invalidations();
    f.control.measure();
    f.ide.poll(Instant::now());
    let marks = f.ide.take_invalidations();
    assert!(marks.contains(&Invalidation::ServiceSamples { connection: c }));
    assert!(
        !marks
            .iter()
            .any(|m| matches!(m, Invalidation::Services { .. })),
        "the tree is not built again for a number: {marks:?}"
    );
    // A job has no metric, so it is not asked about.
    assert!(f.ide.service_measured(c, &id("jobs/0")).series.is_empty());
    const { assert!(MAX_SERIES >= 2) };
}
