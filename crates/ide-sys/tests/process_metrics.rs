//! Register entry E-06 on the real operating system (ADR 0064 section 7):
//! success and failure paths, ended processes, pid identity, bounds,
//! resource cleanup and use from several threads. Run on macOS, Windows
//! and Linux CI; on Linux the calls report `Unsupported`.
#![cfg_attr(
    not(any(windows, target_os = "macos")),
    allow(dead_code, unused_imports)
)]

use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use ide_sys::process_metrics::{self, Unavailable};

fn sleeper() -> Child {
    #[cfg(windows)]
    let mut command = {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-Command", "Start-Sleep -Seconds 30"]);
        c
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut c = Command::new("sleep");
        c.arg("30");
        c
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start a sleeping child")
}

fn end(mut child: Child) {
    let _ = child.kill();
    let _ = child.wait();
}

/// Time per call, reported (advisory, never a gate).
fn report(what: &str, times: &mut [Duration]) {
    times.sort();
    let q = |p: f64| times[((times.len() - 1) as f64 * p).round() as usize];
    println!(
        "{{\"metric\":\"{what}\",\"calls\":{},\"median_us\":{:.1},\"p95_us\":{:.1},\"max_us\":{:.1}}}",
        times.len(),
        q(0.5).as_secs_f64() * 1e6,
        q(0.95).as_secs_f64() * 1e6, // not a size: a percentile
        times[times.len() - 1].as_secs_f64() * 1e6,
    );
}

/// A child killed while another thread keeps reading it: every read is
/// either a measurement or "ended", never a failure or a stale reading
/// after the end, and once it is reaped it stays ended.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn a_process_ended_while_being_sampled_reads_as_ended() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    for _ in 0..5 {
        let child = sleeper();
        let pid = child.id();
        let stop = Arc::new(AtomicBool::new(false));
        // Ended only once it is being read: a busy machine may not start
        // the thread for a long time.
        let (reading, started) = std::sync::mpsc::channel();
        let reader = {
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                #[cfg(windows)]
                let process = ide_sys::process_metrics::Process::open(pid).unwrap();
                let mut ended = false;
                let mut reads = 0;
                while !stop.load(Ordering::Relaxed) || !ended {
                    #[cfg(windows)]
                    let result = process.read();
                    #[cfg(target_os = "macos")]
                    let result = process_metrics::read(pid);
                    match result {
                        Ok(usage) => {
                            assert!(!ended, "read as running after it ended: {usage:?}");
                            assert_eq!(usage.pid, pid);
                        }
                        Err(Unavailable::Exited) => ended = true,
                        Err(e) => panic!("{e}"),
                    }
                    reads += 1;
                    if reads == 1 {
                        let _ = reading.send(());
                    }
                    assert!(reads < 1_000_000, "never seen to end");
                }
                reads
            })
        };
        started.recv().expect("the process was never read");
        std::thread::sleep(Duration::from_millis(50));
        end(child);
        stop.store(true, Ordering::Relaxed);
        assert!(reader.join().unwrap() > 0);
    }
}

/// A helper run as a child: spins one thread for `E06_SPIN_MS` of wall
/// time, says so on stdout, then idles until killed.
#[test]
#[ignore = "a helper the CPU accuracy test starts"]
fn spin_helper() {
    let Some(ms) = std::env::var("E06_SPIN_MS")
        .ok()
        .and_then(|v| v.parse().ok())
    else {
        return;
    };
    let end = Instant::now() + Duration::from_millis(ms);
    let mut x = 0u64;
    while Instant::now() < end {
        x = std::hint::black_box(x.wrapping_mul(31).wrapping_add(7));
    }
    println!("spun {x}");
    std::thread::sleep(Duration::from_secs(30));
}

