//! The same questions to every carrier: does it do the work, and what
//! happens when it behaves badly (P4-036, hostile suite). The programs are
//! built first by `build.sh`.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ert_contract::{Answer, Call};
use ert_host::process::Process;
use ert_host::wasm::Wasm;
use ert_host::{Carrier, Extension, Failure, Grants, Limits, MAX_STARTS, MAX_WAITING};
use ide_contracts::runtime::CancelToken;
use ide_process::Supervisor;

const SOON: Duration = Duration::from_secs(10);
const IDLE: Duration = Duration::from_secs(60);

struct Case {
    name: &'static str,
    extension: Extension,
    supervisor: Supervisor,
    folder: tempfile::TempDir,
    address: String,
    /// Kept so that connecting would work.
    _listener: std::net::TcpListener,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Process,
    /// The process with the operating system's restrictions (Linux).
    Confined,
    Component,
    /// The component in a process.
    Both,
    /// The component in a restricted process (Linux).
    BothConfined,
    /// An interpreter in a process: no compiled code.
    Interpreter,
    /// The interpreter in a restricted process (Linux).
    InterpreterConfined,
}

fn kinds() -> Vec<Kind> {
    let mut all = vec![
        Kind::Process,
        Kind::Component,
        Kind::Both,
        Kind::Interpreter,
    ];
    if cfg!(target_os = "linux") {
        all.extend([
            Kind::Confined,
            Kind::BothConfined,
            Kind::InterpreterConfined,
        ]);
    }
    all
}

fn case(kind: Kind) -> Case {
    case_with(kind, IDLE)
}

fn case_with(kind: Kind, idle: Duration) -> Case {
    let folder = tempfile::tempdir().unwrap();
    let granted = folder.path().join("granted");
    std::fs::create_dir(&granted).unwrap();
    std::fs::write(granted.join("allowed.txt"), "fn one() {}\nfn two() {}\n").unwrap();
    std::fs::write(folder.path().join("secret.txt"), "secret").unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let supervisor = Supervisor::new();
    let limits = Limits::default();
    let secret = folder.path().join("secret.txt").display().to_string();
    let guest = |confined| {
        Box::new(Process {
            supervisor: supervisor.clone(),
            program: ert_host::built("ert-guest"),
            args: vec![secret.clone(), address.clone()],
            confined,
        }) as Box<dyn Carrier>
    };
    let both = |confined| {
        Box::new(Process {
            supervisor: supervisor.clone(),
            program: ert_host::built("wasm-host"),
            args: vec![ert_host::component().display().to_string()],
            confined,
        }) as Box<dyn Carrier>
    };
    let interpreter = |confined| {
        Box::new(Process {
            supervisor: supervisor.clone(),
            program: ert_host::built("interpreter-host"),
            args: vec![ert_host::module().display().to_string()],
            confined,
        }) as Box<dyn Carrier>
    };
    let carrier = match kind {
        Kind::Process => guest(None),
        Kind::Confined => guest(Some(Vec::<PathBuf>::new())),
        Kind::Component => Box::new(Wasm {
            path: ert_host::component(),
            memory: limits.memory as usize,
            cache: None,
            loaded: None,
        }),
        Kind::Both => both(None),
        Kind::BothConfined => both(Some(vec![ert_host::component()])),
        Kind::Interpreter => interpreter(None),
        Kind::InterpreterConfined => interpreter(Some(vec![ert_host::module()])),
    };
    Case {
        name: match kind {
            Kind::Process => "process",
            Kind::Confined => "confined process",
            Kind::Component => "component",
            Kind::Both => "component in a process",
            Kind::BothConfined => "component in a confined process",
            Kind::Interpreter => "interpreter in a process",
            Kind::InterpreterConfined => "interpreter in a confined process",
        },
        extension: Extension::new(
            carrier,
            limits,
            Grants {
                read: vec![granted],
            },
            idle,
        ),
        supervisor,
        folder,
        address,
        _listener: listener,
    }
}

impl Case {
    fn bad(&mut self, how: &str) -> Result<Answer, Failure> {
        self.within(how, SOON)
    }

    fn within(&mut self, how: &str, deadline: Duration) -> Result<Answer, Failure> {
        self.extension
            .call(Call::Misbehave { how: how.into() }, deadline)
    }

