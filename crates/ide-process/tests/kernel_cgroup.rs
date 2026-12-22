//! Kernel-level enforcement of agent tree limits on a real systemd Linux
//! (ADR 0102, AG-012 acceptance evidence): placement in the tree's
//! delegated scope, limits written and read back, memory, process and CPU
//! limits enforced by the kernel (monitoring is set to its slowest
//! interval, so only the kernel can act), descendants kept in the
//! workload, cleanup when the tree ends, when the supervisor or Sorite is
//! killed, and both; takeover lifting the limits.
//!
//! The kernel tests need a systemd user session with the memory, pids and
//! cpu controllers delegated (the `Kernel cgroup limits` CI job prepares
//! one) and are ignored elsewhere:
//! `cargo test -p ide-process --test kernel_cgroup -- --ignored --test-threads=1`.
//! The fail-closed test runs everywhere: without a systemd session the
//! tree must say that kernel limits are unavailable and still be held to
//! its monitored limits.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Once;
use std::time::{Duration, Instant};

use ide_process::budget::{Configured, Pool};
use ide_process::contained::{SupervisorProgram, set_supervisor_program};
use ide_process::{Holder, OutputMode, Owner, ProcessHandle, ProcessSpec, Supervisor};

const FAKE: &str = env!("CARGO_BIN_EXE_ide-fake-proc");
const SUPERVISOR: &str = env!("CARGO_BIN_EXE_ide-process-supervisor");
const PARENT: &str = env!("CARGO_BIN_EXE_ide-contained-parent");
const MIB: u64 = 1 << 20;
/// Monitoring at its slowest: anything stopped sooner was the kernel.
const NO_MONITOR: Option<u64> = Some(60_000);

fn configure() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        set_supervisor_program(Some(SupervisorProgram {
            program: PathBuf::from(SUPERVISOR),
            args: Vec::new(),
        }));
    });
}

/// The session the kernel tier needs; fails loudly where it is missing,
/// so the CI job can never pass by silently falling back.
fn require_session() {
    let runtime =
        std::env::var_os("XDG_RUNTIME_DIR").expect("XDG_RUNTIME_DIR for the user manager");
    let runtime = PathBuf::from(runtime);
    assert!(
        runtime.join("bus").exists() || runtime.join("systemd/private").exists(),
        "no systemd user manager under {}",
        runtime.display()
    );
    assert!(
        Path::new("/sys/fs/cgroup/cgroup.controllers").exists(),
        "not cgroup v2"
    );
}

fn supervisor(configured: Configured) -> Supervisor {
    configure();
    let pool = Pool::new(1);
    pool.configure(configured);
    Supervisor::new().with_agent_pool(pool)
}

fn spawn(supervisor: &Supervisor, args: &[&str]) -> (ProcessHandle, Vec<String>) {
    let owner = Owner {
        workspace: std::env::temp_dir(),
        provider: "kernel-cgroup-test".into(),
        operation: 1,
    };
    let mut spec = ProcessSpec::new(FAKE, std::env::temp_dir(), owner)
        .args(args)
        .held_by(Holder::AgentSession(3));
    spec.stdout = OutputMode::Piped;
    let mut handle = supervisor.spawn(spec, None).expect("start");
    assert!(handle.is_contained());
    let notes = handle.containment_notes();
    let first = BufReader::new(handle.take_stdout().unwrap())
        .lines()
        .next()
        .and_then(Result::ok)
        .unwrap_or_default();
    (handle, vec![first].into_iter().chain(notes).collect())
}

/// Every limit in `expected` (name, file, value) is kernel-enforced per the
/// notes, and nothing says kernel limits are unavailable.
fn assert_kernel_notes(notes: &[String], expected: &[(&str, &str, String)]) {
    assert!(
        !notes
            .iter()
            .any(|n| n.starts_with("kernel limits: unavailable")),
        "{notes:#?}"
    );
    for (name, file, value) in expected {
        let want = format!("{name}: kernel ({file} {value}, read back)");
        assert!(notes.contains(&want), "missing `{want}` in {notes:#?}");
    }
}

fn numbers(line: &str) -> Vec<u32> {
    line.split_whitespace()
        .filter_map(|w| w.parse().ok())
        .collect()
}

