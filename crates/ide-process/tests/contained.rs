//! Agent-held trees under their own supervisor (ADR 0102): start, stdio,
//! exit codes, removal of every descendant (escaped and double-forked
//! ones included), Sorite's death, a dead or hung supervisor, takeover
//! and stale commands, descriptor leaks. Linux runs every test; other
//! Unix systems run those that need no subreaper.
#![cfg(unix)]

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

use ide_process::contained::{SupervisorProgram, set_supervisor_program};
use ide_process::{
    ErrorMode, ExitReason, Holder, Input, OutputMode, Owner, ProcessSpec, SpawnError, Supervisor,
};

const FAKE: &str = env!("CARGO_BIN_EXE_ide-fake-proc");
const SUPERVISOR: &str = env!("CARGO_BIN_EXE_ide-process-supervisor");
const PARENT: &str = env!("CARGO_BIN_EXE_ide-contained-parent");
const AGENT: Holder = Holder::AgentSession(7);

fn configure() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        set_supervisor_program(Some(SupervisorProgram {
            program: PathBuf::from(SUPERVISOR),
            args: Vec::new(),
        }));
    });
}

fn owner() -> Owner {
    Owner {
        workspace: std::env::temp_dir(),
        provider: "contained-test".into(),
        operation: 1,
    }
}

fn agent_spec(args: &[&str]) -> ProcessSpec {
    configure();
    let mut spec = ProcessSpec::new(FAKE, std::env::temp_dir(), owner())
        .args(args)
        .held_by(AGENT);
    spec.stdout = OutputMode::Piped;
    spec
}

/// Alive and not a zombie.
fn alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(text) => {
                let rest = &text[text.rfind(')').map_or(0, |i| i + 1)..];
                !rest.trim_start().starts_with('Z')
            }
            Err(_) => false,
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        rustix::process::test_kill_process(rustix::process::Pid::from_raw(pid as i32).unwrap())
            .is_ok()
    }
}

