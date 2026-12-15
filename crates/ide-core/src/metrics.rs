//! Process-tree memory measurement.
//!
//! The IDE's footprint includes every child process (language servers).
//! On Linux this reads `/proc`: RSS from `status` and, where readable, PSS
//! from `smaps_rollup` (PSS divides shared pages between processes, so the
//! sum does not double-count shared libraries). Other platforms return
//! `None`; see the performance documentation.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessMemory {
    pub pid: u32,
    pub name: String,
    pub rss_kib: u64,
    pub pss_kib: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessTreeMemory {
    pub processes: Vec<ProcessMemory>,
}

impl ProcessTreeMemory {
    pub fn total_rss_kib(&self) -> u64 {
        self.processes.iter().map(|p| p.rss_kib).sum()
    }

    /// Sum of PSS if every process reported it.
    pub fn total_pss_kib(&self) -> Option<u64> {
        self.processes.iter().map(|p| p.pss_kib).sum()
    }
}

/// Memory of `root_pid` and all its descendants.
pub fn process_tree_memory(root_pid: u32) -> Option<ProcessTreeMemory> {
    imp::process_tree_memory(root_pid)
}

/// Linux reports CPU time in `/proc` in clock ticks of `USER_HZ`, which the
/// kernel's user-space ABI fixes at 100 per second.
pub const CPU_TICKS_PER_SECOND: u64 = 100;

/// One process as the resource monitor reads it. Each measure is `None`
/// where the platform or permissions do not give it; never zero.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessSample {
    pub pid: u32,
    pub parent: Option<u32>,
    pub name: String,
    /// Start time in clock ticks after boot: with the pid, tells a reused
    /// pid from the process seen before.
    pub start: Option<u64>,
    /// Resident set: counts every page in memory, shared ones in each
    /// process that maps them.
    pub rss_kib: Option<u64>,
    /// Proportional set: shared pages divided among the processes that
    /// share them, so sums do not count them twice.
    pub pss_kib: Option<u64>,
    /// Pages only this process maps (unique set).
    pub private_kib: Option<u64>,
    pub threads: Option<u32>,
    /// User and system CPU time, in [`CPU_TICKS_PER_SECOND`] ticks.
    pub cpu_ticks: Option<u64>,
}

/// `root` and its descendants, root first, at most `limit` processes
/// (`truncated` says whether more were found). `None` where the platform
/// gives no per-process figures (only Linux does here).
pub fn sample_tree(root: u32, limit: usize) -> Option<(Vec<ProcessSample>, bool)> {
    imp::sample_tree(root, limit)
}