fn cgroup_of(pid: u32) -> Option<PathBuf> {
    let text = std::fs::read_to_string(format!("/proc/{pid}/cgroup")).ok()?;
    let path = text.lines().find_map(|l| l.strip_prefix("0::"))?.trim();
    Some(Path::new("/sys/fs/cgroup").join(path.trim_start_matches('/')))
}

fn read(dir: &Path, file: &str) -> String {
    std::fs::read_to_string(dir.join(file))
        .unwrap_or_else(|e| panic!("{}/{file}: {e}", dir.display()))
        .trim()
        .to_owned()
}

fn field(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|l| l.strip_prefix(&format!("{key} ")))
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or_else(|| panic!("no `{key}` in {text}"))
}

fn alive(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(text) => {
            let rest = &text[text.rfind(')').map_or(0, |i| i + 1)..];
            !rest.trim_start().starts_with('Z')
        }
        Err(_) => false,
    }
}

fn within(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    done()
}

/// No process in `dir` or below it (or `dir` is gone).
fn empty(dir: &Path) -> bool {
    let procs = std::fs::read_to_string(dir.join("cgroup.procs")).unwrap_or_default();
    if !procs.trim().is_empty() {
        return false;
    }
    std::fs::read_dir(dir).map_or(true, |entries| {
        entries
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .all(|e| empty(&e.path()))
    })
}

/// The workload cgroup of a tree whose root is `root`, checked to be the
/// `workload` child of a `sorite-agent-*.scope` under `sorite-agents.slice`.
fn workload_of(root: u32) -> PathBuf {
    let workload = cgroup_of(root).expect("root's cgroup");
    assert_eq!(
        workload.file_name().unwrap(),
        "workload",
        "{}",
        workload.display()
    );
    let scope = workload.parent().unwrap();
    let name = scope.file_name().unwrap().to_string_lossy().into_owned();
    assert!(
        name.starts_with("sorite-agent-") && name.ends_with(".scope"),
        "{}",
        scope.display()
    );
    assert_eq!(
        scope.parent().unwrap().file_name().unwrap(),
        "sorite-agents.slice",
        "{}",
        scope.display()
    );
    workload
}

/// Remove what a failed test left (only pids the test itself learned).
fn kill_all(pids: &[u32]) {
    for pid in pids {
        if alive(*pid)
            && let Some(p) = rustix::process::Pid::from_raw(*pid as i32)
        {
            let _ = rustix::process::kill_process(p, rustix::process::Signal::KILL);
        }
    }
}