fn gone_within(pids: &[u32], within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if pids.iter().all(|p| !alive(*p)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    pids.iter().all(|p| !alive(*p))
}

/// Remove what a test left behind on failure paths (only pids the test
/// itself learned from its own processes).
fn kill_all(pids: &[u32]) {
    for pid in pids {
        if alive(*pid)
            && let Some(p) = rustix::process::Pid::from_raw(*pid as i32)
        {
            let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
        }
    }
}

fn numbers(line: &str) -> Vec<u32> {
    line.split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect()
}

#[test]
fn an_agent_tree_starts_under_its_supervisor_with_direct_stdio() {
    let supervisor = Supervisor::new();
    let mut spec = agent_spec(&["args", "a b", "c"]);
    spec.stdin = Input::Piped;
    let mut handle = supervisor.spawn(spec, None).expect("start");
    assert!(handle.is_contained());
    assert_ne!(handle.supervisor_pid(), Some(handle.pid()));
    assert_eq!(handle.holder(), AGENT);
    let mut out = String::new();
    handle
        .take_stdout()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert!(out.contains("arg:a b\narg:c"), "{out}");
    let report = handle.wait_timeout(Duration::from_secs(10)).expect("ends");
    assert!(report.success, "{report:?}");
    assert_eq!(report.reason, ExitReason::Exited);
    assert!(
        handle
            .containment_notes()
            .iter()
            .any(|n| n.starts_with("core dumps:")),
        "{:?}",
        handle.containment_notes()
    );
}

#[test]
fn exit_codes_missing_programs_and_merged_output_come_through() {
    let supervisor = Supervisor::new();
    let handle = supervisor.spawn(agent_spec(&["exit", "3"]), None).unwrap();
    let report = handle.wait_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(report.code, Some(3));
    assert!(!report.success);

    configure();
    let missing =
        ProcessSpec::new("/nonexistent/tool", std::env::temp_dir(), owner()).held_by(AGENT);
    let result = supervisor.spawn(missing, None);
    assert!(
        matches!(result, Err(SpawnError::NotFound { .. })),
        "{:?}",
        result.as_ref().err()
    );

    let mut spec = agent_spec(&["script", "out:one", "err:two"]);
    spec.stderr = ErrorMode::Merged;
    let mut handle = supervisor.spawn(spec, None).unwrap();
    let mut out = String::new();
    handle
        .take_merged()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert!(out.contains("one") && out.contains("two"), "{out}");
}

#[test]
fn the_person_s_trees_never_use_a_supervisor() {
    configure();
    let supervisor = Supervisor::new();
    let mut spec = ProcessSpec::new(FAKE, std::env::temp_dir(), owner()).arg("exit");
    spec.stdout = OutputMode::Piped;
    let handle = supervisor.spawn(spec, None).unwrap();
    assert!(!handle.is_contained());
    assert_eq!(handle.supervisor_pid(), None);
}

#[test]
fn stopping_removes_the_root_and_its_group() {
    let supervisor = Supervisor::new();
    let mut handle = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(handle.take_stdout().unwrap()).lines();
    let pids = numbers(&lines.next().unwrap().unwrap());
    assert_eq!(pids.len(), 2);
    handle.terminate(Duration::from_millis(200));
    let report = handle.wait_timeout(Duration::from_secs(10)).expect("ends");
    assert_eq!(report.reason, ExitReason::Killed);
    assert!(gone_within(&pids, Duration::from_secs(3)), "{pids:?}");
    assert_eq!(
        handle.residual(),
        Some(Vec::new()),
        "{:?}",
        handle.containment_notes()
    );
    // Its supervisor is gone too.
    assert!(gone_within(
        &[handle.supervisor_pid().unwrap()],
        Duration::from_secs(3)
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn descendants_that_leave_the_group_or_double_fork_are_removed_too() {
    let supervisor = Supervisor::new();
    // A grandchild in its own session.
    let mut escape = supervisor.spawn(agent_spec(&["escape"]), None).unwrap();
    let mut lines = BufReader::new(escape.take_stdout().unwrap()).lines();
    let escaped = numbers(&lines.next().unwrap().unwrap());
    // An orphan: its parent exited, so it was reparented to the supervisor.
    let mut double = supervisor
        .spawn(agent_spec(&["double-fork"]), None)
        .unwrap();
    let mut lines = BufReader::new(double.take_stdout().unwrap()).lines();
    let mut pids = numbers(&lines.next().unwrap().unwrap());
    pids.extend(numbers(&lines.next().unwrap().unwrap()));
    assert_eq!(pids.len(), 2, "{pids:?}");
    // Both trees stopped: everything goes, setsid or not.
    escape.kill();
    double.kill();
    let all: Vec<u32> = escaped.iter().chain(&pids).copied().collect();
    let ok = gone_within(&all, Duration::from_secs(5));
    kill_all(&all);
    assert!(
        ok,
        "left running: {:?}",
        all.iter().filter(|p| alive(**p)).collect::<Vec<_>>()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn a_fork_storm_inside_the_bound_is_removed() {
    let supervisor = Supervisor::new();
    let mut handle = supervisor
        .spawn(agent_spec(&["fork-loop", "40"]), None)
        .unwrap();
    let mut lines = BufReader::new(handle.take_stdout().unwrap()).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "forked 40");
    handle.kill();
    let report = handle.wait_timeout(Duration::from_secs(15)).expect("ends");
    assert_eq!(report.reason, ExitReason::Killed);
    assert_eq!(handle.residual(), Some(Vec::new()));
}

#[cfg(target_os = "linux")]
#[test]
fn when_the_root_exits_its_leftover_descendants_go_with_it() {
    let supervisor = Supervisor::new();
    let mut handle = supervisor
        .spawn(agent_spec(&["fork-and-exit", "wait"]), None)
        .unwrap();
    let mut lines = BufReader::new(handle.take_stdout().unwrap()).lines();
    let orphan = numbers(&lines.next().unwrap().unwrap());
    let report = handle.wait_timeout(Duration::from_secs(10)).expect("ends");
    assert!(report.success);
    let ok = gone_within(&orphan, Duration::from_secs(5));
    kill_all(&orphan);
    assert!(ok, "the orphan {orphan:?} outlived its agent tree");
}

/// Start the stand-in for Sorite and read the tree's pids, the
/// supervisor's pid and `ready`.
fn parent_with(args: &[&str]) -> (std::process::Child, Vec<u32>, u32) {
    parent_recording(args, None)
}

fn parent_recording(
    args: &[&str],
    records: Option<&std::path::Path>,
) -> (std::process::Child, Vec<u32>, u32) {
    let mut command = Command::new(PARENT);
    if let Some(dir) = records {
        command.env("IDE_TEST_RECORDS", dir);
    }
    let mut parent = command
        .args(args)
        .env("IDE_TEST_SUPERVISOR", SUPERVISOR)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(parent.stdout.take().unwrap()).lines();
    let pids = numbers(&lines.next().unwrap().unwrap());
    let supervisor = numbers(&lines.next().unwrap().unwrap())[0];
    assert_eq!(lines.next().unwrap().unwrap(), "ready");
    (parent, pids, supervisor)
}

#[test]
fn when_sorite_is_killed_the_supervisor_removes_the_agent_tree() {
    let (mut parent, pids, supervisor) = parent_with(&[FAKE, "tree"]);
    assert!(pids.iter().all(|p| alive(*p)));
    parent.kill().unwrap();
    parent.wait().unwrap();
    let mut all = pids.clone();
    all.push(supervisor);
    let ok = gone_within(&all, Duration::from_secs(5));
    kill_all(&all);
    assert!(
        ok,
        "left running: {:?}",
        all.iter().filter(|p| alive(**p)).collect::<Vec<_>>()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn when_sorite_is_killed_escaped_descendants_go_too() {
    let (mut parent, pids, supervisor) = parent_with(&[FAKE, "escape"]);
    parent.kill().unwrap();
    parent.wait().unwrap();
    let mut all = pids.clone();
    all.push(supervisor);
    let ok = gone_within(&all, Duration::from_secs(5));
    kill_all(&all);
    assert!(ok);
}

#[test]
fn a_tree_handed_to_the_person_outlives_sorite_like_the_person_s_own() {
    let (mut parent, pids, supervisor) = parent_with(&["release", FAKE, "tree"]);
    parent.kill().unwrap();
    parent.wait().unwrap();
    // The supervisor leaves; the tree stays.
    assert!(gone_within(&[supervisor], Duration::from_secs(5)));
    std::thread::sleep(Duration::from_millis(300));
    let still = pids.iter().all(|p| alive(*p));
    kill_all(&pids);
    assert!(still, "a handed-over tree was removed");
}

#[test]
fn a_killed_supervisor_ends_the_tree_s_handle_with_a_containment_failure() {
    let supervisor = Supervisor::new();
    let mut handle = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(handle.take_stdout().unwrap()).lines();
    let pids = numbers(&lines.next().unwrap().unwrap());
    let sup = handle.supervisor_pid().unwrap();
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(sup as i32).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    let report = handle.wait_timeout(Duration::from_secs(5)).expect("ends");
    assert!(!report.success);
    // No verified cgroup in this test: the root may be left running and is
    // what a residual record reports. Remove it here.
    kill_all(&pids);
}

#[test]
fn a_hung_supervisor_is_killed_after_the_acknowledgement_deadline() {
    let supervisor = Supervisor::new();
    let mut handle = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(handle.take_stdout().unwrap()).lines();
    let pids = numbers(&lines.next().unwrap().unwrap());
    let sup = handle.supervisor_pid().unwrap();
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(sup as i32).unwrap(),
        rustix::process::Signal::STOP,
    )
    .unwrap();
    let asked = Instant::now();
    handle.kill();
    let report = handle.wait_timeout(Duration::from_secs(8)).expect("ends");
    let took = asked.elapsed();
    assert!(!report.success);
    assert!(
        took >= Duration::from_millis(1900) && took < Duration::from_secs(6),
        "{took:?}"
    );
    kill_all(&pids);
}

#[test]
fn takeover_moves_the_generation_and_old_holders_no_longer_reach_the_tree() {
    let supervisor = Supervisor::new();
    let mut handle = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(handle.take_stdout().unwrap()).lines();
    let pids = numbers(&lines.next().unwrap().unwrap());
    let remaining = handle.hand_over_to_person().expect("handed over");
    assert_eq!(handle.holder(), Holder::Person);
    #[cfg(target_os = "linux")]
    assert!(remaining.is_empty(), "{remaining:?}");
    #[cfg(not(target_os = "linux"))]
    assert!(remaining.iter().any(|r| r.contains("core dumps")));
    // The agent's holder no longer selects it.
    assert_eq!(supervisor.terminate_held(AGENT, Duration::ZERO), 0);
    std::thread::sleep(Duration::from_millis(200));
    assert!(pids.iter().all(|p| alive(*p)));
    // A second takeover is refused (already the person's).
    assert!(handle.hand_over_to_person().is_err());
    // The person can still stop it.
    handle.kill();
    assert!(handle.wait_timeout(Duration::from_secs(10)).is_some());
    assert!(gone_within(&pids, Duration::from_secs(3)));
}

#[test]
fn without_a_supervisor_program_agent_trees_are_refused_not_started_directly() {
    // Its own process: the program is process-wide.
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "refusal_probe", "--ignored", "--nocapture"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("refused: process containment is not available"),
        "{text}"
    );
}

#[test]
#[ignore = "run by without_a_supervisor_program_agent_trees_are_refused_not_started_directly"]
fn refusal_probe() {
    set_supervisor_program(None);
    let spec = ProcessSpec::new(FAKE, std::env::temp_dir(), owner())
        .arg("exit")
        .held_by(AGENT);
    match Supervisor::new().spawn(spec, None) {
        Err(SpawnError::Containment { message, .. }) => println!("refused: {message}"),
        other => println!("not refused: {other:?}"),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn the_control_socket_never_reaches_the_tree() {
    let supervisor = Supervisor::new();
    let mut handle = supervisor.spawn(agent_spec(&["fds"]), None).unwrap();
    let mut out = String::new();
    handle
        .take_stdout()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    let fds: Vec<&str> = out.lines().collect();
    // 0, 1, 2 and the directory handle `read_dir` itself holds.
    assert!(fds.len() <= 4, "{fds:?}");
    assert!(!out.contains("socket:"), "{out}");
}

/// Descriptors Sorite inherited without close-on-exec (one at its natural
/// number, copies at 1023 and 4095) never reach the tree: the supervisor
/// marks them close-on-exec first (E-07). Where the kernel cannot, the
/// tree is refused instead, never started with them.
#[cfg(target_os = "linux")]
#[test]
fn inherited_descriptors_never_reach_the_agent_tree() {
    let out = Command::new(PARENT)
        .args([FAKE, "fds"])
        .env("IDE_TEST_SUPERVISOR", SUPERVISOR)
        .env("IDE_TEST_LEAK", "1")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let leaked: Vec<String> = text
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("leaked "))
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect();
    assert!(leaked.len() >= 2, "{text}");
    // SORITE_E07_EXPECT=sanitised (kernel 5.11+, syscall allowed) or
    // refused (syscall blocked or missing) makes the outcome mandatory.
    let expect = std::env::var("SORITE_E07_EXPECT").unwrap_or_default();
    if text.contains("refused:") {
        assert_ne!(expect, "sanitised", "{text}");
        assert!(text.contains("without close-on-exec"), "{text}");
        if expect == "refused" {
            assert!(text.contains("setting close-on-exec failed"), "{text}");
            // SORITE_E07_ERRNO: the errno a seccomp filter injects, which
            // the reason must name.
            if let Ok(code) = std::env::var("SORITE_E07_ERRNO") {
                assert!(text.contains(&format!("(os error {code})")), "{text}");
            }
        }
        return;
    }
    assert_ne!(expect, "refused", "{text}");
    assert!(
        text.contains("started"),
        "{text} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let fds: Vec<&str> = text.lines().filter(|l| l.starts_with("fd:")).collect();
    // An empty listing proves nothing: the tree must have seen 0, 1 and 2.
    assert!(listed_standard_streams(&text), "{text}");
    // 0, 1, 2 and the directory handle `read_dir` itself holds.
    assert!(fds.len() <= 4, "{fds:?}");
    // Anything from 3 up is the tree's own directory handle, never one of
    // the leaked pipes (which may share a number with it).
    for line in &fds {
        let mut parts = line.splitn(3, ':');
        let (n, target) = (parts.nth(1).unwrap_or(""), parts.next().unwrap_or(""));
        if n.parse::<i32>().is_ok_and(|n| n >= 3) {
            assert!(
                target.starts_with("/proc/") && target.ends_with("/fd"),
                "{line} reached the tree ({leaked:?})"
            );
        }
    }
}

/// Whether a `fds` listing has descriptors 0, 1 and 2 (an empty listing
/// means the tree could not read its table, which proves nothing).
#[cfg(target_os = "linux")]
fn listed_standard_streams(out: &str) -> bool {
    (0..3).all(|n| out.lines().any(|l| l.starts_with(&format!("fd:{n}:"))))
}

/// Linux 5.11 or later, where `close_range` takes `CLOSE_RANGE_CLOEXEC`.
#[cfg(target_os = "linux")]
fn kernel_has_close_range_cloexec() -> bool {
    let release = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    let mut parts = release.trim().split(|c: char| !c.is_ascii_digit());
    let major: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    let minor: u32 = parts.next().and_then(|p| p.parse().ok()).unwrap_or(0);
    (major, minor) >= (5, 11)
}

/// Agent trees started while other threads of Sorite keep opening and
/// closing descriptors without close-on-exec: none of those reaches a
/// tree, and no start is refused (the supervisor marks what it inherited
/// before it looks).
#[cfg(target_os = "linux")]
#[test]
fn concurrent_descriptor_churn_never_reaches_agent_trees() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    if std::env::var("SORITE_E07_EXPECT").as_deref() == Ok("refused")
        || !kernel_has_close_range_cloexec()
    {
        return; // Without the syscall every start with churn is refused.
    }
    let stop = Arc::new(AtomicBool::new(false));
    let churn: Vec<_> = (0..4)
        .map(|_| {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let pipe = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::empty());
                    std::thread::yield_now();
                    drop(pipe);
                }
            })
        })
        .collect();
    let supervisor = Supervisor::new();
    let mut failures = Vec::new();
    for i in 0..200 {
        match supervisor.spawn(agent_spec(&["fds"]), None) {
            Ok(mut handle) => {
                let mut out = String::new();
                handle
                    .take_stdout()
                    .unwrap()
                    .read_to_string(&mut out)
                    .unwrap();
                let _ = handle.wait_timeout(Duration::from_secs(10));
                if !listed_standard_streams(&out) {
                    failures.push(format!(
                        "start {i}: the tree could not list its descriptors: {out:?}"
                    ));
                }
                for line in out.lines() {
                    let mut parts = line.splitn(3, ':');
                    let (n, target) = (parts.nth(1).unwrap_or(""), parts.next().unwrap_or(""));
                    if n.parse::<i32>().is_ok_and(|n| n >= 3)
                        && !(target.starts_with("/proc/") && target.ends_with("/fd"))
                    {
                        failures.push(format!("start {i}: {line}"));
                    }
                }
            }
            Err(err) => failures.push(format!("start {i}: refused: {err}")),
        }
    }
    stop.store(true, Ordering::Relaxed);
    for t in churn {
        t.join().unwrap();
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The supervisor itself, driven over a raw socket: stale generations are
/// refused, including a stop that was sent before the takeover was seen.
#[test]
fn the_supervisor_refuses_stale_generations() {
    use ide_process::contained::protocol::{Command as C, Reply, VERSION};
    use std::io::Write;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    let (ours, theirs) = UnixStream::pair().unwrap();
    let mut child = Command::new(SUPERVISOR)
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let send = |c: &C| (&ours).write_all(&c.encode().unwrap()).unwrap();
    let recv = || {
        let mut prefix = [0u8; 4];
        (&ours).read_exact(&mut prefix).unwrap();
        let mut body = vec![0u8; u32::from_le_bytes(prefix) as usize];
        (&ours).read_exact(&mut body).unwrap();
        Reply::decode(&body).unwrap()
    };
    ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    send(&C::Hello {
        version: VERSION,
        parent_pid: std::process::id(),
        parent_start: 0,
        tree: "t".into(),
        generation: 1,
        memory_bytes: 0,
        processes: 0,
        cpu_millicores: 0,
        scope: false,
        sample_ms: 0,
    });
    assert!(matches!(recv(), Reply::Ready { .. }));
    // A start without descriptors is refused.
    send(&C::Start {
        program: FAKE.as_bytes().to_vec(),
        args: vec![b"sleep".to_vec()],
        cwd: b"/".to_vec(),
        env: Vec::new(),
        gives_way: false,
    });
    assert!(matches!(recv(), Reply::StartFailed { .. }));
    let _ = child.wait();

    // Again, with a running root.
    let (ours, theirs) = UnixStream::pair().unwrap();
    let mut child = Command::new(SUPERVISOR)
        .stdin(Stdio::from(OwnedFd::from(theirs)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    ours.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let configured = supervisor_round_trip(&ours);
    // Takeover to generation 2, then a stop of generation 1 (sent late,
    // as if in flight): refused, the root keeps running.
    let send = |c: &C| (&ours).write_all(&c.encode().unwrap()).unwrap();
    send(&C::Transfer {
        seq: 1,
        generation: 2,
    });
    send(&C::Terminate {
        seq: 2,
        generation: 1,
        grace_ms: 0,
    });
    let recv = || {
        let mut prefix = [0u8; 4];
        (&ours).read_exact(&mut prefix).unwrap();
        let mut body = vec![0u8; u32::from_le_bytes(prefix) as usize];
        (&ours).read_exact(&mut body).unwrap();
        Reply::decode(&body).unwrap()
    };
    assert!(matches!(
        recv(),
        Reply::Ack {
            seq: 1,
            generation: 2,
            ..
        }
    ));
    assert!(matches!(recv(), Reply::Refused { seq: 2, .. }));
    // Older and equal generations cannot transfer either.
    send(&C::Transfer {
        seq: 3,
        generation: 2,
    });
    assert!(matches!(recv(), Reply::Refused { seq: 3, .. }));
    std::thread::sleep(Duration::from_millis(100));
    assert!(alive(configured));
    kill_all(&[configured]);
    drop(ours);
    let _ = child.wait();
}

/// Hello and a start with real descriptors over a raw socket; returns the
/// root's pid.
fn supervisor_round_trip(ours: &std::os::unix::net::UnixStream) -> u32 {
    use ide_process::contained::protocol::{Command as C, Reply, VERSION};
    use std::io::Write;
    use std::os::fd::AsFd;
    (&*ours)
        .write_all(
            &C::Hello {
                version: VERSION,
                parent_pid: std::process::id(),
                parent_start: 0,
                tree: "t".into(),
                generation: 1,
                memory_bytes: 0,
                processes: 0,
                cpu_millicores: 0,
                scope: false,
                sample_ms: 0,
            }
            .encode()
            .unwrap(),
        )
        .unwrap();
    let read = || {
        let mut prefix = [0u8; 4];
        (&*ours).read_exact(&mut prefix).unwrap();
        let mut body = vec![0u8; u32::from_le_bytes(prefix) as usize];
        (&*ours).read_exact(&mut body).unwrap();
        Reply::decode(&body).unwrap()
    };
    assert!(matches!(read(), Reply::Ready { .. }));
    let null = std::fs::File::open("/dev/null").unwrap();
    let frame = C::Start {
        program: FAKE.as_bytes().to_vec(),
        args: vec![b"sleep".to_vec()],
        cwd: b"/".to_vec(),
        env: Vec::new(),
        gives_way: false,
    }
    .encode()
    .unwrap();
    let fds = [null.as_fd(), null.as_fd(), null.as_fd()];
    let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(3))];
    let mut control = rustix::net::SendAncillaryBuffer::new(&mut space);
    assert!(control.push(rustix::net::SendAncillaryMessage::ScmRights(&fds)));
    rustix::net::sendmsg(
        ours,
        &[std::io::IoSlice::new(&frame)],
        &mut control,
        rustix::net::SendFlags::empty(),
    )
    .unwrap();
    match read() {
        Reply::Started { pid, .. } => pid,
        other => panic!("{other:?}"),
    }
}

/// Monitored limits are aggregate per holder (ADR 0102 section 5): two
/// trees each within the share but together over it are both stopped, at
/// the next sample, with the reason. (Each tree alone fits, so a kernel
/// limit per tree does not end either first.)
#[cfg(target_os = "linux")]
#[test]
fn trees_together_over_the_share_are_stopped_with_the_reason() {
    let pool = ide_process::budget::Pool::new(1);
    pool.configure(ide_process::budget::Configured {
        processes: Some(3),
        sample_ms: Some(100),
        ..Default::default()
    });
    let supervisor = Supervisor::new().with_agent_pool(pool);
    let mut first = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(first.take_stdout().unwrap()).lines();
    let mut pids = numbers(&lines.next().unwrap().unwrap());
    let mut second = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(second.take_stdout().unwrap()).lines();
    pids.extend(numbers(&lines.next().unwrap().unwrap()));
    assert_eq!(pids.len(), 4);
    for handle in [&first, &second] {
        let report = handle
            .wait_timeout(Duration::from_secs(10))
            .expect("stopped");
        assert_eq!(report.reason, ExitReason::LimitExceeded);
        assert!(
            report
                .status
                .contains("process limit exceeded: 4 processes, limit 3"),
            "{}",
            report.status
        );
    }
    assert!(gone_within(&pids, Duration::from_secs(3)), "{pids:?}");
    // The share is free again.
    let third = supervisor.spawn(agent_spec(&["exit"]), None).unwrap();
    assert!(third.wait_timeout(Duration::from_secs(10)).is_some());
}

/// Usage is sampled only while the tree is the agent's: a tree handed to
/// the person no longer counts against the budget.
#[cfg(target_os = "linux")]
#[test]
fn a_tree_handed_to_the_person_leaves_the_budget() {
    let pool = ide_process::budget::Pool::new(1);
    pool.configure(ide_process::budget::Configured {
        processes: Some(3),
        sample_ms: Some(100),
        ..Default::default()
    });
    let supervisor = Supervisor::new().with_agent_pool(pool);
    let mut first = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(first.take_stdout().unwrap()).lines();
    let pids = numbers(&lines.next().unwrap().unwrap());
    first.hand_over_to_person().expect("handed over");
    let mut second = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(second.take_stdout().unwrap()).lines();
    let _ = lines.next();
    std::thread::sleep(Duration::from_millis(600));
    assert!(
        first.try_report().is_none(),
        "the person's tree keeps running"
    );
    assert!(second.try_report().is_none(), "two processes fit the share");
    second.terminate(Duration::from_millis(100));
    first.terminate(Duration::from_millis(100));
    assert!(second.wait_timeout(Duration::from_secs(10)).is_some());
    assert!(first.wait_timeout(Duration::from_secs(10)).is_some());
    assert!(gone_within(&pids, Duration::from_secs(3)));
}

/// The one record in `dir`: its state line.
fn record_state(dir: &std::path::Path) -> Option<String> {
    let recs: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "rec"))
        .collect();
    assert!(recs.len() <= 1, "{recs:?}");
    let text = std::fs::read_to_string(recs.first()?.path()).unwrap();
    text.lines()
        .find_map(|l| l.strip_prefix("state="))
        .map(str::to_owned)
}

/// Residual records (ADR 0102): written before the tree is relied on,
/// never touched while their Sorite lives, recovered after it dies.
#[test]
fn a_record_left_by_a_killed_sorite_is_recovered_once_the_tree_is_gone() {
    use ide_process::contained::residual;
    let dir = tempfile::tempdir().unwrap();
    let (mut parent, pids, supervisor) = parent_recording(&[FAKE, "tree"], Some(dir.path()));
    assert_eq!(record_state(dir.path()).as_deref(), Some("agent"));
    assert!(
        residual::recover(dir.path()).is_empty(),
        "a live Sorite's record is never touched"
    );
    assert!(pids.iter().all(|p| alive(*p)));
    parent.kill().unwrap();
    parent.wait().unwrap();
    let mut all = pids.clone();
    all.push(supervisor);
    assert!(gone_within(&all, Duration::from_secs(5)));
    // The supervisor removed the tree; its record outlived Sorite.
    assert_eq!(record_state(dir.path()).as_deref(), Some("agent"));
    let found = residual::recover(dir.path());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].settled, "{found:?}");
    assert_eq!(record_state(dir.path()), None);
}

