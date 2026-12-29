//! Supervisor behaviour against a real child process (`ide-fake-proc`).

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use ide_process::ProcessHandle;
use ide_process::{ExitReason, Input, OutputMode, Owner, ProcessSpec, SpawnError, Supervisor};

const FAKE: &str = env!("CARGO_BIN_EXE_ide-fake-proc");
const WAIT: Duration = Duration::from_secs(10);

fn owner() -> Owner {
    Owner {
        workspace: std::env::temp_dir(),
        provider: "test".into(),
        operation: 1,
    }
}

fn spec(mode: &[&str]) -> ProcessSpec {
    ProcessSpec::new(FAKE, std::env::temp_dir(), owner()).args(mode)
}

/// Start `tree` mode and return the handle and the grandchild's pid.
#[cfg(target_os = "linux")]
fn spawn_tree(supervisor: &Supervisor) -> (ProcessHandle, u32) {
    let mut s = spec(&["tree"]);
    s.stdout = OutputMode::Piped;
    let mut handle = supervisor.spawn(s, None).unwrap();
    let mut line = String::new();
    BufReader::new(handle.take_stdout().unwrap())
        .read_line(&mut line)
        .unwrap();
    let pids: Vec<u32> = line
        .split_whitespace()
        .skip(1)
        .map(|p| p.parse().unwrap())
        .collect();
    assert_eq!(pids[0], handle.pid());
    (handle, pids[1])
}

/// Linux: a pid is gone when /proc has no entry or it is a zombie awaiting
/// its new parent.
#[cfg(target_os = "linux")]
fn alive(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => {
            let state = stat.rsplit(')').next().unwrap_or("").trim_start();
            !state.starts_with('Z') && !state.starts_with('X')
        }
        Err(_) => false,
    }
}