fn evidence(test: &str, facts: &[(&str, String)]) {
    let line: Vec<String> = facts.iter().map(|(k, v)| format!("{k}={v}")).collect();
    println!("EVIDENCE {test}: {}", line.join(" "));
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn trees_are_placed_in_their_scope_with_limits_read_back_and_removed_with_it() {
    require_session();
    let s = supervisor(Configured {
        memory_bytes: Some(256 * MIB),
        processes: Some(16),
        cpu_millicores: Some(500),
        sample_ms: NO_MONITOR,
        ..Default::default()
    });
    let (handle, out) = spawn(&s, &["tree"]);
    let pids = numbers(&out[0]);
    assert_eq!(pids.len(), 2, "{out:?}");
    let notes = &out[1..];
    assert_kernel_notes(
        notes,
        &[
            ("memory", "memory.max", (256 * MIB).to_string()),
            ("processes", "pids.max", "16".into()),
            ("CPU rate", "cpu.max", "50000 100000".into()),
        ],
    );
    let workload = workload_of(pids[0]);
    // Descendants are born in the workload; the supervisor is outside it.
    assert_eq!(cgroup_of(pids[1]).unwrap(), workload);
    let sup = handle.supervisor_pid().unwrap();
    let scope = workload.parent().unwrap().to_path_buf();
    assert_eq!(cgroup_of(sup).unwrap(), scope.join("supervisor"));
    // What the kernel holds, independent of the notes.
    assert_eq!(read(&workload, "memory.max"), (256 * MIB).to_string());
    assert_eq!(read(&workload, "pids.max"), "16");
    assert_eq!(read(&workload, "cpu.max"), "50000 100000");
    let swap = workload.join("memory.swap.max");
    if swap.exists() {
        assert_eq!(read(&workload, "memory.swap.max"), "0");
        assert!(
            notes.iter().any(|n| n.starts_with("memory swap: kernel")),
            "{notes:#?}"
        );
    }
    assert_eq!(read(&workload, "pids.current"), "2");
    handle.terminate(Duration::from_secs(2));
    let report = handle.wait_timeout(Duration::from_secs(10)).expect("ends");
    let gone = within(Duration::from_secs(5), || pids.iter().all(|p| !alive(*p)));
    let emptied = within(Duration::from_secs(5), || empty(&scope));
    let removed = within(Duration::from_secs(10), || !scope.exists());
    kill_all(&pids);
    assert!(gone && emptied, "{report:?}");
    assert!(
        removed,
        "scope {} left behind after the tree ended",
        scope.display()
    );
    evidence(
        "placement",
        &[
            ("scope", scope.display().to_string()),
            ("notes", notes.join(" | ")),
            ("scope_removed", removed.to_string()),
        ],
    );
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn the_kernel_stops_a_tree_over_its_memory_limit() {
    require_session();
    let s = supervisor(Configured {
        memory_bytes: Some(64 * MIB),
        sample_ms: NO_MONITOR,
        ..Default::default()
    });
    // The grandchild touches 512 MiB, eight times the limit; swapping it
    // out is no way round (memory.swap.max 0).
    let (handle, out) = spawn(&s, &["alloc", "512"]);
    let pids = numbers(&out[0]);
    assert_kernel_notes(
        &out[1..],
        &[("memory", "memory.max", (64 * MIB).to_string())],
    );
    let workload = workload_of(pids[0]);
    let killed = within(Duration::from_secs(30), || !alive(pids[1]));
    let events = read(&workload, "memory.events");
    let peak = workload
        .join("memory.peak")
        .exists()
        .then(|| read(&workload, "memory.peak"));
    let current = read(&workload, "memory.current");
    // The tree lives on: the kernel acted, not Sorite's monitor.
    let root_alive = alive(pids[0]) && handle.wait_timeout(Duration::ZERO).is_none();
    handle.terminate(Duration::from_secs(2));
    let _ = handle.wait_timeout(Duration::from_secs(10));
    kill_all(&pids);
    assert!(
        killed,
        "the allocating process survived; memory.events: {events}"
    );
    assert!(field(&events, "oom_kill") >= 1, "{events}");
    if let Some(peak) = &peak {
        assert!(
            peak.parse::<u64>().unwrap() <= 64 * MIB,
            "memory.peak {peak}"
        );
    }
    assert!(
        root_alive,
        "the root was stopped too: Sorite acted, not the kernel"
    );
    evidence(
        "memory",
        &[
            ("limit", (64 * MIB).to_string()),
            ("asked", (512 * MIB).to_string()),
            ("oom_kill", field(&events, "oom_kill").to_string()),
            ("peak", peak.unwrap_or_else(|| "n/a".into())),
            ("current_after", current),
        ],
    );
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn the_kernel_refuses_processes_over_the_limit() {
    require_session();
    let s = supervisor(Configured {
        processes: Some(8),
        sample_ms: NO_MONITOR,
        ..Default::default()
    });
    let (handle, out) = spawn(&s, &["fork-loop", "40"]);
    let owner_pid = handle.pid();
    assert_kernel_notes(&out[1..], &[("processes", "pids.max", "8".into())]);
    let started = numbers(&out[0])[0];
    let workload = workload_of(owner_pid);
    let current: u64 = read(&workload, "pids.current").parse().unwrap();
    let events = read(&workload, "pids.events");
    let refused = field(&events, "max");
    handle.terminate(Duration::from_secs(2));
    let report = handle.wait_timeout(Duration::from_secs(10)).expect("ends");
    let emptied = within(Duration::from_secs(5), || empty(&workload));
    assert!(
        started <= 7,
        "{started} children started under pids.max 8 (root counts)"
    );
    assert!(current <= 8, "pids.current {current}");
    assert!(refused >= 1, "{events}");
    assert!(emptied, "{report:?}");
    evidence(
        "processes",
        &[
            ("limit", "8".into()),
            ("asked", "40 children".into()),
            ("started", started.to_string()),
            ("pids_current", current.to_string()),
            ("pids_events_max", refused.to_string()),
        ],
    );
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn the_kernel_holds_a_busy_tree_to_its_cpu_rate() {
    require_session();
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
    let s = supervisor(Configured {
        cpu_millicores: Some(500),
        sample_ms: NO_MONITOR,
        ..Default::default()
    });
    // Three busy threads would use up to three cores unconstrained.
    let (handle, out) = spawn(&s, &["spin", "3"]);
    assert_eq!(out[0], "spinning");
    assert_kernel_notes(&out[1..], &[("CPU rate", "cpu.max", "50000 100000".into())]);
    let workload = workload_of(handle.pid());
    std::thread::sleep(Duration::from_millis(500));
    let before = read(&workload, "cpu.stat");
    let start = Instant::now();
    std::thread::sleep(Duration::from_secs(4));
    let after = read(&workload, "cpu.stat");
    let wall = start.elapsed().as_micros() as u64;
    handle.terminate(Duration::from_secs(2));
    let _ = handle.wait_timeout(Duration::from_secs(10));
    let used = field(&after, "usage_usec") - field(&before, "usage_usec");
    let throttled = field(&after, "nr_throttled") - field(&before, "nr_throttled");
    let rate = used as f64 / wall as f64;
    // Half a core, with one period of slack either side of the window.
    assert!(
        rate <= 0.5 * 1.15,
        "used {rate:.2} cores under a 0.5 core quota"
    );
    assert!(throttled >= 10, "nr_throttled +{throttled}: {after}");
    evidence(
        "cpu",
        &[
            ("quota", "0.5 cores".into()),
            ("threads", "3".into()),
            ("machine_cores", cores.to_string()),
            ("used_cores", format!("{rate:.3}")),
            ("nr_throttled", throttled.to_string()),
        ],
    );
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn descendants_that_leave_the_session_stay_in_the_workload_and_go_with_the_tree() {
    require_session();
    let s = supervisor(Configured {
        sample_ms: NO_MONITOR,
        ..Default::default()
    });
    let (handle, out) = spawn(&s, &["escape"]);
    let pids = numbers(&out[0]);
    let workload = workload_of(pids[0]);
    assert!(
        within(Duration::from_secs(2), || cgroup_of(pids[1]).as_deref()
            == Some(workload.as_path())),
        "the setsid grandchild left the workload"
    );
    handle.terminate(Duration::from_secs(2));
    let _ = handle.wait_timeout(Duration::from_secs(10));
    let gone = within(Duration::from_secs(5), || pids.iter().all(|p| !alive(*p)));
    let emptied = within(Duration::from_secs(5), || empty(&workload));
    kill_all(&pids);
    assert!(gone && emptied);
    evidence("descendants", &[("escaped_removed", "true".into())]);
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn when_the_supervisor_is_killed_sorite_removes_the_tree_through_the_kernel() {
    require_session();
    let s = supervisor(Configured {
        sample_ms: NO_MONITOR,
        ..Default::default()
    });
    let (handle, out) = spawn(&s, &["escape"]);
    let pids = numbers(&out[0]);
    let workload = workload_of(pids[0]);
    let sup = handle.supervisor_pid().unwrap();
    rustix::process::kill_process(
        rustix::process::Pid::from_raw(sup as i32).unwrap(),
        rustix::process::Signal::KILL,
    )
    .unwrap();
    let report = handle.wait_timeout(Duration::from_secs(10)).expect("ends");
    // Nothing removed by the test before the check: the setsid grandchild
    // is out of reach of any group signal, so only cgroup.kill gets it.
    let gone = within(Duration::from_secs(5), || pids.iter().all(|p| !alive(*p)));
    let emptied = within(Duration::from_secs(5), || empty(&workload));
    kill_all(&pids);
    assert!(!report.success, "{report:?}");
    assert!(gone && emptied, "left after the supervisor died: {pids:?}");
    evidence("supervisor_killed", &[("kernel_cleanup", "removed".into())]);
}

fn parent(
    args: &[&str],
    env: &[(&str, &str)],
    remove: &[&str],
    records: Option<&Path>,
) -> (std::process::Child, Vec<u32>, u32, String) {
    let mut command = Command::new(PARENT);
    if let Some(dir) = records {
        command.env("IDE_TEST_RECORDS", dir);
    }
    for (k, v) in env {
        command.env(k, v);
    }
    for k in remove {
        command.env_remove(k);
    }
    let mut child = command
        .args(args)
        .env("IDE_TEST_SUPERVISOR", SUPERVISOR)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let notes = BufReader::new(child.stderr.take().unwrap())
        .lines()
        .map_while(Result::ok)
        .find_map(|l| l.strip_prefix("notes: ").map(str::to_owned))
        .unwrap_or_default();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let pids = numbers(&lines.next().unwrap().unwrap());
    let sup = numbers(&lines.next().unwrap().unwrap())[0];
    assert_eq!(lines.next().unwrap().unwrap(), "ready");
    (child, pids, sup, notes)
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn when_sorite_is_killed_the_tree_and_its_scope_go() {
    require_session();
    let (mut sorite, pids, sup, notes) = parent(&[FAKE, "escape"], &[], &[], None);
    assert!(notes.contains("processes: kernel (pids.max"), "{notes}");
    let scope = workload_of(pids[0]).parent().unwrap().to_path_buf();
    sorite.kill().unwrap();
    sorite.wait().unwrap();
    let mut all = pids.clone();
    all.push(sup);
    let gone = within(Duration::from_secs(5), || all.iter().all(|p| !alive(*p)));
    let removed = within(Duration::from_secs(10), || !scope.exists());
    kill_all(&all);
    assert!(gone, "left after Sorite died: {all:?}");
    assert!(removed, "scope {} left behind", scope.display());
    evidence("sorite_killed", &[("scope_removed", removed.to_string())]);
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn when_sorite_and_the_supervisor_both_die_recovery_removes_the_tree_through_the_kernel() {
    use ide_process::contained::residual;
    require_session();
    let dir = tempfile::tempdir().unwrap();
    let (mut sorite, pids, sup, _) = parent(&[FAKE, "escape"], &[], &[], Some(dir.path()));
    let workload = workload_of(pids[0]);
    // Sorite first, so neither it nor the (then orphaned) supervisor
    // gets to clean up: SIGKILL leaves no time between the two.
    sorite.kill().unwrap();
    let _ = rustix::process::kill_process(
        rustix::process::Pid::from_raw(sup as i32).unwrap(),
        rustix::process::Signal::KILL,
    );
    sorite.wait().unwrap();
    // Recovery leaves a tree alone while its supervisor still lives (it may
    // be cleaning up): wait until the killed supervisor is really gone.
    assert!(
        within(Duration::from_secs(5), || !alive(sup)),
        "the supervisor survived SIGKILL"
    );
    // The kernel may still report the killed supervisor while it exits;
    // recovery then rightly leaves the tree for its next run (every AI-on
    // and agent start). Run it again, as Sorite would, until it settles.
    let mut found = residual::recover(dir.path());
    let deadline = Instant::now() + Duration::from_secs(10);
    while !found.iter().all(|r| r.settled) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        found = residual::recover(dir.path());
    }
    let gone = within(Duration::from_secs(5), || pids.iter().all(|p| !alive(*p)));
    let emptied = within(Duration::from_secs(5), || empty(&workload));
    kill_all(&pids);
    assert!(gone && emptied, "{found:?}");
    assert!(found.iter().all(|r| r.settled), "{found:?}");
    evidence("both_killed", &[("recovered", format!("{found:?}"))]);
}

#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn takeover_lifts_the_kernel_limits_and_says_what_remains() {
    require_session();
    let s = supervisor(Configured {
        memory_bytes: Some(128 * MIB),
        processes: Some(8),
        cpu_millicores: Some(500),
        sample_ms: NO_MONITOR,
        ..Default::default()
    });
    let (handle, out) = spawn(&s, &["tree"]);
    let pids = numbers(&out[0]);
    let workload = workload_of(pids[0]);
    let remaining = handle.hand_over_to_person().expect("hand over");
    let memory = read(&workload, "memory.max");
    let processes = read(&workload, "pids.max");
    let cpu = read(&workload, "cpu.max");
    let swap = workload
        .join("memory.swap.max")
        .exists()
        .then(|| read(&workload, "memory.swap.max"));
    kill_all(&pids);
    let _ = handle.wait_timeout(Duration::from_secs(10));
    assert_eq!(memory, "max");
    assert_eq!(processes, "max");
    assert_eq!(cpu, "max 100000");
    if let Some(swap) = &swap {
        assert_eq!(swap, "max");
    }
    assert!(
        !remaining
            .iter()
            .any(|r| r.contains("memory.max") || r.contains("pids.max")),
        "{remaining:?}"
    );
    evidence("takeover", &[("remaining", remaining.join(" | "))]);
}

/// Descriptors this process (Sorite's stand-in) inherited without
/// close-on-exec from whatever started it. Under GitHub's runner there
/// are some; `SORITE_E07_REQUIRE_INHERITED=1` makes their presence
/// mandatory, so the test cannot pass because a wrapper hid them.
fn inherited_here() -> Vec<i32> {
    let mut found: Vec<i32> = std::fs::read_dir("/proc/self/fd")
        .unwrap()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok())
        .filter(|fd| *fd >= 3)
        .filter(|fd| {
            std::fs::read_to_string(format!("/proc/self/fdinfo/{fd}"))
                .ok()
                .and_then(|i| {
                    i.lines()
                        .find_map(|l| l.strip_prefix("flags:"))
                        .and_then(|v| u32::from_str_radix(v.trim(), 8).ok())
                })
                .is_some_and(|f| f & 0o2_000_000 == 0)
        })
        .collect();
    found.sort_unstable();
    found
}

/// E-07 with the launcher's own descriptors: whatever started the test
/// left open never reaches an agent tree, and the tree starts.
#[test]
#[ignore = "needs a systemd user session with delegated cgroup v2 controllers"]
fn the_launcher_s_inherited_descriptors_never_reach_the_agent_tree() {
    let inherited = inherited_here();
    if std::env::var_os("SORITE_E07_REQUIRE_INHERITED").is_some() {
        assert!(
            !inherited.is_empty(),
            "no inherited descriptors: the launcher's were hidden"
        );
    }
    let s = supervisor(Configured {
        sample_ms: NO_MONITOR,
        ..Default::default()
    });
    let owner = Owner {
        workspace: std::env::temp_dir(),
        provider: "kernel-cgroup-test".into(),
        operation: 1,
    };
    let mut spec = ProcessSpec::new(FAKE, std::env::temp_dir(), owner)
        .args(["fds"])
        .held_by(Holder::AgentSession(3));
    spec.stdout = OutputMode::Piped;
    let mut handle = s
        .spawn(spec, None)
        .expect("the tree starts despite inherited descriptors");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut handle.take_stdout().unwrap(), &mut out).unwrap();
    let _ = handle.wait_timeout(Duration::from_secs(10));
    // An empty listing proves nothing: the tree must have seen 0, 1 and 2.
    assert!(
        (0..3).all(|n| out.lines().any(|l| l.starts_with(&format!("fd:{n}:")))),
        "{out}"
    );
    let reached: Vec<&str> = out
        .lines()
        .filter(|l| {
            let mut parts = l.splitn(3, ':');
            let (n, target) = (parts.nth(1).unwrap_or(""), parts.next().unwrap_or(""));
            n.parse::<i32>().is_ok_and(|n| n >= 3)
                && !(target.starts_with("/proc/") && target.ends_with("/fd"))
        })
        .collect();
    assert!(
        reached.is_empty(),
        "{reached:?} (inherited here: {inherited:?})"
    );
    evidence(
        "inherited_descriptors",
        &[
            (
                "launcher",
                std::env::var("SORITE_E07_LAUNCHER").unwrap_or_else(|_| "direct".into()),
            ),
            ("inherited_by_sorite", format!("{inherited:?}")),
            ("reached_tree", "none".into()),
        ],
    );
}

/// Fail closed (runs everywhere): with no systemd user session the tree
/// never claims kernel limits, says they are unavailable, and is still
/// stopped by its monitored limits.
#[test]
fn without_a_systemd_session_kernel_limits_are_reported_unavailable_and_monitored_limits_hold() {
    let (mut sorite, pids, _sup, notes) = parent(
        &[FAKE, "tree"],
        &[("IDE_TEST_LIMITS", "processes=1,sample_ms=100")],
        &["XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS"],
        None,
    );
    let stopped = within(Duration::from_secs(5), || pids.iter().all(|p| !alive(*p)));
    let _ = sorite.kill();
    let _ = sorite.wait();
    kill_all(&pids);
    assert!(notes.contains("kernel limits: unavailable"), "{notes}");
    assert!(
        !notes.contains(": kernel ("),
        "claimed kernel limits: {notes}"
    );
    assert!(stopped, "the monitored process limit did not stop the tree");
}