#[test]
fn recovery_leaves_a_tree_handed_to_the_person_running() {
    use ide_process::contained::residual;
    let dir = tempfile::tempdir().unwrap();
    let (mut parent, pids, supervisor) =
        parent_recording(&["release", FAKE, "tree"], Some(dir.path()));
    assert_eq!(record_state(dir.path()).as_deref(), Some("transferred"));
    parent.kill().unwrap();
    parent.wait().unwrap();
    assert!(gone_within(&[supervisor], Duration::from_secs(5)));
    let found = residual::recover(dir.path());
    std::thread::sleep(Duration::from_millis(200));
    let still = pids.iter().all(|p| alive(*p));
    kill_all(&pids);
    assert!(still, "recovery stopped the person's tree");
    assert_eq!(found.len(), 1);
    assert!(
        found[0].settled && found[0].what.contains("handed to you"),
        "{found:?}"
    );
}

/// Sorite and the supervisor both gone with the tree still running: the
/// next recovery removes it (through its cgroup where there is one, else
/// the root through a verified pidfd) or reports what may remain.
#[cfg(target_os = "linux")]
#[test]
fn a_tree_whose_sorite_and_supervisor_both_died_is_recovered() {
    use ide_process::contained::residual;
    let dir = tempfile::tempdir().unwrap();
    let (mut parent, pids, supervisor) = parent_recording(&[FAKE, "tree"], Some(dir.path()));
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(supervisor as i32).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    assert!(gone_within(&[supervisor], Duration::from_secs(5)));
    // Give Sorite's monitor a moment (kernel cleanup where verified).
    std::thread::sleep(Duration::from_millis(300));
    parent.kill().unwrap();
    parent.wait().unwrap();
    let found = residual::recover(dir.path());
    let root_gone = gone_within(&pids[..1], Duration::from_secs(3));
    kill_all(&pids);
    assert!(root_gone, "{found:?}");
    match record_state(dir.path()) {
        // Removed through the cgroup (by Sorite or by recovery): settled.
        None => assert!(found.iter().all(|r| r.settled), "{found:?}"),
        // Root stopped through its pidfd; what it started may remain.
        Some(_) => assert!(
            found.len() == 1 && !found[0].settled && found[0].what.contains("may still run"),
            "{found:?}"
        ),
    }
}