/// CPU time the calling thread has used, in [`CPU_TICKS_PER_SECOND`]
/// ticks (Linux only): how the resource monitor measures its own cost.
pub fn thread_cpu_ticks() -> Option<u64> {
    imp::thread_cpu_ticks()
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{ProcessMemory, ProcessTreeMemory};
    use std::fs;

    fn status_field(status: &str, field: &str) -> Option<u64> {
        status
            .lines()
            .find_map(|l| l.strip_prefix(field))
            .and_then(|rest| rest.split_whitespace().next()?.parse().ok())
    }

    fn read_process(pid: u32) -> Option<ProcessMemory> {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let name = status
            .lines()
            .find_map(|l| l.strip_prefix("Name:"))
            .map(|n| n.trim().to_owned())
            .unwrap_or_default();
        let rss_kib = status_field(&status, "VmRSS:").unwrap_or(0);
        let pss_kib = fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))
            .ok()
            .and_then(|s| status_field(&s, "Pss:"));
        Some(ProcessMemory {
            pid,
            name,
            rss_kib,
            pss_kib,
        })
    }

    fn children(pid: u32) -> Vec<u32> {
        let Ok(tasks) = fs::read_dir(format!("/proc/{pid}/task")) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for task in tasks.filter_map(Result::ok) {
            if let Ok(list) = fs::read_to_string(task.path().join("children")) {
                out.extend(
                    list.split_whitespace()
                        .filter_map(|p| p.parse::<u32>().ok()),
                );
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// `/proc/<pid>/stat` after the name: state, parent, …, utime (14th
    /// field of the file), stime, …, threads (20th), start time (22nd).
    /// Parent, CPU ticks, threads and start time from `stat`.
    type Stat = (Option<u32>, Option<u64>, Option<u32>, Option<u64>);

    fn stat(pid: u32) -> Option<Stat> {
        let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let rest = &text[text.rfind(')')? + 1..];
        let f: Vec<&str> = rest.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
        let parent = num(1)
            .and_then(|p| u32::try_from(p).ok())
            .filter(|p| *p != 0);
        let cpu = num(11).zip(num(12)).map(|(u, s)| u + s);
        let threads = num(17).and_then(|t| u32::try_from(t).ok());
        Some((parent, cpu, threads, num(19)))
    }

    fn sample(pid: u32) -> Option<super::ProcessSample> {
        let (parent, cpu_ticks, threads, start) = stat(pid)?;
        let status = fs::read_to_string(format!("/proc/{pid}/status")).ok();
        let name = status
            .as_deref()
            .and_then(|s| s.lines().find_map(|l| l.strip_prefix("Name:")))
            .map(|n| n.trim().to_owned())
            .unwrap_or_default();
        let rss_kib = status.as_deref().and_then(|s| status_field(s, "VmRSS:"));
        let rollup = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).ok();
        let field = |name: &str| rollup.as_deref().and_then(|r| status_field(r, name));
        let private_kib = field("Private_Clean:")
            .zip(field("Private_Dirty:"))
            .map(|(c, d)| c + d);
        Some(super::ProcessSample {
            pid,
            parent,
            name,
            start,
            rss_kib,
            pss_kib: field("Pss:"),
            private_kib,
            threads,
            cpu_ticks,
        })
    }

    pub fn thread_cpu_ticks() -> Option<u64> {
        let text = fs::read_to_string("/proc/thread-self/stat").ok()?;
        let rest = &text[text.rfind(')')? + 1..];
        let f: Vec<&str> = rest.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
        num(11).zip(num(12)).map(|(u, s)| u + s)
    }

    pub fn sample_tree(root: u32, limit: usize) -> Option<(Vec<super::ProcessSample>, bool)> {
        let mut out = vec![sample(root)?];
        let mut stack = children(root);
        let mut seen = std::collections::HashSet::from([root]);
        let mut truncated = false;
        while let Some(pid) = stack.pop() {
            if !seen.insert(pid) {
                continue;
            }
            if out.len() >= limit {
                truncated = true;
                break;
            }
            // A process that ended between listing and reading is skipped.
            if let Some(s) = sample(pid) {
                out.push(s);
            }
            stack.extend(children(pid));
        }
        Some((out, truncated))
    }

    pub fn process_tree_memory(root_pid: u32) -> Option<ProcessTreeMemory> {
        let mut processes = vec![read_process(root_pid)?];
        let mut stack = children(root_pid);
        let mut seen = std::collections::HashSet::from([root_pid]);
        while let Some(pid) = stack.pop() {
            if !seen.insert(pid) || seen.len() > 4096 {
                continue;
            }
            if let Some(process) = read_process(pid) {
                processes.push(process);
            }
            stack.extend(children(pid));
        }
        Some(ProcessTreeMemory { processes })
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    pub fn process_tree_memory(_root_pid: u32) -> Option<super::ProcessTreeMemory> {
        None
    }

    pub fn sample_tree(_root: u32, _limit: usize) -> Option<(Vec<super::ProcessSample>, bool)> {
        None
    }

    pub fn thread_cpu_ticks() -> Option<u64> {
        None
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn measures_self_and_children() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        // `/proc/<pid>/task/<tid>/children` is documented as not always
        // reliable; one CI run missed a just-spawned child. Read again for
        // up to a second before judging.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let tree = loop {
            let tree = process_tree_memory(std::process::id()).unwrap();
            if tree.processes.iter().any(|p| p.pid == child.id())
                || std::time::Instant::now() > deadline
            {
                break tree;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(tree.processes[0].rss_kib > 0);
        assert!(
            tree.processes.iter().any(|p| p.pid == child.id()),
            "{tree:?}"
        );
        assert!(tree.total_rss_kib() >= tree.processes[0].rss_kib);
    }

    #[test]
    fn samples_name_their_parent_cpu_and_unique_memory() {
        let mut child = std::process::Command::new("sleep")
            .arg("5")
            .spawn()
            .unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        let (samples, truncated) = loop {
            let found = sample_tree(std::process::id(), 512).unwrap();
            if found.0.iter().any(|p| p.pid == child.id()) || std::time::Instant::now() > deadline {
                break found;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        let own = &samples[0];
        assert_eq!(own.pid, std::process::id());
        assert!(own.rss_kib.is_some_and(|r| r > 0));
        assert!(own.cpu_ticks.is_some() && own.threads.is_some_and(|t| t >= 1));
        // PSS and private memory need smaps_rollup (Linux 4.14 and newer).
        if let (Some(pss), Some(private), Some(rss)) = (own.pss_kib, own.private_kib, own.rss_kib) {
            assert!(private <= pss && pss <= rss, "{own:?}");
        }
        let sleeper = samples.iter().find(|p| p.pid == child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        let sleeper = sleeper.unwrap_or_else(|| panic!("{samples:?}"));
        assert_eq!(sleeper.parent, Some(std::process::id()));
        assert_eq!(sleeper.name, "sleep");
        assert!(!truncated);
        // The bound holds.
        let (one, more) = sample_tree(std::process::id(), 1).unwrap();
        assert_eq!(one.len(), 1);
        let _ = more;
    }
}