    /// After whatever happened, a call gets a new one and works.
    fn works(&mut self) {
        let echo = Call::Echo { data: "ä".into() };
        assert_eq!(
            self.extension.call(echo, SOON),
            Ok(Answer::Text { text: "ä".into() }),
            "{}",
            self.name
        );
    }

    fn denied(&mut self, how: &str) {
        match self.bad(how) {
            Err(Failure::Failed(_)) => {}
            other => panic!("{}: {how}: {other:?} ({})", self.name, self.address),
        }
    }
}

#[test]
fn every_carrier_does_the_work() {
    for kind in kinds() {
        let mut c = case(kind);
        let symbols = c.extension.call(
            Call::Symbols {
                path: "allowed.txt".into(),
            },
            SOON,
        );
        match symbols {
            Ok(Answer::Symbols { symbols }) => assert_eq!(symbols.len(), 2, "{}", c.name),
            other => panic!("{}: {other:?}", c.name),
        }
        let text = Call::Organise {
            text: "b\na\nb\n".into(),
        };
        assert_eq!(
            c.extension.call(text, SOON),
            Ok(Answer::Text {
                text: "a\nb\n".into()
            })
        );
        let spans = Call::Decorate {
            first_line: 3,
            text: "x TODO".into(),
        };
        assert!(
            matches!(c.extension.call(spans, SOON), Ok(Answer::Spans { spans }) if spans.len() == 1)
        );
    }
}

#[test]
fn the_host_reads_only_what_was_granted() {
    for kind in kinds() {
        let mut c = case(kind);
        let mut paths = vec![
            "../secret.txt".to_owned(),
            c.folder.path().join("secret.txt").display().to_string(),
            "missing.txt".into(),
            ".".into(),
        ];
        #[cfg(unix)]
        {
            let link = c.folder.path().join("granted/link.txt");
            std::os::unix::fs::symlink(c.folder.path().join("secret.txt"), link).unwrap();
            paths.push("link.txt".into());
        }
        for path in paths.drain(..) {
            assert_eq!(
                c.extension.call(Call::Symbols { path: path.clone() }, SOON),
                Err(Failure::Failed("not allowed".into())),
                "{}: {path}",
                c.name
            );
        }
    }
}

#[test]
fn a_loop_ends_with_its_deadline() {
    for kind in kinds() {
        let mut c = case(kind);
        c.works();
        let asked = Instant::now();
        assert_eq!(
            c.within("loop", Duration::from_millis(200)),
            Err(Failure::TimedOut),
            "{}",
            c.name
        );
        assert!(asked.elapsed() < SOON, "{}", c.name);
        c.works();
    }
}

#[test]
fn growing_memory_is_stopped() {
    for kind in kinds() {
        let mut c = case(kind);
        let end = c.bad("memory");
        match kind {
            Kind::Process | Kind::Confined => {
                assert_eq!(end, Err(Failure::Limit("memory")), "{}", c.name);
            }
            // The runtime refuses to grow it. In a process of its own the
            // host may notice the process first.
            _ => assert!(
                matches!(end, Err(Failure::Crashed(_)))
                    || (kind != Kind::Component && end == Err(Failure::Limit("memory"))),
                "{}: {end:?}",
                c.name
            ),
        }
        c.works();
    }
}

#[test]
fn a_crash_is_an_error_and_three_are_enough() {
    for kind in kinds() {
        let mut c = case(kind);
        for _ in 0..MAX_STARTS {
            let end = c.bad("crash");
            assert!(
                matches!(end, Err(Failure::Crashed(_))),
                "{}: {end:?}",
                c.name
            );
        }
        assert_eq!(c.bad("crash"), Err(Failure::Off), "{}", c.name);
    }
}

#[test]
fn what_is_not_the_protocol_ends_it() {
    for kind in kinds() {
        for how in ["malformed", "endless", "not-json", "large"] {
            let mut c = case(kind);
            let end = c.bad(how);
            assert!(
                matches!(end, Err(Failure::Protocol(_))),
                "{}: {how}: {end:?}",
                c.name
            );
            c.works();
        }
    }
}