/// Advisory overhead figures for the ledger (ADR 0102 section 8): start
/// latency with and without a supervisor, the supervisor's resident
/// memory, and one usage sample. Run with
/// `cargo test --release -p ide-process --test contained measure -- --ignored --nocapture`.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "measurement, run by hand"]
fn measure_overhead() {
    fn median(mut v: Vec<f64>) -> f64 {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    }
    configure();
    let supervisor = Supervisor::new();
    let mut person_ms = Vec::new();
    let mut agent_ms = Vec::new();
    for _ in 0..20 {
        let mut spec = ProcessSpec::new(FAKE, std::env::temp_dir(), owner()).arg("exit");
        spec.stdout = OutputMode::Piped;
        let t = Instant::now();
        let h = supervisor.spawn(spec, None).unwrap();
        person_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        h.wait_timeout(Duration::from_secs(10)).unwrap();
        let t = Instant::now();
        let h = supervisor.spawn(agent_spec(&["exit"]), None).unwrap();
        agent_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        h.wait_timeout(Duration::from_secs(10)).unwrap();
    }
    // E-07: with 100 descriptors inherited without close-on-exec, one of
    // them at 4095, the supervisor marks them and verifies the table.
    let leaked: Vec<_> = (0..50)
        .map(|_| rustix::pipe::pipe_with(rustix::pipe::PipeFlags::empty()).unwrap())
        .collect();
    let high = rustix::io::fcntl_dupfd_cloexec(&leaked[0].0, 4095).unwrap();
    rustix::io::fcntl_setfd(&high, rustix::io::FdFlags::empty()).unwrap();
    let mut inherited_ms = Vec::new();
    for _ in 0..20 {
        let t = Instant::now();
        let h = supervisor.spawn(agent_spec(&["exit"]), None).unwrap();
        inherited_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        h.wait_timeout(Duration::from_secs(10)).unwrap();
    }
    drop((leaked, high));
    let mut h = supervisor.spawn(agent_spec(&["tree"]), None).unwrap();
    let mut lines = BufReader::new(h.take_stdout().unwrap()).lines();
    let pids = numbers(&lines.next().unwrap().unwrap());
    let sup = h.supervisor_pid().unwrap();
    let status = std::fs::read_to_string(format!("/proc/{sup}/status")).unwrap();
    let rss_kib: u64 = status
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
        .unwrap();
    let t = Instant::now();
    for _ in 0..100 {
        std::hint::black_box(ide_process::contained::usage::from_proc(&pids));
    }
    let sample_us = t.elapsed().as_secs_f64() * 1e6 / 100.0;
    h.terminate(Duration::from_millis(100));
    h.wait_timeout(Duration::from_secs(10)).unwrap();
    println!(
        "{{\"metric\":\"agent_containment\",\"person_spawn_ms_median\":{:.2},\"agent_spawn_ms_median\":{:.2},\"agent_spawn_ms_median_100_inherited\":{:.2},\"supervisor_rss_kib\":{rss_kib},\"proc_sample_us\":{sample_us:.1}}}",
        median(person_ms),
        median(agent_ms),
        median(inherited_ms)
    );
}

