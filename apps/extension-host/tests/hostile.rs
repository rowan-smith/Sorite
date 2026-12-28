//! What an extension can do to Sorite and to the machine, asked of a real
//! one run by the real program (EM-016B). Build the extension first:
//!
//! `cargo build -p sorite-test-extension --target wasm32-wasip1 --release`

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_contracts::runtime::CancelToken;
use ide_extension_channel::{Answer, Ask, MAX_ITEMS};
use ide_extension_worker::{
    Event, Extension, Failure, Limit, Limits, MAX_WAITING, Slots, Start, Ticket, Usage,
};
use ide_process::Supervisor;
use ide_process::supervision::ServicePolicy;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// Long enough on a busy machine. What is expected to be quick says so.
const SOON: Duration = Duration::from_secs(30);

fn module() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target/wasm32-wasip1/release/sorite-test-extension.wasm");
    assert!(
        path.exists(),
        "build it first: cargo build -p sorite-test-extension --target wasm32-wasip1 --release"
    );
    path
}

/// What the process uses, on Linux only: elsewhere the interpreter's own
/// limit has to be enough here.
fn meter(pid: u32) -> Usage {
    let status = std::fs::read_to_string(format!("/proc/{pid}/statm")).unwrap_or_default();
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    let pages = status.split(' ').nth(1).and_then(|p| p.parse::<u64>().ok());
    let after: Vec<&str> = stat
        .rsplit(')')
        .next()
        .unwrap_or_default()
        .split(' ')
        .collect();
    let ticks = |i: usize| after.get(i).and_then(|t| t.parse::<u64>().ok());
    Usage {
        memory: pages.map(|p| p * 4096),
        cpu: ticks(12)
            .zip(ticks(13))
            .map(|(u, s)| Duration::from_millis((u + s) * 10)),
    }
}

struct Case {
    extension: Extension,
    supervisor: Supervisor,
    folder: tempfile::TempDir,
}

fn limits() -> Limits {
    Limits {
        call: SOON,
        start: SOON,
        // The tests end extensions on purpose and do not wait for the next.
        policy: ServicePolicy {
            restart_backoff: Duration::from_millis(10),
            ..ServicePolicy::LANGUAGE_SERVER
        },
        ..Limits::default()
    }
}

fn start(supervisor: &Supervisor, limits: Limits, slots: &Slots) -> Start {
    let module = module();
    let digest = Sha256::digest(std::fs::read(&module).unwrap()).into();
    Start {
        id: "test.extension".into(),
        supervisor: supervisor.clone(),
        program: env!("CARGO_BIN_EXE_sorite-extension-host").into(),
        module,
        digest,
        limits,
        meter: Arc::new(meter),
        slots: slots.clone(),
        wake: Arc::new(|| {}),
    }
}

fn case(limits: Limits) -> Case {
    let supervisor = Supervisor::new();
    Case {
        extension: Extension::new(start(&supervisor, limits, &Slots::default())),
        supervisor,
        folder: tempfile::tempdir().unwrap(),
    }
}

impl Case {
    fn ask(&mut self, name: &str, input: Value, deadline: Duration) -> Ticket {
        self.extension
            .ask(name, input, deadline, &CancelToken::new())
            .unwrap()
    }

    fn call(&mut self, name: &str, input: Value) -> Result<Answer, Failure> {
        self.within(name, input, SOON)
    }

    fn within(&mut self, name: &str, input: Value, deadline: Duration) -> Result<Answer, Failure> {
        let ticket = self.ask(name, input, deadline);
        loop {
            match self.extension.wait_event(2 * SOON).expect("an event") {
                Event::Done { ticket: of, result } if of == ticket => return result,
                Event::Done { .. } => {}
                Event::Asked(q) => q.answer(Ok("told".into())),
            }
        }
    }

    /// After whatever happened, the next call gets a new one and works.
    fn works(&mut self) {
        assert_eq!(self.call("echo", json!({"text": "ä"})), text("ä"));
    }
}