/// CPU time of a child that spun one thread for `spin` of wall time and
/// now idles, read with `read_cpu` once it says it is done.
#[cfg(any(windows, target_os = "macos"))]
fn spun_cpu(spin: Duration, read_cpu: impl Fn(u32) -> u64) -> (u64, u64) {
    use std::io::BufRead;
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "spin_helper",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("E06_SPIN_MS", spin.as_millis().to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut lines = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
    assert!(lines.any(|l| l.is_ok_and(|l| l.contains("spun"))));
    let first = read_cpu(pid);
    std::thread::sleep(Duration::from_millis(300));
    let idle = read_cpu(pid);
    end(child);
    (first, idle)
}

/// The CPU time read for a controlled workload matches it: one thread
/// spinning for 800 ms of wall time uses close to 800 ms of CPU (less if
/// the machine was busy, a little more for the test harness starting),
/// and idling adds almost nothing. A wrong time unit (the Mach timebase
/// is 125/3 on Apple silicon) would be off by a factor of about 40.
#[cfg(any(windows, target_os = "macos"))]
#[test]
fn cpu_time_matches_a_controlled_workload() {
    let spin = Duration::from_millis(800);
    #[cfg(target_os = "macos")]
    let read_cpu = |pid: u32| process_metrics::read(pid).unwrap().cpu_ns.unwrap();
    #[cfg(windows)]
    let read_cpu = |pid: u32| {
        ide_sys::process_metrics::Process::open(pid)
            .unwrap()
            .read()
            .unwrap()
            .cpu_ns
            .unwrap()
    };
    let (cpu, idle) = spun_cpu(spin, read_cpu);
    let ratio = cpu as f64 / spin.as_nanos() as f64;
    println!(
        "{{\"metric\":\"e06_cpu_accuracy\",\"os\":\"{}\",\"arch\":\"{}\",\"spin_ms\":{},\"cpu_ms\":{:.1},\"ratio\":{:.3},\"idle_300ms_cpu_ms\":{:.1}}}",
        std::env::consts::OS,
        std::env::consts::ARCH,
        spin.as_millis(),
        cpu as f64 / 1e6,
        ratio,
        idle.saturating_sub(cpu) as f64 / 1e6
    );
    assert!(
        (0.4..=1.6).contains(&ratio),
        "cpu {cpu} ns for {spin:?} of spinning"
    );
    assert!(idle >= cpu, "CPU time ran backwards");
    // Idle: under 100 ms of CPU in 300 ms.
    assert!(idle - cpu < 100_000_000, "{cpu} -> {idle}");
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    #[allow(unused_imports)]
    use ide_sys::process_metrics::Process;

    #[test]
    fn this_process_reads_with_macos_measures_only() {
        let own = process_metrics::read(std::process::id()).unwrap();
        assert_eq!(own.pid, std::process::id());
        assert!(own.memory.resident_kib.is_some_and(|k| k > 0), "{own:?}");
        assert!(
            own.memory.phys_footprint_kib.is_some_and(|k| k > 0),
            "{own:?}"
        );
        // Windows measures are never filled in on macOS.
        assert_eq!(own.memory.working_set_kib, None);
        assert_eq!(own.memory.private_commit_kib, None);
        assert!(own.cpu_ns.is_some_and(|c| c > 0), "{own:?}");
        assert!(own.threads.is_some_and(|t| t >= 1), "{own:?}");
        assert!(!own.name.is_empty());
        // CPU time does not run backwards between reads of one process.
        let again = process_metrics::read(std::process::id()).unwrap();
        assert_eq!(again.start, own.start, "same process, same start");
        assert!(again.cpu_ns >= own.cpu_ns);
    }

    #[test]
    fn a_child_is_listed_read_and_reported_ended() {
        let child = sleeper();
        let pid = child.id();
        let deadline = Instant::now() + Duration::from_secs(2);
        let listed = loop {
            let (pids, _) = process_metrics::children(std::process::id(), 512).unwrap();
            if pids.contains(&pid) || Instant::now() > deadline {
                break pids;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(listed.contains(&pid), "{listed:?}");
        let read = process_metrics::read(pid).unwrap();
        assert_eq!(read.parent, Some(std::process::id()));
        assert_eq!(read.name, "sleep");
        // A process with no children has an empty list, said to be whole.
        assert_eq!(process_metrics::children(pid, 8), Ok((Vec::new(), false)));
        end(child);
        // A parent that is gone is an error, never an empty tree.
        assert!(process_metrics::children(pid, 8).is_err());
        // Reaped: the pid no longer names a process (unless reused, which
        // shows as a different start time).
        match process_metrics::read(pid) {
            Err(Unavailable::Exited) => {}
            Ok(other) => assert_ne!(other.start, read.start, "a reused pid is a new process"),
            Err(e) => panic!("{e}"),
        }
        assert_eq!(process_metrics::read(0), Err(Unavailable::Exited));
        assert_eq!(process_metrics::read(u32::MAX), Err(Unavailable::Exited));
    }

    /// A child that has ended but is not reaped yet (a zombie) keeps its
    /// pid, so this cannot be a reused pid: it must read as ended, and
    /// listing its children must fail, never answer an empty list.
    #[test]
    fn an_ended_child_not_yet_reaped_reads_as_ended() {
        let mut child = Command::new("true")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let deadline = Instant::now() + Duration::from_secs(5);
        let read = loop {
            let read = process_metrics::read(pid);
            if read.is_err() || Instant::now() > deadline {
                break read;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(read, Err(Unavailable::Exited));
        assert_eq!(process_metrics::children(pid, 8), Err(Unavailable::Exited));
        // Still not reaped: the answers did not come from a free pid.
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn the_child_list_is_bounded() {
        let children: Vec<Child> = (0..3).map(|_| sleeper()).collect();
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            let (pids, _) = process_metrics::children(std::process::id(), 512).unwrap();
            if children.iter().all(|c| pids.contains(&c.id())) || Instant::now() > deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let (one, more) = process_metrics::children(std::process::id(), 1).unwrap();
        assert_eq!(one.len(), 1);
        assert!(more);
        let (none, more) = process_metrics::children(std::process::id(), 0).unwrap();
        assert!(none.is_empty() && more);
        children.into_iter().for_each(end);
    }

    #[test]
    fn another_users_process_is_refused_or_read_never_misreported() {
        // launchd (pid 1) belongs to root. Unprivileged reads are refused;
        // either way the answer is honest.
        match process_metrics::read(1) {
            Ok(usage) => assert_eq!(usage.pid, 1),
            Err(e) => assert_eq!(e, Unavailable::AccessDenied, "{e}"),
        }
    }

    #[test]
    fn reads_from_several_threads_and_cost() {
        let own = std::process::id();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(move || {
                    for _ in 0..500 {
                        process_metrics::read(own).unwrap();
                        process_metrics::children(own, 64).unwrap();
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let mut times = Vec::new();
        for _ in 0..1000 {
            let began = Instant::now();
            process_metrics::read(own).unwrap();
            times.push(began.elapsed());
        }
        report("e06_macos_read", &mut times);
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    #[allow(unused_imports)]
    use ide_sys::process_metrics::Process;

    fn handle_count() -> u64 {
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {}).HandleCount", std::process::id()),
            ])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
    }

    #[test]
    fn this_process_reads_with_windows_measures_only() {
        let own = Process::current().unwrap().read().unwrap();
        assert_eq!(own.pid, std::process::id());
        assert!(own.memory.working_set_kib.is_some_and(|k| k > 0), "{own:?}");
        assert!(
            own.memory.private_commit_kib.is_some_and(|k| k > 0),
            "{own:?}"
        );
        assert_eq!(own.memory.resident_kib, None);
        assert_eq!(own.memory.phys_footprint_kib, None);
        assert!(own.cpu_ns.is_some());
        assert!(own.start > 0);
        // Reading one's own process needs no open; nothing to free.
        assert_eq!(
            process_metrics::read(own.pid),
            Err(Unavailable::Unsupported)
        );
    }

    #[test]
    fn a_child_is_read_through_its_handle_and_reported_ended() {
        let child = sleeper();
        let pid = child.id();
        let process = Process::open(pid).unwrap();
        let read = process.read().unwrap();
        assert_eq!(read.pid, pid);
        assert!(read.memory.working_set_kib.is_some());
        end(child);
        // The handle keeps the ended process identified: it reads as ended,
        // never as whatever process gets the pid next.
        assert_eq!(process.read(), Err(Unavailable::Exited));
        drop(process);
        match Process::open(pid).and_then(|p| p.read()) {
            Err(Unavailable::Exited) => {}
            Ok(other) => assert_ne!(other.start, read.start, "a reused pid is a new process"),
            Err(e) => panic!("{e}"),
        }
        assert_eq!(Process::open(0).unwrap_err(), Unavailable::Exited);
    }

    #[test]
    fn a_process_that_exited_with_code_259_reads_as_ended() {
        // 259 is STILL_ACTIVE, the code GetExitCodeProcess gives a live
        // process; the exit time tells them apart.
        let mut child = Command::new("cmd")
            .args(["/C", "exit 259"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let status = child.wait().unwrap();
        assert_eq!(status.code(), Some(259));
        // `child` still holds its handle, so the ended process (and its
        // pid) is kept and can be opened.
        let process = Process::open(pid).unwrap();
        assert_eq!(process.read(), Err(Unavailable::Exited));
        drop(child);
    }

    #[test]
    fn a_protected_process_is_refused_or_read_never_misreported() {
        // The System process (pid 4).
        match Process::open(4).and_then(|p| p.read()) {
            Ok(usage) => assert_eq!(usage.pid, 4),
            Err(e) => assert!(
                matches!(e, Unavailable::AccessDenied | Unavailable::Failed(_)),
                "{e}"
            ),
        }
    }

    /// Handle-count stability measured in a process of its own, so no
    /// other test's threads, pipes or children open handles meanwhile.
    /// The child (this test binary, running only
    /// `handle_stability_helper`) warms up, takes a baseline, then runs
    /// four rounds over every path, each of 4,000 calls:
    ///
    /// - open and read a running process;
    /// - open a pid that names no process (`OpenProcess` itself fails
    ///   with `ERROR_INVALID_PARAMETER`; the pid is a multiple of 4 far
    ///   above any real pid);
    /// - open and read a process that has ended while its handle is held
    ///   (read refused after the handle is open);
    /// - open the System process (refused, or read, by the system).
    ///
    /// One leaked handle per call would add at least 1,000 handles per
    /// round. The count may move by a few handles the runtime opens
    /// lazily (thread pool, console, the `powershell` pipes used to read
    /// the count), so the check is: no round ends more than 16 above the
    /// baseline, and the last round is at most 4 above the first (no
    /// growth across 12,000 further calls).
    #[test]
    fn handle_count_is_stable_in_an_isolated_process() {
        let out = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "windows::handle_stability_helper",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("E06_HANDLES", "1")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        // The helper's figure can follow the harness's "test name ... " on
        // the same line, so it is taken from wherever it starts.
        for line in stdout.lines() {
            if let Some(at) = line.find("{\"metric\"") {
                println!("{}", &line[at..]);
            }
        }
        assert!(
            out.status.success() && stdout.contains("handles stable"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    #[ignore = "a helper the isolated handle test starts"]
    fn handle_stability_helper() {
        if std::env::var_os("E06_HANDLES").is_none() {
            return;
        }
        const ABSENT: u32 = 0xFFFF_FFF0;
        let running = sleeper();
        // Ended, but its handle is held by `ended`, so its pid stays.
        let mut ended = Command::new("cmd")
            .args(["/C", "exit 0"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        ended.wait().unwrap();
        let round = |n: usize| {
            let mut refused = 0;
            for _ in 0..n {
                Process::open(running.id()).unwrap().read().unwrap();
                match Process::open(ABSENT) {
                    Err(Unavailable::Exited) => refused += 1,
                    other => panic!("pid {ABSENT} opened: {other:?}"),
                }
                let process = Process::open(ended.id()).unwrap();
                assert_eq!(process.read(), Err(Unavailable::Exited));
                drop(process);
                let _ = Process::open(4).and_then(|p| p.read());
            }
            refused
        };
        round(200); // warm-up: lazily opened runtime handles settle
        let baseline = handle_count();
        let mut counts = Vec::new();
        for _ in 0..4 {
            assert_eq!(round(1000), 1000, "every absent pid refused by OpenProcess");
            counts.push(handle_count());
        }
        println!(
            "{{\"metric\":\"e06_windows_handles\",\"baseline\":{baseline},\"after_rounds\":{counts:?},\"calls_per_round\":4000}}"
        );
        assert!(
            counts.iter().all(|c| *c <= baseline + 16),
            "{baseline} -> {counts:?}"
        );
        assert!(
            counts[3] <= counts[0] + 4,
            "growth: {baseline} -> {counts:?}"
        );
        drop(ended);
        end(running);
        println!("handles stable");
    }

    #[test]
    fn handles_are_released_on_every_path() {
        let child = sleeper();
        let pid = child.id();
        let before = handle_count();
        for _ in 0..2000 {
            let p = Process::open(pid).unwrap();
            p.read().unwrap();
        }
        // Failed opens leave nothing either.
        for _ in 0..500 {
            let _ = Process::open(0);
        }
        let after = handle_count();
        end(child);
        // Allow for the runtime's own handles (threads, the powershell
        // pipes), never one per call.
        assert!(after < before + 50, "{before} -> {after}");
    }

    #[test]
    fn reads_from_several_threads_and_cost() {
        let child = sleeper();
        let pid = child.id();
        let threads: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(move || {
                    for _ in 0..500 {
                        Process::open(pid).unwrap().read().unwrap();
                    }
                })
            })
            .collect();
        threads.into_iter().for_each(|t| t.join().unwrap());
        let mut times = Vec::new();
        for _ in 0..1000 {
            let began = Instant::now();
            Process::open(pid).unwrap().read().unwrap();
            times.push(began.elapsed());
        }
        end(child);
        report("e06_windows_open_read", &mut times);
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
#[test]
fn other_platforms_report_unsupported() {
    let child = sleeper();
    assert_eq!(
        process_metrics::read(child.id()),
        Err(Unavailable::Unsupported)
    );
    assert_eq!(
        process_metrics::children(std::process::id(), 8),
        Err(Unavailable::Unsupported)
    );
    assert_eq!(
        process_metrics::Process::open(child.id()).unwrap_err(),
        Unavailable::Unsupported
    );
    assert_eq!(
        process_metrics::Process::current().unwrap_err(),
        Unavailable::Unsupported
    );
    end(child);
}
