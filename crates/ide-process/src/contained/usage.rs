//! One sample of an agent tree's usage, taken by its supervisor (ADR 0102
//! section 5). Monitored limits are best-effort detection at the
//! sampling interval: a tree can exceed a limit between two samples, and
//! what each system can count differs (stated per field).
//!
//! - Linux with a verified cgroup: the kernel's own totals from the
//!   workload cgroup (`memory.current`, `pids.current`, `cpu.stat`
//!   `usage_usec`, which includes every process that already exited).
//! - Linux without one: `/proc` for the root and its descendants (resident
//!   memory, count, user and system time) plus the supervisor's own
//!   `cutime` and `cstime`, the CPU time of descendants it reaped. A
//!   process reaped by an ancestor that is itself never reaped is lost.
//! - macOS: E-06 reads of the root and its descendants found by walking
//!   children (bounded); the CPU time of exited descendants is lost.

pub use crate::budget::Usage;

/// Descendants walked at most per sample.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAX_WALK: usize = 1024;

/// Totals from a verified workload cgroup.
#[cfg(target_os = "linux")]
pub fn from_cgroup(workload: &std::path::Path) -> Usage {
    let read = |name: &str| std::fs::read_to_string(workload.join(name)).ok();
    Usage {
        memory_bytes: read("memory.current").and_then(|t| t.trim().parse().ok()),
        processes: read("pids.current").and_then(|t| t.trim().parse().ok()),
        cpu_usec: read("cpu.stat").and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("usage_usec "))
                .and_then(|v| v.trim().parse().ok())
        }),
    }
}

/// Totals over `members` (the root and its descendants) from `/proc`,
/// plus the supervisor's reaped children.
#[cfg(target_os = "linux")]
pub fn from_proc(members: &[u32]) -> Usage {
    let page = rustix::param::page_size() as u64;
    let ticks = rustix::param::clock_ticks_per_second().max(1);
    let mut memory = 0u64;
    let mut cpu_ticks = 0u64;
    let mut live = 0u64;
    for pid in members {
        let Some((utime, stime)) = times(&format!("/proc/{pid}/stat"), 11) else {
            continue;
        };
        live += 1;
        cpu_ticks += utime + stime;
        if let Some(resident) = std::fs::read_to_string(format!("/proc/{pid}/statm"))
            .ok()
            .and_then(|t| t.split_whitespace().nth(1)?.parse::<u64>().ok())
        {
            memory += resident * page;
        }
    }
    // cutime and cstime: what the supervisor's reaped children used,
    // including what they reaped.
    if let Some((cutime, cstime)) = times("/proc/self/stat", 13) {
        cpu_ticks += cutime + cstime;
    }
    Usage {
        memory_bytes: Some(memory),
        processes: Some(live),
        cpu_usec: Some(cpu_ticks.saturating_mul(1_000_000) / ticks),
    }
}

/// Two consecutive numeric fields of a `stat` file, counted from just
/// after the command name (`11` is utime, `13` is cutime).
#[cfg(target_os = "linux")]
fn times(path: &str, at: usize) -> Option<(u64, u64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let rest = &text[text.rfind(')')? + 1..];
    let fields: Vec<&str> = rest.split_whitespace().collect();
    Some((
        fields.get(at)?.parse().ok()?,
        fields.get(at + 1)?.parse().ok()?,
    ))
}

/// The root and the descendants found by walking children (macOS, E-06).
#[cfg(target_os = "macos")]
pub fn from_walk(root: u32) -> Usage {
    use ide_sys::process_metrics as pm;
    let mut queue = vec![root];
    let mut i = 0;
    while i < queue.len() && queue.len() < MAX_WALK {
        if let Ok((kids, _)) = pm::children(queue[i], MAX_WALK - queue.len()) {
            queue.extend(kids.into_iter().filter(|k| *k != 0));
        }
        i += 1;
    }
    let mut usage = Usage {
        memory_bytes: Some(0),
        processes: Some(0),
        cpu_usec: Some(0),
    };
    for pid in queue {
        let Ok(read) = pm::read(pid) else { continue };
        usage.processes = usage.processes.map(|n| n + 1);
        usage.memory_bytes = match (usage.memory_bytes, read.memory.resident_kib) {
            (Some(total), Some(kib)) => Some(total + kib * 1024),
            _ => None,
        };
        usage.cpu_usec = match (usage.cpu_usec, read.cpu_ns) {
            (Some(total), Some(ns)) => Some(total + ns / 1000),
            _ => None,
        };
    }
    usage
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_cgroup_sample_reads_the_kernel_totals() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("memory.current"), "4096\n").unwrap();
        std::fs::write(dir.path().join("pids.current"), "3\n").unwrap();
        std::fs::write(
            dir.path().join("cpu.stat"),
            "usage_usec 1500\nuser_usec 1000\nsystem_usec 500\n",
        )
        .unwrap();
        assert_eq!(
            from_cgroup(dir.path()),
            Usage {
                memory_bytes: Some(4096),
                processes: Some(3),
                cpu_usec: Some(1500),
            }
        );
        std::fs::remove_file(dir.path().join("pids.current")).unwrap();
        assert_eq!(
            from_cgroup(dir.path()).processes,
            None,
            "unreadable: unknown"
        );
    }

    #[test]
    fn a_proc_sample_counts_live_members_only() {
        let me = std::process::id();
        let usage = from_proc(&[me, u32::MAX - 1]);
        assert_eq!(usage.processes, Some(1));
        assert!(usage.memory_bytes.unwrap() > 0);
        assert!(usage.cpu_usec.is_some());
    }
}
