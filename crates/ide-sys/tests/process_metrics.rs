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
        end(child);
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