/// AI off leaves nothing behind (ADR 0102 section 8): once the last
/// supervisor was reaped, the spawner thread ends after its idle time.
#[test]
fn the_spawner_thread_ends_after_the_last_supervisor() {
    let out = Command::new(PARENT)
        .args(["idle", FAKE, "exit"])
        .env("IDE_TEST_SUPERVISOR", SUPERVISOR)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("spawner gone"), "{text}");
}

/// The same as `a_tree_gives_way_from_its_first_instant`, for an agent's.
#[cfg(target_os = "linux")]
#[test]
fn an_agents_tree_gives_way_from_its_first_instant() {
    configure();
    let supervisor = Supervisor::new();
    let script = "nice & nice & nice & nice & nice & nice & nice & nice & wait";
    for _ in 0..30 {
        let mut s = ProcessSpec::new("/bin/sh", std::env::temp_dir(), owner())
            .args(["-c", script])
            .held_by(AGENT)
            .giving_way(true);
        s.stdout = OutputMode::Piped;
        let mut handle = supervisor.spawn(s, None).unwrap();
        let lines: Vec<String> = BufReader::new(handle.take_stdout().unwrap())
            .lines()
            .map(Result::unwrap)
            .collect();
        assert!(handle.wait_timeout(Duration::from_secs(10)).is_some());
        assert_eq!(lines, ["10"; 8]);
    }
}
