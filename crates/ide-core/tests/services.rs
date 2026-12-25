//! Services (DS-002, ADR 0067) over the synthetic service: resources read
//! as they are opened, changes merged, every limit, honest operation
//! outcomes, confirmations, and nothing left running when a service, its
//! extension or its window goes.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::contracts::{
    ContractError, DetailSection, Invalidation, MAX_CHANGED_NODES, MAX_SERVICE_PAGE, NodeId,
    OperationEnd, ServiceChange, ServiceClass, ServiceConnectionId, ServiceFilter,
};
use ide_core::extension_disable::{DisableChoice, DisableError, DisableOutcome, OperationKind};
use ide_core::extensions::{Lifecycle, package};
use ide_core::notifications::NotificationLevel;
use ide_core::services::synthetic::{Control, Synthetic};
use ide_core::services::{
    ConnectionState, DetailView, Invoked, MASK, MAX_CACHED_NODES, MAX_CALLS, MAX_CONNECTED,
    MAX_OPERATION_CALLS, MAX_PENDING_CALLS, OperationState,
};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    dir: tempfile::TempDir,
    ide: Ide,
    control: Arc<Control>,
}

fn id(text: &str) -> NodeId {
    NodeId::parse(text).unwrap()
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    let control = ide.register_synthetic_service();
    Fixture { dir, ide, control }
}

impl Fixture {
    fn add(&mut self, name: &str) -> ServiceConnectionId {
        self.ide.connect_synthetic_service(name)
    }