fn text(text: &str) -> Result<Answer, Failure> {
    Ok(Answer::Text { text: text.into() })
}

#[test]
fn it_does_the_work_and_keeps_its_state_between_calls() {
    let mut c = case(limits());
    assert!(c.supervisor.live().is_empty(), "nothing before a call");
    c.works();
    assert_eq!(c.call("calls", Value::Null), text("2"));
    assert_eq!(
        c.call("words", json!({"text": "b a b"})),
        text(r#"[("a", 1), ("b", 2)]"#)
    );
    assert_eq!(c.call("read", json!({"path": "a.rs"})), text("told"));
    assert_eq!(
        c.call("nothing", Value::Null),
        Err(Failure::Failed("no such call: nothing".into()))
    );
    assert_eq!(c.call("calls", Value::Null), text("6"));
    let status = c.extension.status();
    assert_eq!((status.starts, status.calls), (1, 6));
    match c.call("items", Value::Null) {
        Ok(Answer::Items { items, cut }) => {
            assert_eq!(items.len(), MAX_ITEMS);
            assert!(cut);
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn it_reaches_nothing_by_itself() {
    let mut c = case(limits());
    let secret = c.folder.path().join("secret.txt");
    std::fs::write(&secret, "secret").unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let written = c.folder.path().join("written.txt");
    let program = std::env::current_exe().unwrap();
    for (name, input) in [
        ("file", json!({"path": secret})),
        ("file", json!({"path": "/etc/passwd"})),
        ("folder", json!({"path": "/"})),
        ("folder", json!({"path": "."})),
        ("write", json!({"path": written})),
        ("network", json!({"address": address})),
        ("udp", Value::Null),
        ("thread", Value::Null),
        ("start", json!({"path": program})),
    ] {
        match c.call(name, input.clone()) {
            Err(Failure::Failed(_)) => {}
            other => panic!("{name} {input}: {other:?}"),
        }
    }
    assert!(!written.exists());
    assert_eq!(c.extension.status().starts, 1);
    // No arguments and no variables, so none of Sorite's.
    assert_eq!(c.call("surroundings", Value::Null), text("[] []"));
}

#[test]
fn a_loop_ends_with_its_deadline() {
    let mut c = case(limits());
    c.works();
    let asked = Instant::now();
    assert_eq!(
        c.within("loop", Value::Null, Duration::from_millis(200)),
        Err(Failure::TimedOut)
    );
    assert!(asked.elapsed() < Duration::from_secs(10));
    c.works();
    assert_eq!(c.extension.status().starts, 2);
}

#[test]
fn a_call_is_never_longer_than_the_limit() {
    let mut c = case(Limits {
        call: Duration::from_millis(200),
        ..limits()
    });
    assert_eq!(c.call("loop", Value::Null), Err(Failure::TimedOut));
}

#[test]
fn more_memory_than_it_may_have_ends_it() {
    let mut c = case(limits());
    assert_eq!(
        c.call("memory", Value::Null),
        Err(Failure::Limit(Limit::Memory))
    );
    c.works();
}

#[test]
fn processor_time_is_limited_also_when_nobody_asks() {
    // Only Linux tells this test what a process uses.
    if !cfg!(target_os = "linux") {
        return;
    }
    let short = || Limits {
        processor: Duration::from_secs(1),
        ..limits()
    };
    let mut c = case(short());
    assert_eq!(
        c.call("loop", Value::Null),
        Err(Failure::Limit(Limit::Processor))
    );
    let mut c = case(short());
    assert_eq!(c.call("work-on", json!({"id": 1})), Ok(Answer::Nothing));
    let until = Instant::now() + SOON;
    while c.extension.status().process.is_some() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        c.extension.status().last_failure,
        Some(Failure::Limit(Limit::Processor))
    );
    c.works();
}

#[test]
fn a_fault_is_told_and_it_stays_off_after_too_many() {
    let mut c = case(limits());
    match c.call("panic", Value::Null) {
        Err(Failure::Ended(_)) => {}
        other => panic!("{other:?}"),
    }
    assert!(
        c.extension
            .record()
            .iter()
            .any(|l| l.contains("it went wrong")),
        "{:?}",
        c.extension.record()
    );
    match c.call("deep", Value::Null) {
        Err(Failure::Ended(_)) => {}
        other => panic!("{other:?}"),
    }
    for _ in 0..2 {
        assert_eq!(
            c.call("exit", Value::Null),
            Err(Failure::Ended("it stopped by itself".into()))
        );
    }
    for _ in 0..2 {
        assert!(matches!(c.call("echo", Value::Null), Err(Failure::Off(_))));
    }
    assert_eq!(c.extension.status().starts, 4);
    // Turned off and on again by the person.
    c.extension.turn_off();
    c.works();
}

#[test]
fn what_is_not_the_protocol_ends_it() {
    for how in ["malformed", "endless", "not-json", "large", "unasked"] {
        let mut c = case(limits());
        match c.call(how, Value::Null) {
            Err(Failure::Protocol(_)) => {}
            other => panic!("{how}: {other:?}"),
        }
        c.works();
    }
    // Written with the author's loop, too long is only an error.
    let mut c = case(limits());
    assert!(matches!(
        c.call("long-answer", Value::Null),
        Err(Failure::Failed(_))
    ));
    c.works();
    assert_eq!(c.extension.status().starts, 1);
}

#[test]
fn a_flood_of_requests_is_stopped() {
    for how in ["flood", "flood-log"] {
        let mut c = case(limits());
        assert_eq!(
            c.call(how, Value::Null),
            Err(Failure::Limit(Limit::Requests)),
            "{how}"
        );
        c.works();
    }
}

#[test]
fn what_it_says_is_bounded_and_cannot_act() {
    let mut c = case(limits());
    assert_eq!(c.call("say", Value::Null), Ok(Answer::Nothing));
    assert_eq!(
        c.call("note", json!({"text": "\u{1b}]0;x\u{7}"})),
        Ok(Answer::Nothing)
    );
    c.extension.turn_off_and_wait();
    let record = c.extension.record();
    assert!(record.iter().map(String::len).sum::<usize>() <= 64 * 1024);
    assert!(record.iter().all(|l| !l.contains('\u{1b}')), "{record:?}");
}

#[test]
fn one_that_does_not_read_holds_nobody() {
    let mut c = case(limits());
    assert_eq!(c.call("deaf", json!({"id": 1})), Ok(Answer::Nothing));
    let long = json!({"text": "x".repeat(900_000)});
    let asked = Instant::now();
    assert_eq!(
        c.within("echo", long, Duration::from_millis(300)),
        Err(Failure::TimedOut)
    );
    assert!(asked.elapsed() < Duration::from_secs(10));
    c.works();
}

#[test]
fn an_owner_that_does_not_answer_holds_nobody() {
    let mut c = case(limits());
    let ticket = c.ask("read", json!({"path": "a"}), Duration::from_millis(300));
    let Some(Event::Asked(question)) = c.extension.wait_event(SOON) else {
        panic!("a question");
    };
    assert_eq!(question.ticket, ticket);
    assert!(matches!(question.ask, Ask::Read { .. }));
    match c.extension.wait_event(SOON) {
        Some(Event::Done {
            result: Err(Failure::TimedOut),
            ..
        }) => {}
        other => panic!("{other:?}"),
    }
    assert!(question.cancel.is_cancelled());
    question.answer(Ok("too late".into()));
    c.works();
    // Dropped instead, it is refused and the extension goes on.
    c.ask("read", json!({"path": "a"}), SOON);
    drop(c.extension.wait_event(SOON));
    match c.extension.wait_event(SOON) {
        Some(Event::Done {
            result: Err(Failure::Failed(_)),
            ..
        }) => {}
        other => panic!("{other:?}"),
    }
}

#[test]
fn asking_never_waits_and_the_queue_is_bounded() {
    let mut c = case(limits());
    c.works();
    let cancel = CancelToken::new();
    let asked = Instant::now();
    let mut waiting = 0;
    for _ in 0..MAX_WAITING + 10 {
        match c.extension.ask("loop", Value::Null, SOON, &cancel) {
            Ok(_) => waiting += 1,
            Err(why) => assert_eq!(why, Failure::Busy),
        }
    }
    assert!(asked.elapsed() < Duration::from_secs(1));
    // One may already have left the queue.
    assert!((MAX_WAITING..=MAX_WAITING + 1).contains(&waiting));
    cancel.cancel();
    for _ in 0..waiting {
        match c.extension.wait_event(SOON) {
            Some(Event::Done { result, .. }) => assert_eq!(result, Err(Failure::Cancelled)),
            other => panic!("{other:?}"),
        }
    }
    // Cancelling is the person's decision and no fault of the extension.
    for _ in 0..6 {
        let cancel = CancelToken::new();
        c.extension.ask("loop", Value::Null, SOON, &cancel).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        cancel.cancel();
        assert!(c.extension.wait_event(SOON).is_some());
    }
    c.works();
}

#[test]
fn turning_it_off_ends_it_and_drops_what_was_on_its_way() {
    let mut c = case(limits());
    for _ in 0..5 {
        c.ask("loop", Value::Null, SOON);
        c.ask("read", json!({"path": "a"}), SOON);
        let until = Instant::now() + SOON;
        while c.supervisor.live().is_empty() {
            assert!(Instant::now() < until);
            std::thread::sleep(Duration::from_millis(1));
        }
        c.extension.turn_off_and_wait();
        assert!(c.supervisor.live().is_empty());
        assert!(c.extension.next_event().is_none());
    }
    c.works();
    // Without waiting it goes as well.
    let asked = Instant::now();
    c.ask("loop", Value::Null, SOON);
    c.extension.turn_off();
    assert!(asked.elapsed() < Duration::from_secs(1));
    let until = Instant::now() + SOON;
    while !c.supervisor.live().is_empty() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn an_unused_one_goes_and_comes_back() {
    let mut c = case(Limits {
        idle: Duration::from_millis(100),
        ..limits()
    });
    c.works();
    let until = Instant::now() + SOON;
    while !c.supervisor.live().is_empty() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(5));
    }
    c.works();
    let status = c.extension.status();
    assert_eq!((status.starts, status.last_failure), (2, None));
}

#[test]
fn only_so_many_run_and_an_idle_one_makes_room() {
    let supervisor = Supervisor::new();
    let slots = Slots::new(2);
    let mut all: Vec<Case> = (0..3)
        .map(|_| Case {
            extension: Extension::new(start(&supervisor, limits(), &slots)),
            supervisor: supervisor.clone(),
            folder: tempfile::tempdir().unwrap(),
        })
        .collect();
    for c in &mut all {
        c.works();
        assert!(supervisor.live().len() <= 2);
    }
    // The first went for the third.
    assert_eq!(all[0].extension.status().process, None);
    // With both at work, another gives up after its deadline.
    all[1].ask("loop", Value::Null, SOON);
    all[2].ask("loop", Value::Null, SOON);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        all[0].within("echo", Value::Null, Duration::from_millis(300)),
        Err(Failure::Busy)
    );
    all[1].extension.turn_off();
    all[0].works();
}

#[test]
fn only_the_file_that_was_installed_runs() {
    let c = case(limits());
    let with = |bytes: &[u8], digest: Option<[u8; 32]>| {
        let path = c.folder.path().join("x.wasm");
        std::fs::write(&path, bytes).unwrap();
        let mut start = start(&c.supervisor, limits(), &Slots::default());
        start.module = path;
        start.digest = digest.unwrap_or_else(|| Sha256::digest(bytes).into());
        let mut one = Case {
            extension: Extension::new(start),
            supervisor: c.supervisor.clone(),
            folder: tempfile::tempdir().unwrap(),
        };
        let end = one.call("echo", Value::Null);
        // Asking again changes nothing.
        assert!(matches!(
            one.call("echo", Value::Null),
            Err(Failure::Off(_))
        ));
        assert!(c.supervisor.live().is_empty());
        end
    };
    let good = std::fs::read(module()).unwrap();
    let why = |end| match end {
        Err(Failure::NotStarted(why)) => why,
        other => panic!("{other:?}"),
    };
    let changed = why(with(&good, Some([0; 32])));
    assert!(changed.contains("changed since"), "{changed}");
    let other = why(with(b"MZ not a module", None));
    assert!(other.contains("not a WebAssembly module"), "{other}");
    // The smallest module: it asks for nothing and does nothing.
    let empty = why(with(b"\0asm\x01\0\0\0", None));
    assert!(empty.contains("wasm32-wasip1"), "{empty}");
    // One that wants a function `a.b` of its host.
    let needs = why(with(
        b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x02\x07\x01\x01a\x01b\0\0",
        None,
    ));
    assert!(needs.contains("a.b"), "{needs}");
    let large = why(with(&vec![0; 16 * 1024 * 1024 + 1], None));
    assert!(large.contains("16 MiB"), "{large}");
}

/// The program itself, without Sorite's side: what comes from a wrong or
/// missing partner ends it.
#[test]
fn the_program_ends_with_a_wrong_partner() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let run = |input: &[u8]| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_sorite-extension-host"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let _ = child.stdin.take().unwrap().write_all(input);
        let out = child.wait_with_output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
        )
    };
    use ide_extension_channel::{exit, frame};
    assert_eq!(run(b"").0, Some(exit::ENDED));
    assert_eq!(run(b"hello\n").0, Some(exit::PROTOCOL));
    let (code, said) = run(&frame(br#"{"version":{"major":9,"minor":0},"other":1}"#));
    assert_eq!(code, Some(exit::PROTOCOL));
    assert!(said.contains(r#""loaded":"version""#), "{said}");
}

/// Figures for the record, not a check. Linux, release build:
/// `cargo test --release -- --ignored --nocapture what_it_costs`
#[cfg(target_os = "linux")]
#[test]
#[ignore = "a measurement"]
fn what_it_costs() {
    let pss = |pid: u32| {
        let text = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap();
        let line = text.lines().find(|l| l.starts_with("Pss:")).unwrap();
        line.split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u64>()
            .unwrap()
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let report = |what: &str, mut all: Vec<f64>| {
        all.sort_by(f64::total_cmp);
        let p95 = all[all.len() * 95 / 100];
        println!(
            "{what}: median {:.3} ms, p95 {p95:.3} ms",
            all[all.len() / 2]
        );
    };
    let mut starts = Vec::new();
    for _ in 0..30 {
        let mut c = case(limits());
        let t = Instant::now();
        c.works();
        starts.push(ms(t));
    }
    report("first call, with the start", starts);
    let mut c = case(limits());
    c.works();
    let mut time = |what: &str, input: Value| {
        let all = (0..200)
            .map(|_| {
                let t = Instant::now();
                c.call("echo", input.clone()).unwrap();
                ms(t)
            })
            .collect();
        report(what, all);
    };
    time("small call", json!({"text": "x"}));
    time("64 KiB both ways", json!({"text": "x".repeat(64 * 1024)}));
    let slots = Slots::new(8);
    let mut all: Vec<Case> = (0..8)
        .map(|_| Case {
            extension: Extension::new(start(&c.supervisor, limits(), &slots)),
            supervisor: c.supervisor.clone(),
            folder: tempfile::tempdir().unwrap(),
        })
        .collect();
    c.extension.turn_off_and_wait();
    for (n, c) in all.iter_mut().enumerate() {
        c.works();
        if n == 0 || n == 7 {
            let kib: u64 = c.supervisor.live().iter().map(|(pid, _)| pss(*pid)).sum();
            println!("{} active: {kib} KiB (proportional share)", n + 1);
        }
    }
}