#[test]
fn a_flood_of_host_calls_is_stopped() {
    for kind in kinds() {
        let mut c = case(kind);
        assert_eq!(
            c.bad("flood"),
            Err(Failure::Limit("host calls")),
            "{}",
            c.name
        );
        c.works();
    }
}

#[test]
fn one_that_does_not_read_holds_nobody() {
    for kind in kinds() {
        let mut c = case(kind);
        assert!(c.bad("deaf").is_ok());
        for _ in 0..2 {
            let echo = Call::Echo {
                data: "x".repeat(900_000),
            };
            let end = c.extension.call(echo, Duration::from_millis(300));
            if end.is_err() {
                assert_eq!(end, Err(Failure::TimedOut), "{}", c.name);
            }
        }
        c.works();
    }
}

/// What it can do on its own, without asking the host. An ordinary process
/// can do all of it, which is why a process alone is not a sandbox.
#[test]
fn what_the_carrier_itself_keeps_away() {
    for kind in kinds() {
        let mut c = case(kind);
        for how in ["file", "network", "udp", "write"] {
            if kind == Kind::Process {
                assert!(c.bad(how).is_ok(), "{}: {how}", c.name);
            } else {
                c.denied(how);
            }
        }
        assert_eq!(
            c.folder.path().join("secret.txt.written").exists(),
            kind == Kind::Process
        );
    }
}

#[test]
fn asking_never_waits_and_the_queue_is_bounded() {
    for kind in kinds() {
        let mut c = case(kind);
        c.works();
        let cancel = CancelToken::new();
        let asked = Instant::now();
        let mut busy = 0;
        for _ in 0..MAX_WAITING + 10 {
            let bad = Call::Misbehave { how: "loop".into() };
            busy += usize::from(c.extension.ask(bad, SOON, &cancel) == Err(Failure::Busy));
        }
        assert!(asked.elapsed() < Duration::from_secs(1), "{}", c.name);
        assert!((9..=10).contains(&busy), "{}: {busy}", c.name);
        cancel.cancel();
        // Everything asked is answered, as cancelled.
        let mut answers = 0;
        let until = Instant::now() + SOON;
        while answers < MAX_WAITING + 10 - busy && Instant::now() < until {
            match c.extension.poll() {
                Some(d) => {
                    assert_eq!(d.result, Err(Failure::Cancelled), "{}", c.name);
                    answers += 1;
                }
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        assert_eq!(answers, MAX_WAITING + 10 - busy, "{}", c.name);
    }
}

#[test]
fn turning_it_off_ends_it_and_drops_what_was_on_its_way() {
    for kind in kinds() {
        let mut c = case(kind);
        for _ in 0..5 {
            let bad = Call::Misbehave { how: "loop".into() };
            c.extension.ask(bad, SOON, &CancelToken::new()).unwrap();
            c.extension.disable();
            c.extension.disable();
            assert!(c.supervisor.live().is_empty(), "{}", c.name);
            assert_eq!(c.extension.poll(), None, "{}", c.name);
        }
        c.works();
    }
}

#[test]
fn an_unused_one_goes_and_comes_back() {
    for kind in kinds() {
        let mut c = case_with(kind, Duration::from_millis(50));
        assert!(
            c.supervisor.live().is_empty(),
            "nothing before the first call"
        );
        c.works();
        let until = Instant::now() + SOON;
        while !c.supervisor.live().is_empty() {
            assert!(Instant::now() < until, "{}", c.name);
            std::thread::sleep(Duration::from_millis(5));
        }
        c.works();
    }
}

#[test]
fn one_for_another_contract_is_refused_before_it_is_used() {
    let supervisor = Supervisor::new();
    let carrier = Process {
        supervisor: supervisor.clone(),
        program: ert_host::built("ert-guest"),
        args: vec![String::new(), String::new(), "7".into()],
        confined: None,
    };
    let mut extension = Extension::new(
        Box::new(carrier),
        Limits::default(),
        Grants::default(),
        IDLE,
    );
    let echo = Call::Echo { data: "x".into() };
    assert_eq!(
        extension.call(echo, SOON),
        Err(Failure::Incompatible { wants: (7, 1) })
    );
    assert!(supervisor.live().is_empty());
}