    fn wait(&mut self, what: &str, mut done: impl FnMut(&mut Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !done(&mut self.ide) {
            assert!(Instant::now() < deadline, "never: {what}");
            self.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn state(&self, c: ServiceConnectionId) -> ConnectionState {
        self.ide
            .service_connections()
            .into_iter()
            .find(|v| v.id == c)
            .unwrap()
            .state
    }

    /// A shown, connected service that is being watched.
    fn connected(&mut self) -> ServiceConnectionId {
        let c = self.add("Farm");
        self.ide.services_shown(true);
        self.wait("connected", |ide| {
            matches!(
                ide.service_connections()[0].state,
                ConnectionState::Connected(_)
            )
        });
        let control = Arc::clone(&self.control);
        if !control.unwatched.load(Ordering::SeqCst) {
            self.wait("watched", |_| control.watches() == 1);
        }
        c
    }

    /// Read the list under `parent` and wait for it, as drawing it does.
    fn open(&mut self, c: ServiceConnectionId, parent: Option<&str>) {
        let parent = parent.map(id);
        self.wait("a list", |ide| {
            ide.service_expand(c, parent.as_ref());
            ide.service_children(c, parent.as_ref())
                .is_some_and(|l| !l.loading)
        });
    }

    fn labels(&self, c: ServiceConnectionId, parent: Option<&str>) -> Vec<String> {
        self.ide
            .service_children(c, parent.map(id).as_ref())
            .map(|l| l.nodes.iter().map(|n| n.label.clone()).collect())
            .unwrap_or_default()
    }

    fn status(&self, c: ServiceConnectionId, node: &str) -> Option<String> {
        let (parent, _) = node.split_once('/').unwrap();
        self.ide
            .service_children(c, Some(&id(parent)))?
            .nodes
            .iter()
            .find(|n| n.id.as_str() == node)?
            .status
            .as_ref()
            .map(|s| s.label.clone())
    }

    fn operation(&self, op: u64) -> OperationState {
        self.ide.service_operation(op).unwrap().state
    }

    fn started(&mut self, c: ServiceConnectionId, action: &str, nodes: &[&str]) -> u64 {
        let nodes: Vec<NodeId> = nodes.iter().map(|n| id(n)).collect();
        match self.ide.service_invoke(c, action, &nodes).unwrap() {
            Invoked::Started(op) => op,
            other => panic!("{action}: {other:?}"),
        }
    }
}

#[test]
fn nothing_connects_or_reads_until_a_view_is_shown() {
    let mut f = fixture();
    let c = f.add("Farm");
    for _ in 0..20 {
        f.ide.poll(Instant::now());
    }
    f.ide.service_expand(c, None);
    assert_eq!(f.state(c), ConnectionState::Idle);
    assert_eq!(f.ide.service_counts().calls, 0);
    assert_eq!(f.ide.service_threads_for_test(), 0, "no thread waits");
    f.ide.services_shown(true);
    assert_eq!(f.state(c), ConnectionState::Connecting);
    f.wait("connected", |ide| {
        ide.service_connections()[0].state == ConnectionState::Connected("Example farm 4.2".into())
    });
    assert_eq!(f.control.children_calls.load(Ordering::SeqCst), 0);
}

#[test]
fn a_huge_group_shows_its_first_page_and_reads_nothing_beside_it() {
    let mut f = fixture();
    f.control.jobs.store(100_000, Ordering::SeqCst);
    let c = f.connected();
    f.open(c, None);
    assert_eq!(f.labels(c, None), ["Workers", "Stores", "Jobs"]);
    f.open(c, Some("jobs"));
    let list = f.ide.service_children(c, Some(&id("jobs"))).unwrap();
    assert_eq!(list.nodes.len(), MAX_SERVICE_PAGE);
    assert_eq!(list.total, Some(100_000));
    assert!(list.more);
    assert_eq!(
        f.control.children_calls.load(Ordering::SeqCst),
        2,
        "the top level and one page of one group"
    );
    assert!(f.ide.service_children(c, Some(&id("workers"))).is_none());
    // Drawing it again asks for nothing.
    for _ in 0..50 {
        f.ide.service_expand(c, None);
        f.ide.service_expand(c, Some(&id("jobs")));
    }
    assert_eq!(f.control.children_calls.load(Ordering::SeqCst), 2);
}

#[test]
fn pages_are_added_up_to_the_limit_and_the_tree_says_when_it_is_full() {
    let mut f = fixture();
    f.control.jobs.store(100_000, Ordering::SeqCst);
    let c = f.connected();
    f.open(c, None);
    f.open(c, Some("jobs"));
    let jobs = id("jobs");
    let deadline = Instant::now() + Duration::from_secs(60);
    while f.ide.service_children(c, Some(&jobs)).unwrap().more {
        assert!(Instant::now() < deadline);
        f.ide.service_more(c, Some(&jobs));
        f.wait("a page", |ide| {
            !ide.service_children(c, Some(&jobs)).unwrap().loading
        });
    }
    let list = f.ide.service_children(c, Some(&jobs)).unwrap();
    assert!(list.full, "it says that more was left out");
    assert!(f.ide.service_counts().cached_nodes <= MAX_CACHED_NODES);
    assert!(list.nodes.len() > MAX_CACHED_NODES - 10);
    let mut seen = std::collections::HashSet::new();
    assert!(list.nodes.iter().all(|n| seen.insert(&n.id)), "no repeats");
}

#[test]
fn a_changed_resource_is_read_alone_and_named() {
    let mut f = fixture();
    let c = f.connected();
    f.open(c, None);
    f.open(c, Some("workers"));
    let lists = f.control.children_calls.load(Ordering::SeqCst);
    f.ide.take_invalidations();
    assert_eq!(f.status(c, "workers/1").as_deref(), Some("Running"));
    f.control.set_stopped("workers/1", true);
    let mut named = Vec::new();
    f.wait("the change", |ide| {
        named.extend(ide.take_invalidations());
        ide.service_children(c, Some(&id("workers"))).unwrap().nodes[1]
            .status
            .as_ref()
            .is_some_and(|s| s.label == "Stopped")
    });
    named.extend(f.ide.take_invalidations());
    assert!(
        named.contains(&Invalidation::Services {
            connection: c,
            nodes: vec![id("workers/1")]
        }),
        "{named:?}"
    );
    assert_eq!(f.control.children_calls.load(Ordering::SeqCst), lists);
    assert_eq!(f.control.nodes_calls.load(Ordering::SeqCst), 1);
    // A change of something never read costs nothing.
    f.control.set_stopped("jobs/7", true);
    f.wait("taken", |ide| ide.next_wakeup().is_none_or(|_| true));
    std::thread::sleep(Duration::from_millis(300));
    f.ide.poll(Instant::now());
    assert_eq!(f.control.nodes_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn a_flood_is_merged_and_only_what_is_open_is_read_again() {
    let mut f = fixture();
    f.control.jobs.store(100_000, Ordering::SeqCst);
    let c = f.connected();
    f.open(c, None);
    f.open(c, Some("jobs"));
    f.open(c, Some("workers"));
    let before = f.control.children_calls.load(Ordering::SeqCst);
    let control = Arc::clone(&f.control);
    // 20,000 changes to 1,000 resources, from another thread.
    let flood = std::thread::spawn(move || {
        for n in 0..20_000u32 {
            control.report(&ServiceChange::Nodes {
                ids: vec![id(&format!("jobs/{}", n % 1_000))],
            });
        }
    });
    let started = Instant::now();
    let mut most = Duration::ZERO;
    let mut merged = 0;
    while !flood.is_finished() || started.elapsed() < Duration::from_millis(600) {
        let turn = Instant::now();
        f.ide.poll(turn);
        most = most.max(turn.elapsed());
        merged = merged.max(
            f.ide
                .take_invalidations()
                .iter()
                .map(|i| match i {
                    Invalidation::Services { nodes, .. } => nodes.len(),
                    _ => 0,
                })
                .max()
                .unwrap_or(0),
        );
        // Only the jobs are drawn.
        f.ide.service_expand(c, None);
        f.ide.service_expand(c, Some(&id("jobs")));
        std::thread::sleep(Duration::from_millis(1));
    }
    flood.join().unwrap();
    assert!(merged <= MAX_CHANGED_NODES);
    let reads = f.control.children_calls.load(Ordering::SeqCst) - before;
    assert!(
        (1..=20).contains(&reads),
        "20,000 changes led to {reads} reads of what is open"
    );
    println!("owner thread, longest turn during the flood: {most:?}");
}

#[test]
fn resources_added_below_a_group_appear_and_removed_ones_go_with_their_lists() {
    let mut f = fixture();
    let c = f.connected();
    f.open(c, None);
    f.open(c, Some("jobs"));
    let count = f.labels(c, Some("jobs")).len();
    f.control.jobs.store(count as u64 + 5, Ordering::SeqCst);
    f.control.report(&ServiceChange::Subtree {
        root: Some(id("jobs")),
    });
    f.wait("the new ones", |ide| {
        ide.service_expand(c, Some(&id("jobs")));
        ide.service_children(c, Some(&id("jobs")))
            .unwrap()
            .nodes
            .len()
            == count + 5
    });
    f.control.removed.lock().unwrap().insert("jobs/3".into());
    f.control.report(&ServiceChange::Nodes {
        ids: vec![id("jobs/3")],
    });
    f.wait("it to go", |ide| {
        let list = ide.service_children(c, Some(&id("jobs"))).unwrap();
        list.nodes.len() == count + 4 && list.total == Some(count as u64 + 4)
    });
}

#[test]
fn a_filter_is_given_to_the_service_and_stale_answers_are_dropped() {
    let mut f = fixture();
    let c = f.connected();
    f.open(c, None);
    f.open(c, Some("workers"));
    let filter = |text: &str| ServiceFilter {
        text: text.into(),
        facets: BTreeMap::new(),
    };
    // The first filter's answer is still on its way when the second is set.
    f.control.hold();
    f.ide.service_filter(c, filter("mail"));
    f.ide.service_expand(c, Some(&id("workers")));
    f.ide.service_filter(c, filter("index"));
    f.control.release();
    f.open(c, Some("workers"));
    f.wait("the second answer", |ide| {
        let list = ide.service_children(c, Some(&id("workers"))).unwrap();
        list.nodes.iter().map(|n| n.label.as_str()).eq(["indexer"])
    });
    // Facets the service does not declare are left out, not sent.
    let mut undeclared = filter("");
    undeclared.facets.insert("colour".into(), "red".into());
    undeclared.facets.insert("status".into(), "running".into());
    f.ide.service_filter(c, undeclared);
    assert_eq!(
        f.ide.service_connections()[0].filter.facets,
        BTreeMap::from([("status".to_owned(), "running".to_owned())])
    );
    f.wait("running ones", |ide| {
        ide.service_expand(c, Some(&id("workers")));
        ide.service_children(c, Some(&id("workers")))
            .unwrap()
            .nodes
            .len()
            == 3
    });
}

#[test]
fn a_failed_read_says_why_and_a_refresh_tries_again() {
    let mut f = fixture();
    f.control.broken.store(true, Ordering::SeqCst);
    let c = f.connected();
    f.open(c, None);
    let list = f.ide.service_children(c, None).unwrap();
    assert_eq!(
        list.error.as_deref(),
        Some("the service answered with an error")
    );
    let calls = f.control.children_calls.load(Ordering::SeqCst);
    for _ in 0..20 {
        f.ide.service_expand(c, None);
    }
    assert_eq!(
        f.control.children_calls.load(Ordering::SeqCst),
        calls,
        "a failure is not asked again by drawing"
    );
    f.control.broken.store(false, Ordering::SeqCst);
    f.ide.service_refresh(c);
    f.wait("the groups", |ide| {
        ide.service_expand(c, None);
        ide.service_children(c, None).unwrap().nodes.len() == 3
    });
}

#[test]
fn an_unreachable_service_says_so_and_connects_when_asked_again() {
    let mut f = fixture();
    f.control.unreachable.store(true, Ordering::SeqCst);
    let c = f.add("Farm");
    f.ide.services_shown(true);
    f.wait("the reason", |ide| {
        ide.service_connections()[0].state
            == ConnectionState::Unavailable("unavailable: nothing answers at this address".into())
    });
    f.control.unreachable.store(false, Ordering::SeqCst);
    f.ide.service_refresh(c);
    f.wait("connected", |ide| {
        matches!(
            ide.service_connections()[0].state,
            ConnectionState::Connected(_)
        )
    });
}

#[test]
fn a_read_past_its_deadline_is_given_up_and_a_late_answer_dropped() {
    let mut f = fixture();
    let c = f.connected();
    f.control.deaf.store(true, Ordering::SeqCst);
    f.control.hold();
    f.ide.service_expand(c, None);
    f.wait("it to start", |ide| ide.service_counts().running == 1);
    f.ide.services_deadline_now_for_test();
    f.wait("the reason", |ide| {
        ide.service_children(c, None)
            .is_some_and(|l| l.error.as_deref() == Some("timed out"))
    });
    // The provider is still at it: its place is taken until it returns.
    assert_eq!(f.ide.service_counts().running, 1);
    f.control.release();
    f.wait("it to return", |ide| ide.service_counts().running == 0);
    let list = f.ide.service_children(c, None).unwrap();
    assert!(list.nodes.is_empty() && list.error.is_some());
}

#[test]
fn calls_are_limited_per_service_and_a_long_queue_is_refused() {
    let mut f = fixture();
    let c = f.connected();
    f.ide.service_allow_for_test(c, ServiceClass::Operate);
    f.open(c, None);
    f.open(c, Some("jobs"));
    f.control.hold();
    let mut refused = 0;
    for n in 0..200 {
        let node = id(&format!("jobs/{}", n % 60));
        match f.ide.service_invoke(c, "stop", &[node]) {
            Ok(_) => {}
            Err(ContractError::Limit { .. }) => refused += 1,
            Err(other) => panic!("{other}"),
        }
    }
    let counts = f.ide.service_counts();
    assert_eq!(
        counts.running, MAX_OPERATION_CALLS,
        "operations leave places for reading"
    );
    assert!(counts.waiting <= MAX_PENDING_CALLS);
    assert!(
        refused >= 100,
        "more operations than are remembered: {refused}"
    );
    // Reading still gets through, up to the limit of one service.
    f.ide.service_open_detail(c, &id("jobs/1"));
    assert_eq!(f.ide.service_counts().running, MAX_OPERATION_CALLS + 1);
    f.control.release();
    f.wait("all of them", |ide| {
        let c = ide.service_counts();
        c.running == 0 && c.waiting == 0
    });
    assert!(f.control.most_at_once.load(Ordering::SeqCst) <= MAX_CALLS as u64);
}

#[test]
fn only_so_many_services_are_in_use_at_once() {
    let mut f = fixture();
    let all: Vec<_> = (0..MAX_CONNECTED + 1)
        .map(|n| f.add(&format!("Farm {n}")))
        .collect();
    f.ide.services_shown(true);
    f.wait("connected", |ide| {
        ide.service_connections()
            .iter()
            .filter(|c| matches!(c.state, ConnectionState::Connected(_)))
            .count()
            == MAX_CONNECTED
    });
    let ConnectionState::Unavailable(why) = f.state(all[MAX_CONNECTED]) else {
        panic!("the last one is not in use");
    };
    assert!(why.contains("in use already"), "{why}");
}

#[test]
fn hiding_the_window_lets_everything_go_after_the_grace() {
    let mut f = fixture();
    let c = f.connected();
    f.open(c, None);
    f.ide.services_shown(false);
    f.ide.poll(Instant::now());
    assert!(
        matches!(f.state(c), ConnectionState::Connected(_)),
        "a grace"
    );
    assert!(
        f.ide.next_wakeup().is_some(),
        "the end of it wakes the loop"
    );
    f.ide.services_idle_now_for_test();
    f.ide.poll(Instant::now());
    assert_eq!(f.state(c), ConnectionState::Idle);
    assert_eq!(f.ide.service_counts().cached_nodes, 0);
    let control = Arc::clone(&f.control);
    f.wait("the watch to end", |ide| {
        control.watches() == 0 && ide.service_counts().watches == 0
    });
    f.ide.services_shown(true);
    f.wait("connected again", |ide| {
        matches!(
            ide.service_connections()[0].state,
            ConnectionState::Connected(_)
        )
    });
}

#[test]
fn a_connection_may_only_be_read_until_the_person_allows_more() {
    let mut f = fixture();
    let c = f.connected();
    f.open(c, None);
    f.open(c, Some("workers"));
    for action in ["start", "stop", "remove"] {
        let err = f
            .ide
            .service_invoke(c, action, &[id("workers/0")])
            .unwrap_err();
        assert!(matches!(err, ContractError::Denied { .. }), "{err}");
    }
    assert!(f.ide.service_confirmation().is_none());
    assert!(f.control.invocations.lock().unwrap().is_empty());
}

#[test]
fn an_action_takes_only_what_it_declares() {
    let mut f = fixture();
    let c = f.connected();
    f.ide.service_allow_for_test(c, ServiceClass::Operate);
    f.open(c, None);
    f.open(c, Some("stores"));
    f.open(c, Some("jobs"));
    let bad = |f: &mut Fixture, action: &str, nodes: &[NodeId]| {
        f.ide.service_invoke(c, action, nodes).unwrap_err()
    };
    assert_eq!(
        bad(&mut f, "explode", &[id("jobs/0")]),
        ContractError::Unsupported
    );
    assert_eq!(
        bad(&mut f, "stop", &[id("stores/0")]),
        ContractError::Unsupported
    );
    assert_eq!(bad(&mut f, "stop", &[id("jobs/999")]), ContractError::Stale);
    assert!(matches!(
        bad(&mut f, "stop", &[]),
        ContractError::Limit { .. }
    ));
    let many: Vec<NodeId> = (0..21).map(|n| id(&format!("jobs/{n}"))).collect();
    assert!(matches!(
        bad(&mut f, "stop", &many),
        ContractError::Limit { .. }
    ));
}

#[test]
fn an_operation_reports_progress_and_what_it_changed_is_read_again() {
    let mut f = fixture();
    let c = f.connected();
    f.ide.service_allow_for_test(c, ServiceClass::Operate);
    f.open(c, None);
    f.open(c, Some("workers"));
    f.control.hold();
    let op = f.started(c, "stop", &["workers/0"]);
    f.wait("half way", |ide| {
        ide.service_operation(op).unwrap().progress.fraction == Some(0.5)
    });
    f.ide.poll(Instant::now());
    let page = f.ide.notifications_since(0);
    let n = page.changed.iter().find(|n| n.title == "Stop").unwrap();
    assert_eq!(n.text, "mailer: Half way");
    assert!(n.progress.as_ref().unwrap().cancellable);
    f.control.release();
    f.wait("the end", |ide| {
        ide.service_operation(op).unwrap().reconciled
    });
    assert_eq!(f.operation(op), OperationState::Completed(String::new()));
    assert_eq!(f.status(c, "workers/0").as_deref(), Some("Stopped"));
    f.ide.poll(Instant::now());
    let page = f.ide.notifications_since(0);
    let n = page.changed.iter().find(|n| n.title == "Stop").unwrap();
    assert_eq!(
        (n.level, n.text.as_str(), n.finished),
        (NotificationLevel::Success, "mailer: Done", true)
    );
}

#[test]
fn stopping_an_operation_says_what_that_achieved_and_promises_nothing_more() {
    let mut f = fixture();
    let c = f.connected();
    f.ide.service_allow_for_test(c, ServiceClass::Operate);
    f.open(c, None);
    f.open(c, Some("workers"));
    // Asked to stop while running: the service is asked.
    f.control.hold();
    let op = f.started(c, "stop", &["workers/0"]);
    // The service has it: until then stopping it undoes nothing.
    let control = Arc::clone(&f.control);
    f.wait("it to reach the service", |_| {
        control.invocations.lock().unwrap().len() == 1
    });
    f.ide.service_cancel_operation(op);
    assert_eq!(f.operation(op), OperationState::Cancelling);
    f.wait("its end", |ide| {
        !ide.service_operation(op).unwrap().state.is_live()
    });
    assert_eq!(f.operation(op), OperationState::CancelRequested);
    // Never started: nothing was done.
    let running: Vec<u64> = (0..MAX_OPERATION_CALLS)
        .map(|_| f.started(c, "stop", &["workers/1"]))
        .collect();
    let waiting = f.started(c, "stop", &["workers/2"]);
    assert_eq!(f.operation(waiting), OperationState::Waiting);
    f.ide.service_cancel_operation(waiting);
    assert_eq!(f.operation(waiting), OperationState::CancelledLocally);
    f.control.release();
    f.wait("the others", |ide| {
        running
            .iter()
            .all(|o| !ide.service_operation(*o).unwrap().state.is_live())
    });
    let done = f.control.invocations.lock().unwrap().clone();
    assert!(!done.iter().any(|(_, n)| n == &["workers/2".to_owned()]));
}

#[test]
fn an_unknown_outcome_is_said_and_followed_by_a_read() {
    let mut f = fixture();
    let c = f.connected();
    f.ide.service_allow_for_test(c, ServiceClass::Operate);
    f.open(c, None);
    f.open(c, Some("workers"));
    for (outcome, text) in [
        (
            Ok(OperationEnd::Uncertain {
                reason: "the program was killed".into(),
            }),
            "Outcome unknown: the program was killed",
        ),
        (
            Err(ContractError::Interrupted),
            "Outcome unknown: the connection was lost while the operation ran",
        ),
        (
            Ok(OperationEnd::CancelledLocally),
            "Stopped here; the service was not asked and may carry on",
        ),
        (
            Err(ContractError::Failed {
                reason: "it is in use".into(),
            }),
            "Failed: it is in use",
        ),
    ] {
        *f.control.outcome.lock().unwrap() = Some(outcome);
        let reads = f.control.nodes_calls.load(Ordering::SeqCst);
        let op = f.started(c, "stop", &["workers/2"]);
        f.wait("a read after it", |ide| {
            ide.service_operation(op).unwrap().reconciled
        });
        assert_eq!(f.operation(op).text(), text);
        assert_eq!(f.control.nodes_calls.load(Ordering::SeqCst), reads + 1);
        assert_eq!(f.status(c, "workers/2").as_deref(), Some("Running"));
    }
}

#[test]
fn removing_asks_and_the_answer_counts_only_for_what_was_asked() {
    let mut f = fixture();
    let c = f.connected();
    f.ide.service_allow_for_test(c, ServiceClass::Destroy);
    f.open(c, None);
    f.open(c, Some("workers"));
    let ask = |f: &mut Fixture| {
        let nodes = [id("workers/1"), id("workers/0"), id("workers/0")];
        match f.ide.service_invoke(c, "remove", &nodes).unwrap() {
            Invoked::Confirm(q) => q,
            other => panic!("it did not ask: {other:?}"),
        }
    };
    let q = ask(&mut f);
    assert_eq!(q.targets, ["mailer (workers/0)", "indexer (workers/1)"]);
    assert_eq!(q.connection_name, "Farm");
    assert_eq!(q.classes, [ServiceClass::Destroy]);
    assert!(f.control.invocations.lock().unwrap().is_empty());
    // An answer to an older question does nothing.
    let newer = ask(&mut f);
    assert_eq!(f.ide.service_confirm(q.id), Err(ContractError::Stale));
    // Declined: nothing happens, and the answer cannot come later.
    f.ide.service_decline();
    assert_eq!(f.ide.service_confirm(newer.id), Err(ContractError::Stale));
    // One of them is gone meanwhile: ask again.
    let q = ask(&mut f);
    f.control.removed.lock().unwrap().insert("workers/1".into());
    f.control.report(&ServiceChange::Nodes {
        ids: vec![id("workers/1")],
    });
    f.wait("it to go", |ide| {
        ide.service_children(c, Some(&id("workers")))
            .unwrap()
            .nodes
            .len()
            == 3
    });
    assert_eq!(f.ide.service_confirm(q.id), Err(ContractError::Stale));
    assert!(f.control.invocations.lock().unwrap().is_empty());
    // Confirmed: once, exactly those.
    let Invoked::Confirm(q) = f
        .ide
        .service_invoke(c, "remove", &[id("workers/0")])
        .unwrap()
    else {
        panic!("it did not ask");
    };
    let op = f.ide.service_confirm(q.id).unwrap();
    assert_eq!(f.ide.service_confirm(q.id), Err(ContractError::Stale));
    f.wait("the end", |ide| {
        ide.service_operation(op).unwrap().reconciled
    });
    assert_eq!(
        f.labels(c, Some("workers")),
        ["thumbnails", "billing-export"]
    );
    assert_eq!(
        *f.control.invocations.lock().unwrap(),
        [("remove".to_owned(), vec!["workers/0".to_owned()])]
    );
}

#[test]
fn a_sensitive_value_is_hidden_until_asked_for_and_never_printed() {
    let mut f = fixture();
    let c = f.connected();
    f.open(c, None);
    f.open(c, Some("workers"));
    let node = id("workers/0");
    f.ide.service_open_detail(c, &node);
    f.wait("the details", |ide| {
        matches!(ide.service_detail(c, &node), Some(DetailView::Ready(_)))
    });
    let secret = |ide: &Ide| {
        let Some(DetailView::Ready(d)) = ide.service_detail(c, &node) else {
            panic!("details");
        };
        assert!(!format!("{d:?}").contains("example-only-key"));
        let DetailSection::Fields { rows, .. } = &d.sections[0] else {
            panic!("fields first");
        };
        rows[3].value.clone()
    };
    assert_eq!(secret(&f.ide), MASK);
    f.ide.service_reveal(c, &node, 0, 3, true);
    assert_eq!(secret(&f.ide), "example-only-key");
    f.ide.service_reveal(c, &node, 0, 3, false);
    assert_eq!(secret(&f.ide), MASK);
}

#[test]
fn a_provider_that_panics_fails_one_read_only() {
    let mut f = fixture();
    let c = f.connected();
    f.open(c, None);
    f.control.panics.store(true, Ordering::SeqCst);
    let node = id("workers");
    f.ide.service_open_detail(c, &node);
    f.wait("the reason", |ide| {
        ide.service_detail(c, &node)
            == Some(&DetailView::Failed(
                "the provider stopped unexpectedly".into(),
            ))
    });
    assert_eq!(f.ide.service_counts().running, 0);
    f.open(c, Some("workers"));
    assert_eq!(f.labels(c, Some("workers")).len(), 4);
}

#[test]
fn a_service_that_does_not_report_changes_says_so() {
    let mut f = fixture();
    f.control.unwatched.store(true, Ordering::SeqCst);
    f.connected();
    f.wait("the note", |ide| {
        ide.service_connections()[0]
            .unwatched
            .as_deref()
            .is_some_and(|t| t.contains("Refresh"))
    });
}

#[test]
fn removing_a_connection_cancels_its_work_and_leaves_the_service_alone() {
    let mut f = fixture();
    let c = f.connected();
    f.ide.service_allow_for_test(c, ServiceClass::Operate);
    f.open(c, None);
    f.open(c, Some("workers"));
    f.control.hold();
    f.started(c, "stop", &["workers/0"]);
    f.ide.remove_service_connection(c);
    assert!(f.ide.service_connections().is_empty());
    let control = Arc::clone(&f.control);
    f.wait("everything to end", |ide| {
        ide.service_counts().running == 0 && control.watches() == 0
    });
    assert!(f.control.stopped.lock().unwrap().is_empty());
}

// ---- declared by an extension ----------------------------------------------

const EXTENSION: &str = "example.farm-tools";

fn manifest(id: &str, services: &str, activation: &str) -> String {
    format!(
        "manifest_version = 6\nid = \"{id}\"\nname = \"Farm tools\"\nversion = \"1.0.0\"\n\
         publisher = \"example\"\ndescription = \"Shows a farm in Services.\"\nlicense = \"MIT\"\n\
         categories = [\"productivity\"]\nactivation = [{activation}]\n\n\
         [host]\napi = \"^0.1\"\n\n{services}"
    )
}

const SERVICE: &str = r#"
[[contributes.services]]
id = "farm"
title = "Farm"
icon = "beaker"
filters_text = true
connection_kinds = [{ id = "local", title = "This computer" }]
resource_kinds = [
  { id = "group", title = "Group", icon = "folder" },
  { id = "worker", title = "Worker" },
  { id = "store", title = "Store" },
  { id = "job", title = "Job" },
]

[[contributes.services.actions]]
id = "stop"
title = "Stop"
kinds = ["worker", "job"]
classes = ["operate"]
placement = ["toolbar", "context_menu"]
max_nodes = 20
"#;

fn write(folder: &Path, text: &str) {
    std::fs::create_dir_all(folder).unwrap();
    std::fs::write(folder.join("extension.toml"), text).unwrap();
}

impl Fixture {
    fn install(&mut self, text: &str) {
        let folder = tempfile::tempdir_in(self.dir.path()).unwrap();
        write(folder.path(), text);
        let out = tempfile::tempdir_in(self.dir.path()).unwrap();
        let (path, _) = package::build(folder.path(), out.path()).unwrap();
        self.ide.check_extension_package(&path).unwrap();
        self.settle();
        self.ide
            .install_extension_package(DisableChoice {
                disable_dependents: true,
                stop_operations: true,
            })
            .unwrap();
        self.settle();
        self.ide.dismiss_extension_package();
    }

    fn settle(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.ide.extension_package().is_busy() {
            self.ide.poll(Instant::now());
            assert!(Instant::now() < deadline, "the package is still busy");
            self.ide.wait_for_background(Duration::from_millis(5));
        }
    }

    fn lifecycle(&self, id: &str) -> Lifecycle {
        self.ide
            .extensions()
            .records()
            .iter()
            .find(|r| r.id == id)
            .unwrap()
            .lifecycle
    }
}

#[test]
fn a_declared_service_works_wakes_listeners_and_goes_with_its_extension() {
    let mut f = fixture();
    f.install(&manifest(EXTENSION, SERVICE, ""));
    f.install(&manifest(
        "example.farm-watcher",
        "",
        "\"onServiceKind:example.farm-tools/farm\"",
    ));
    let kind = format!("{EXTENSION}/farm");
    let found = |ide: &Ide| {
        ide.service_kinds()
            .into_iter()
            .find(|k| k.descriptor.id.as_str() == kind)
            .unwrap()
    };
    assert_eq!(
        found(&f.ide).off.as_deref(),
        Some("this build of Sorite has no provider for it"),
        "declaring a service brings no code"
    );
    f.ide
        .register_service_provider(&kind, Arc::new(Synthetic(Arc::clone(&f.control))));
    assert_eq!(found(&f.ide).off, None);
    let c = f
        .ide
        .add_service_connection(&kind, "local", "Farm", BTreeMap::new())
        .unwrap();
    f.ide.service_allow_for_test(c, ServiceClass::Operate);
    assert_eq!(f.lifecycle("example.farm-watcher"), Lifecycle::Inactive);
    f.ide.services_shown(true);
    f.wait("connected", |ide| {
        matches!(
            ide.service_connections()[0].state,
            ConnectionState::Connected(_)
        )
    });
    f.ide.poll(Instant::now());
    assert_eq!(f.lifecycle("example.farm-watcher"), Lifecycle::Active);
    let facts = f.ide.extension_activation_facts();
    assert!(facts.service_kinds.contains(&kind));
    assert!(
        facts
            .declared
            .iter()
            .any(|d| d.extension == "example.farm-watcher")
    );

    // Disabling names the running operation, then ends it.
    f.open(c, None);
    f.open(c, Some("workers"));
    f.control.hold();
    let op = f.started(c, "stop", &["workers/0"]);
    let plan = match f.ide.disable_extension(EXTENSION, DisableChoice::default()) {
        Err(DisableError::NeedsConfirmation(plan)) => plan,
        other => panic!("{other:?}"),
    };
    assert_eq!(plan.operations.len(), 1);
    assert_eq!(plan.operations[0].kind, OperationKind::Service);
    assert_eq!(plan.operations[0].title, "Stop");
    // The operation does not look at its cancellation: the extension is
    // stopping, not gone.
    f.control.deaf.store(true, Ordering::SeqCst);
    let outcome = f
        .ide
        .disable_extension(
            EXTENSION,
            DisableChoice {
                stop_operations: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(
        matches!(&outcome, DisableOutcome::Stopping(w) if w.contains("1 service operation")),
        "{outcome:?}"
    );
    assert_eq!(
        f.state(c),
        ConnectionState::Unavailable("its extension is off".into())
    );
    assert_eq!(f.ide.service_counts().cached_nodes, 0);
    assert!(matches!(
        f.ide.service_invoke(c, "stop", &[id("workers/1")]),
        Err(ContractError::Unavailable { .. })
    ));
    f.control.release();
    let control = Arc::clone(&f.control);
    f.wait("everything to end", |ide| {
        let r = ide.extensions().records();
        control.watches() == 0
            && r.iter()
                .find(|r| r.id == EXTENSION)
                .unwrap()
                .teardown
                .is_none()
    });
    assert!(!f.operation(op).is_live());

    // Back on, it connects again because the window is still shown.
    f.ide.set_extension_enabled(EXTENSION, true).unwrap();
    f.wait("connected again", |ide| {
        matches!(
            ide.service_connections()[0].state,
            ConnectionState::Connected(_)
        )
    });
}

#[test]
fn a_wrong_service_declaration_is_refused_with_its_place() {
    use ide_core::extensions::Manifest;
    let problems = |services: &str| {
        Manifest::parse(&manifest(EXTENSION, services, ""))
            .err()
            .map(|e| e.to_string())
            .unwrap_or_default()
    };
    assert_eq!(problems(SERVICE), "");
    for (from, to, says) in [
        (
            "kinds = [\"worker\", \"job\"]",
            "kinds = [\"pod\"]",
            "`pod`",
        ),
        (
            "classes = [\"operate\"]",
            "classes = []",
            "inspect, operate",
        ),
        ("classes = [\"operate\"]", "classes = [\"rule\"]", "rule"),
        ("max_nodes = 20", "max_nodes = 5000", "1 to 100"),
        (
            "icon = \"beaker\"",
            "icon = \"../logo.svg\"",
            "unknown icon",
        ),
        ("id = \"store\"", "id = \"group\"", "used twice"),
        ("title = \"Stop\"", "title = \"\\u202epotS\"", "one line"),
        ("title = \"Stop\"", "title = \"Stop\"\nrun = \"sh\"", "run"),
    ] {
        let text = SERVICE.replacen(from, to, 1);
        assert_ne!(text, SERVICE, "{from}");
        let problem = problems(&text);
        assert!(problem.contains(says), "{to}: {problem}");
    }
    let old = manifest(EXTENSION, SERVICE, "").replace("version = 6", "version = 5");
    let err = Manifest::parse(&old).unwrap_err().to_string();
    assert!(err.contains("needs manifest_version 6"), "{err}");
}

/// Services is shared by every kind of service (owner amendment of
/// 2026-12-11): no product is named in the layers below the providers.
#[test]
fn no_shared_layer_names_a_product() {
    // File names Sorite gives an icon or a language.
    const FILES: &[&str] = &[".dockerignore", "dockerfile"];
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut dirs: Vec<_> = [
        "ide-core/src",
        "ide-contracts/src",
        "ide-extensions/src",
        "ide-workbench/src",
        "../apps/desktop/src",
    ]
    .iter()
    .map(|d| crates.join(d))
    .collect();
    let mut found = Vec::new();
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap().to_lowercase();
                for (n, line) in text.lines().enumerate() {
                    let mut line = line.to_owned();
                    for f in FILES {
                        line = line.replace(f, "");
                    }
                    for term in ["docker", "podman", "kubernetes", "containerd"] {
                        if line.contains(term) {
                            found.push(format!("{}:{}: {term}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