#[cfg(target_os = "linux")]
fn wait_dead(pid: u32) -> bool {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if !alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[cfg(target_os = "linux")]
#[test]
fn kill_ends_the_whole_tree_and_nothing_else() {
    let supervisor = Supervisor::new();
    // An unrelated process started outside the supervisor.
    let mut unrelated = std::process::Command::new(FAKE)
        .arg("sleep")
        .spawn()
        .unwrap();
    let (handle, grandchild) = spawn_tree(&supervisor);
    assert!(alive(grandchild));
    let started = Instant::now();
    handle.kill();
    assert!(
        started.elapsed() < Duration::from_millis(100),
        "kill does not wait"
    );
    let report = handle.wait_timeout(WAIT).expect("reaped");
    assert_eq!(report.reason, ExitReason::Killed);
    assert!(!report.success);
    assert!(wait_dead(grandchild), "grandchild survived");
    assert!(alive(unrelated.id()), "unrelated process was killed");
    assert!(supervisor.live().is_empty());
    unrelated.kill().unwrap();
    unrelated.wait().unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn dropping_a_handle_kills_without_blocking() {
    let supervisor = Supervisor::new();
    let (handle, grandchild) = spawn_tree(&supervisor);
    let pid = handle.pid();
    let started = Instant::now();
    drop(handle);
    assert!(started.elapsed() < Duration::from_millis(100));
    assert!(wait_dead(pid));
    assert!(wait_dead(grandchild));
    let deadline = Instant::now() + WAIT;
    while !supervisor.live().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(supervisor.live().is_empty(), "monitor reaped the root");
}

#[cfg(unix)]
#[test]
fn terminate_is_graceful_then_forced() {
    let supervisor = Supervisor::new();
    let polite = supervisor.spawn(spec(&["sleep"]), None).unwrap();
    polite.terminate(Duration::from_secs(5));
    let report = polite.wait_timeout(WAIT).unwrap();
    assert_eq!(report.status, "signal 15", "ended by SIGTERM");

    // Ignores SIGTERM (test-only shell use): killed after the grace period.
    let stubborn = ProcessSpec::new("/bin/sh", std::env::temp_dir(), owner())
        .args(["-c", "trap '' TERM; exec sleep 30"]);
    let stubborn = supervisor.spawn(stubborn, None).unwrap();
    std::thread::sleep(Duration::from_millis(100)); // let the trap install
    let started = Instant::now();
    stubborn.terminate(Duration::from_millis(200));
    let report = stubborn.wait_timeout(WAIT).unwrap();
    assert_eq!(report.status, "signal 9");
    assert_eq!(report.reason, ExitReason::Killed);
    assert!(started.elapsed() >= Duration::from_millis(200));
}

#[test]
fn kill_is_immediate_and_reported_on_every_platform() {
    let supervisor = Supervisor::new();
    let handle = supervisor.spawn(spec(&["tree"]), None).unwrap();
    let started = Instant::now();
    handle.kill();
    assert!(started.elapsed() < Duration::from_millis(100));
    let report = handle.wait_timeout(WAIT).expect("reaped");
    assert_eq!(report.reason, ExitReason::Killed);
    assert!(supervisor.live().is_empty());
}

#[test]
fn deadline_kills_and_is_reported() {
    let supervisor = Supervisor::new();
    let mut s = spec(&["sleep"]);
    s.deadline = Some(Duration::from_millis(150));
    let handle = supervisor.spawn(s, None).unwrap();
    let report = handle.wait_timeout(WAIT).unwrap();
    assert_eq!(report.reason, ExitReason::DeadlineExceeded);
}

#[test]
fn natural_exit_reports_code_and_wakes() {
    let supervisor = Supervisor::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    let waker = std::sync::Arc::new(move || {
        let _ = tx.lock().unwrap().send(());
    });
    let handle = supervisor.spawn(spec(&["exit", "3"]), Some(waker)).unwrap();
    rx.recv_timeout(WAIT).expect("woken on exit");
    let report = handle.try_report().unwrap();
    assert_eq!(report.reason, ExitReason::Exited);
    assert_eq!(report.code, Some(3));
    assert!(!report.success);
}

#[test]
fn noisy_output_is_drained_bounded_and_redacted() {
    let supervisor = Supervisor::new();
    let mut s = spec(&["noisy", "3000000"]);
    s.stdout = OutputMode::Capture { limit: 1000 };
    s.stderr_lines = 3;
    s.max_line_bytes = 64;
    let handle = supervisor.spawn(s, None).unwrap();
    let report = handle.wait_timeout(WAIT).expect("no pipe deadlock");
    assert!(report.success, "{report:?}");
    assert_eq!(report.stdout.len(), 1000);
    assert!(report.stdout_truncated);
    assert!(report.stderr_tail.len() <= 3);
    assert!(
        report
            .stderr_tail
            .iter()
            .all(|l| l.len() <= 64 + '…'.len_utf8())
    );
    assert_eq!(report.stderr_tail.last().unwrap(), "done token=[redacted]");
}

#[test]
fn a_child_that_never_reads_stdin_does_not_wedge_the_writer() {
    let supervisor = Supervisor::new();
    let mut s = spec(&["ignore-stdin"]);
    s.stdin = Input::Piped;
    let mut handle = supervisor.spawn(s, None).unwrap();
    let mut stdin = handle.take_stdin().unwrap();
    let writer = std::thread::spawn(move || {
        let chunk = vec![0u8; 65536];
        // Blocks once the pipe is full; fails when the child dies.
        for _ in 0..1000 {
            if stdin.write_all(&chunk).is_err() {
                return true;
            }
        }
        false
    });
    std::thread::sleep(Duration::from_millis(200));
    handle.kill();
    handle.wait_timeout(WAIT).unwrap();
    let deadline = Instant::now() + WAIT;
    while !writer.is_finished() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(writer.is_finished(), "writer still blocked");
    assert!(
        writer.join().unwrap(),
        "write failed once the child was gone"
    );
}

#[test]
fn environment_is_minimal_unless_set_explicitly() {
    let supervisor = Supervisor::new();
    let mut s = spec(&["env"]);
    s.stdout = OutputMode::Capture { limit: 1 << 16 };
    s.env.push(("SORITE_EXPLICIT".into(), "1".into()));
    let report = supervisor
        .spawn(s, None)
        .unwrap()
        .wait_timeout(WAIT)
        .unwrap();
    let names = String::from_utf8(report.stdout).unwrap();
    let names: Vec<&str> = names.lines().collect();
    assert!(names.contains(&"SORITE_EXPLICIT"));
    for name in &names {
        let upper = name.to_ascii_uppercase();
        assert!(
            !upper.contains("TOKEN") && !upper.contains("SECRET"),
            "{name}"
        );
    }
    for parent in std::env::vars_os().filter_map(|(k, _)| k.into_string().ok()) {
        if ["HOSTNAME", "EDITOR", "SHELL", "PWD"].contains(&parent.as_str()) {
            assert!(!names.contains(&parent.as_str()), "{parent} leaked");
        }
    }
}

#[test]
fn missing_programs_are_reported() {
    let supervisor = Supervisor::new();
    let s = ProcessSpec::new(
        PathBuf::from("definitely-not-a-real-program-sorite"),
        std::env::temp_dir(),
        owner(),
    );
    assert!(matches!(
        supervisor.spawn(s, None),
        Err(SpawnError::NotFound { .. })
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn shutdown_reaps_everything_and_refuses_new_work() {
    let supervisor = Supervisor::new();
    let trees: Vec<_> = (0..3).map(|_| spawn_tree(&supervisor)).collect();
    assert_eq!(supervisor.live().len(), 3);
    assert_eq!(supervisor.shutdown(WAIT), 0, "all reaped in time");
    assert!(supervisor.live().is_empty());
    for (handle, grandchild) in &trees {
        assert_eq!(handle.try_report().unwrap().reason, ExitReason::Killed);
        assert!(wait_dead(*grandchild));
    }
    assert!(matches!(
        supervisor.spawn(spec(&["sleep"]), None),
        Err(SpawnError::ShuttingDown)
    ));
}

/// The program of the test below: it ends while eight threads start others.
#[test]
#[ignore = "started by a_program_that_ends_while_it_starts_others_leaves_none_behind"]
fn ends_while_it_starts_others() {
    let supervisor = Supervisor::new();
    for _ in 0..8 {
        let supervisor = supervisor.clone();
        std::thread::spawn(move || {
            while !matches!(
                supervisor.spawn(spec(&["exit", "0"]), None),
                Err(SpawnError::ShuttingDown)
            ) {}
        });
    }
    std::thread::sleep(Duration::from_millis(60));
    supervisor.close();
    std::process::exit(0);
}

/// On Windows a program starts paused, and one that Sorite did not get to
/// resume stayed for ever. It holds this program's output, which is how it
/// was found: whoever read that waited for ever too.
#[test]
fn a_program_that_ends_while_it_starts_others_leaves_none_behind() {
    for _ in 0..20 {
        let (done, ended) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--ignored", "--exact", "ends_while_it_starts_others"])
                .output();
            let _ = done.send(out.map(|o| o.status.success()));
        });
        let ended = ended.recv_timeout(Duration::from_secs(30));
        assert!(
            matches!(ended, Ok(Ok(true))),
            "a program was left behind: {ended:?}"
        );
    }
}

#[test]
fn only_the_local_target_launches() {
    let supervisor = Supervisor::new();
    let named = |name: &str| ide_process::ExecutionTarget::Named {
        id: ide_contracts::wire::TargetId::parse(name).unwrap(),
    };
    let mut remote = spec(&["exit", "0"]);
    remote.target = named("elsewhere");
    match supervisor.spawn(remote, None) {
        Err(SpawnError::Target { target, .. }) => assert_eq!(target, named("elsewhere")),
        other => panic!("{other:?}"),
    }
    // A synthetic test target runs here.
    ide_process::emulate_target_locally(named("emulated"));
    let mut emulated = spec(&["exit", "0"]);
    emulated.target = named("emulated");
    let handle = supervisor.spawn(emulated, None).unwrap();
    assert!(handle.wait_timeout(Duration::from_secs(10)).is_some());
}

/// P4-039: a caller that names no target cannot start a folder's program
/// on this machine when the folder belongs elsewhere.
#[test]
fn a_folder_on_another_target_starts_nothing_here() {
    let supervisor = Supervisor::new();
    let named = |name: &str| ide_process::ExecutionTarget::Named {
        id: ide_contracts::wire::TargetId::parse(name).unwrap(),
    };
    let base = tempfile::tempdir().unwrap();
    let (there, inner) = (base.path().join("there"), base.path().join("there/inner"));
    std::fs::create_dir_all(&inner).unwrap();
    let start = |cwd: &std::path::Path, workspace: &std::path::Path| {
        let mut s = spec(&["exit", "0"]);
        s.cwd = cwd.to_path_buf();
        s.owner.workspace = workspace.to_path_buf();
        supervisor.spawn(s, None)
    };
    let refused = |result: Result<ide_process::ProcessHandle, SpawnError>, name: &str| match result
    {
        Err(SpawnError::Target { target, .. }) => assert_eq!(target, named(name)),
        other => panic!("{other:?}"),
    };
    let placed = ide_process::place_folder(there.clone(), named("far"));
    refused(start(&there, base.path()), "far");
    refused(start(&inner, base.path()), "far");
    // Started elsewhere on this machine, but for that folder.
    refused(start(base.path(), &there), "far");
    assert!(ide_process::check_folder("sh", &inner).is_err());
    // The innermost folder decides, and its neighbours stay local.
    let nested = ide_process::place_folder(inner.clone(), named("farther"));
    refused(start(&inner, &there), "farther");
    drop(nested);
    refused(start(&inner, &there), "far");
    for local in [base.path().to_path_buf(), base.path().join("there2")] {
        std::fs::create_dir_all(&local).unwrap();
        start(&local, &local).unwrap();
    }
    drop(placed);
    start(&there, &there).unwrap();
}

#[test]
fn merged_output_keeps_the_order_the_child_wrote() {
    use std::io::Read;
    let supervisor = Supervisor::new();
    // Alternating streams, many times: two pipes read on two threads
    // would interleave them as they arrive.
    let steps: Vec<String> = (0..200)
        .map(|i| {
            if i % 2 == 0 {
                format!("err:e{i}")
            } else {
                format!("out:o{i}")
            }
        })
        .collect();
    let mut args = vec!["script"];
    args.extend(steps.iter().map(String::as_str));
    let mut s = spec(&args);
    s.stdout = OutputMode::Piped;
    s.stderr = ide_process::ErrorMode::Merged;
    let mut handle = supervisor.spawn(s, None).unwrap();
    assert!(handle.take_stdout().is_none() && handle.take_stderr().is_none());
    let mut text = String::new();
    handle
        .take_merged()
        .expect("one stream")
        .read_to_string(&mut text)
        .unwrap();
    let want: Vec<String> = (0..200)
        .map(|i| format!("{}{i}", if i % 2 == 0 { 'e' } else { 'o' }))
        .collect();
    assert_eq!(text.lines().collect::<Vec<_>>(), want);
    assert!(handle.wait_timeout(WAIT).unwrap().success);

    // Merging needs a piped stdout.
    let mut wrong = spec(&["exit", "0"]);
    wrong.stderr = ide_process::ErrorMode::Merged;
    assert!(matches!(
        supervisor.spawn(wrong, None),
        Err(SpawnError::Spawn { .. })
    ));
}

/// Termination by holder (AG-002): an agent session's trees end, the
/// person's tree beside them keeps running, and nothing is chosen by pid.
#[test]
fn terminate_held_ends_exactly_the_holders_trees() {
    use ide_process::Holder;
    // Agent-held trees start under their supervisor (ADR 0102).
    #[cfg(unix)]
    ide_process::contained::set_supervisor_program(Some(
        ide_process::contained::SupervisorProgram {
            program: env!("CARGO_BIN_EXE_ide-process-supervisor").into(),
            args: Vec::new(),
        },
    ));
    // A pool that two agent sessions may share (one by default).
    let supervisor = Supervisor::new().with_agent_pool(ide_process::budget::Pool::new(2));
    let person = supervisor.spawn(spec(&["sleep"]), None).unwrap();
    let agent = Holder::AgentSession(7);
    let held = |holder| spec(&["sleep"]).held_by(holder);
    let first = supervisor.spawn(held(agent), None).unwrap();
    let second = supervisor.spawn(held(agent), None).unwrap();
    let other = supervisor
        .spawn(held(Holder::AgentSession(8)), None)
        .unwrap();
    // A third agent session is refused before anything starts.
    assert!(matches!(
        supervisor.spawn(held(Holder::AgentSession(9)), None),
        Err(SpawnError::Containment { .. })
    ));
    assert_eq!(person.holder(), Holder::Person);
    assert_eq!(first.holder(), agent);
    let mut held: Vec<u32> = supervisor.held(agent).into_iter().map(|(p, _)| p).collect();
    held.sort_unstable();
    let mut expected = vec![first.pid(), second.pid()];
    expected.sort_unstable();
    assert_eq!(held, expected);

    assert_eq!(
        supervisor.terminate_held(agent, Duration::from_millis(200)),
        2
    );
    assert!(first.wait_timeout(WAIT).is_some());
    assert!(second.wait_timeout(WAIT).is_some());
    assert!(!person.is_finished(), "the person's tree keeps running");
    assert!(
        !other.is_finished(),
        "another agent session's tree keeps running"
    );
    assert!(supervisor.held(agent).is_empty());
    assert_eq!(supervisor.terminate_held(agent, Duration::ZERO), 0);
    person.kill();
    other.kill();
    assert!(person.wait_timeout(WAIT).is_some());
    assert!(other.wait_timeout(WAIT).is_some());
}

/// Windows agent-held trees (ADR 0102 sections 4, 5 and 7): the budget is
/// reserved before the start, the tree is sampled and stopped when its
/// holder goes over the process limit (monitored), and its notes name
/// each limit with its tier.
#[cfg(windows)]
#[test]
fn windows_agent_trees_are_sampled_and_stopped_over_their_limit() {
    use ide_process::Holder;
    use ide_process::budget::{Configured, Pool};
    let pool = Pool::new(1);
    pool.configure(Configured {
        processes: Some(1),
        sample_ms: Some(100),
        ..Configured::default()
    });
    let supervisor = Supervisor::new().with_agent_pool(pool);
    let mut s = spec(&["tree"]).held_by(Holder::AgentSession(3));
    s.stdout = OutputMode::Piped;
    let handle = supervisor.spawn(s, None).unwrap();
    assert!(handle.is_contained());
    let notes = handle.containment_notes().join("\n");
    assert!(notes.contains("processes: 1 (monitored"), "{notes}");
    assert!(
        notes.contains("CPU rate: unavailable as a quota"),
        "{notes}"
    );
    assert!(notes.contains("kill-on-close job (kernel)"), "{notes}");
    // Two processes (root and grandchild) against a limit of one.
    let report = handle.wait_timeout(WAIT).expect("stopped over the limit");
    assert_eq!(report.reason, ExitReason::LimitExceeded, "{report:?}");
    assert!(
        report.status.contains("process limit exceeded"),
        "{report:?}"
    );
    // The share is back: another agent session can start now (the pool
    // allows one holder at a time).
    let again = supervisor
        .spawn(spec(&["sleep"]).held_by(Holder::AgentSession(4)), None)
        .unwrap();
    again.kill();
}

/// Windows takeover: the tree leaves the agent budget, its job affinity
/// is lifted and read back, and what remains is reported.
#[cfg(windows)]
#[test]
fn windows_takeover_lifts_placement_and_reports_what_remains() {
    use ide_process::Holder;
    use ide_process::budget::{Configured, Pool};
    let pool = Pool::new(1);
    pool.configure(Configured {
        cpu_millicores: Some(1000),
        ..Configured::default()
    });
    let supervisor = Supervisor::new().with_agent_pool(std::sync::Arc::clone(&pool));
    let handle = supervisor
        .spawn(spec(&["sleep"]).held_by(Holder::AgentSession(5)), None)
        .unwrap();
    let notes = handle.containment_notes().join("\n");
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    if cores > 1 {
        assert!(
            notes.contains("CPU placement: 1 processors (job affinity, read back)"),
            "{notes}"
        );
    }
    // Another agent session is refused while this one holds the pool.
    assert!(matches!(
        supervisor.spawn(spec(&["sleep"]).held_by(Holder::AgentSession(6)), None),
        Err(SpawnError::Containment { .. })
    ));
    let remaining = handle.hand_over_to_person().unwrap();
    assert_eq!(handle.holder(), Holder::Person);
    assert!(
        remaining.iter().any(|r| r.starts_with("kill-on-close job")),
        "{remaining:?}"
    );
    // Whether the running process returned to every processor is read
    // back, not assumed: either it did, or it is listed as remaining.
    eprintln!("remaining after takeover: {remaining:?}");
    // The tree left the budget: another agent session may start now.
    let other = supervisor
        .spawn(spec(&["sleep"]).held_by(Holder::AgentSession(6)), None)
        .unwrap();
    assert!(
        handle.hand_over_to_person().is_err(),
        "already the person's"
    );
    other.kill();
    handle.kill();
}

/// Who is told of the end often asks how it ended, so what it captures
/// holds the process: a language server client did, and nothing of any
/// server that ended was ever given back (P4H-006).
#[test]
fn an_ended_process_lets_go_of_who_was_told() {
    use std::sync::{Arc, OnceLock};
    let supervisor = Supervisor::new();
    let told = Arc::new(());
    let watch: Arc<OnceLock<ide_process::ExitWatcher>> = Arc::default();
    let waker = {
        let (told, watch) = (Arc::clone(&told), Arc::clone(&watch));
        Arc::new(move || {
            let _ = (&told, watch.get());
        })
    };
    let handle = supervisor.spawn(spec(&["exit", "0"]), Some(waker)).unwrap();
    let _ = watch.set(handle.watcher());
    assert!(
        handle
            .watcher()
            .wait_timeout(Duration::from_secs(20))
            .is_some()
    );
    drop((handle, watch));
    let deadline = Instant::now() + Duration::from_secs(20);
    while Arc::strong_count(&told) > 1 {
        assert!(Instant::now() < deadline, "still held");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The priority of a process, as the system's own tool names it: the nice
/// value, or the priority class on Windows.
fn priority(pid: u32) -> String {
    let id = pid.to_string();
    let output = if cfg!(windows) {
        let ask = format!("(Get-Process -Id {id}).PriorityClass");
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &ask])
            .output()
    } else {
        std::process::Command::new("ps")
            .args(["-o", "nice=", "-p", &id])
            .output()
    };
    let text = String::from_utf8(output.unwrap().stdout).unwrap();
    text.trim().to_owned()
}

/// P4H-010: a build gives way to the editor and the language servers with
/// everything it starts; other programs keep the priority they had.
#[test]
fn a_tree_that_gives_way_does_so_with_its_descendants() {
    let supervisor = Supervisor::new();
    let started = |gives_way: bool| {
        let mut s = spec(&["tree"]).giving_way(gives_way);
        s.stdout = OutputMode::Piped;
        let mut handle = supervisor.spawn(s, None).unwrap();
        let mut line = String::new();
        BufReader::new(handle.take_stdout().unwrap())
            .read_line(&mut line)
            .unwrap();
        let pids = line.split_whitespace().skip(1);
        let found: Vec<String> = pids.map(|p| priority(p.parse().unwrap())).collect();
        assert_eq!(found.len(), 2);
        handle.kill();
        assert!(handle.wait_timeout(WAIT).is_some());
        found
    };
    let own = priority(std::process::id());
    assert_eq!(started(false), [own.as_str(), own.as_str()]);
    let lower = if cfg!(windows) { "BelowNormal" } else { "10" };
    assert_eq!(started(true), [lower, lower]);
}

/// What a program starts at once has the lower priority as well. It was
/// lowered only after the program ran, and missed what was just starting.
#[cfg(target_os = "linux")]
#[test]
fn a_tree_gives_way_from_its_first_instant() {
    let supervisor = Supervisor::new();
    // Each prints its own nice value; the first ones as early as they can.
    let script = "nice & nice & nice & nice & nice & nice & nice & nice & wait";
    for _ in 0..200 {
        let mut s = ProcessSpec::new("/bin/sh", std::env::temp_dir(), owner())
            .args(["-c", script])
            .giving_way(true);
        s.stdout = OutputMode::Piped;
        let mut handle = supervisor.spawn(s, None).unwrap();
        let lines: Vec<String> = BufReader::new(handle.take_stdout().unwrap())
            .lines()
            .map(Result::unwrap)
            .collect();
        assert!(handle.wait_timeout(WAIT).is_some());
        assert_eq!(lines, ["10"; 8]);
    }
}
