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

/// Nanoseconds in one `USER_HZ` tick.
const NS_PER_TICK: u64 = 1_000_000_000 / CPU_TICKS_PER_SECOND;

/// One process as the resource monitor reads it. Each measure is `None`
/// where the platform or permissions do not give it; never zero. Memory
/// measures are named for what each platform means by them; see
/// [`crate::resource_monitor::MemoryMeasure`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProcessSample {
    pub pid: u32,
    /// The process it descends from. On Windows, where processes are read
    /// through job objects, the first process of the job it is in.
    pub parent: Option<u32>,
    pub name: String,
    /// When it started (Linux: clock ticks after boot; Windows: the tree's
    /// serial number). With the pid, tells a reused pid from the process
    /// seen before.
    pub start: Option<u64>,
    /// Resident set (Linux, macOS): counts every page in memory, shared
    /// ones in each process that maps them.
    pub rss_kib: Option<u64>,
    /// Proportional set (Linux): shared pages divided among the processes
    /// that share them, so sums do not count them twice.
    pub pss_kib: Option<u64>,
    /// Pages only this process maps (Linux unique set).
    pub private_kib: Option<u64>,
    /// Windows working set: resident pages, shared ones included.
    pub working_set_kib: Option<u64>,
    /// Windows private commit: memory only this process can use, resident
    /// or paged out.
    pub private_commit_kib: Option<u64>,
    /// macOS physical footprint.
    pub phys_footprint_kib: Option<u64>,
    pub threads: Option<u32>,
    /// User and system CPU time, in nanoseconds.
    pub cpu_ns: Option<u64>,
    /// This process's CPU time is part of the given process's `cpu_ns`
    /// (Windows: a job reports CPU for all its processes together, on the
    /// job's first process).
    pub cpu_counted_with: Option<u32>,
}

/// `root` and its descendants, root first, at most `limit` processes
/// (`truncated` says whether more were found). `None` where the platform
/// gives no process table to walk (only Linux does here; Windows is read
/// through job objects, [`samples_from_jobs`]).
pub fn sample_tree(root: u32, limit: usize) -> Option<(Vec<ProcessSample>, bool)> {
    imp::sample_tree(root, limit)
}

/// Processor time that `root` and its descendants have used so far, in
/// nanoseconds; children that have ended are not in it. `None` where it
/// cannot be read (on Windows the job of a process tree says it).
pub fn tree_cpu_ns(root: u32) -> Option<u64> {
    if cfg!(target_os = "macos") {
        use ide_sys::process_metrics as pm;
        let (samples, _) = walk_tree(root, TREE_CPU_PROCESSES, &mut pm::read, &mut pm::children)?;
        return samples.iter().map(|s| s.cpu_ns).sum();
    }
    imp::tree_cpu_ticks(root, TREE_CPU_PROCESSES).map(|t| t.saturating_mul(NS_PER_TICK))
}

/// Processes counted by [`tree_cpu_ns`].
const TREE_CPU_PROCESSES: usize = 256;

/// This process alone, in the measures its platform gives (Linux `/proc`,
/// Windows and macOS E-06): what the measuring runs report about
/// themselves where no process table can be walked.
pub fn own_usage() -> Option<ProcessSample> {
    let own = std::process::id();
    if let Some((mut samples, _)) = sample_tree(own, 1) {
        return samples.pop();
    }
    ide_sys::process_metrics::read(own)
        .or_else(|_| ide_sys::process_metrics::Process::current().and_then(|p| p.read()))
        .ok()
        .map(|u| sample_from_usage(&u))
}

impl ProcessSample {
    /// The measures this sample has, by name, as one JSON object. A
    /// measure the platform does not give is left out, never zero.
    pub fn measures_json(&self) -> String {
        let measures = [
            ("pss_kib", self.pss_kib),
            ("private_kib", self.private_kib),
            ("rss_kib", self.rss_kib),
            ("working_set_kib", self.working_set_kib),
            ("private_commit_kib", self.private_commit_kib),
            ("phys_footprint_kib", self.phys_footprint_kib),
            ("cpu_ms", self.cpu_ns.map(|ns| ns / 1_000_000)),
            ("threads", self.threads.map(u64::from)),
        ];
        let given: Vec<String> = measures
            .iter()
            .filter_map(|(name, value)| value.map(|v| format!("\"{name}\":{v}")))
            .collect();
        format!("{{{}}}", given.join(","))
    }
}

/// CPU time the calling thread has used, in nanoseconds (Linux only): how
/// the resource monitor measures its own cost.
pub fn thread_cpu_ns() -> Option<u64> {
    imp::thread_cpu_ticks().map(|t| t.saturating_mul(NS_PER_TICK))
}

/// Samples built from what the supervisors' job objects report (Windows):
/// this process first (memory only; its CPU time has no safe source), then
/// each tree's first process, named by the program it was started with,
/// carrying the tree's CPU time and its own
/// memory, then the tree's other processes, whose CPU is counted with the
/// first and whose names and memory are unavailable. At most `limit` processes;
/// `truncated` says whether more were reported.
pub fn samples_from_jobs(
    own: u32,
    own_memory: ide_process::ProcessMemory,
    trees: &[ide_process::TreeUsage],
    limit: usize,
) -> (Vec<ProcessSample>, bool) {
    let mut out = vec![ProcessSample {
        pid: own,
        working_set_kib: own_memory.working_set_kib,
        private_commit_kib: own_memory.private_commit_kib,
        ..ProcessSample::default()
    }];
    let mut seen = std::collections::HashSet::from([own]);
    let mut truncated = false;
    for tree in trees {
        if !seen.insert(tree.pid) {
            continue;
        }
        if out.len() >= limit {
            truncated = true;
            break;
        }
        out.push(ProcessSample {
            pid: tree.pid,
            parent: Some(own),
            name: tree.program.clone().unwrap_or_default(),
            start: Some(tree.serial),
            working_set_kib: tree.root_working_set_kib,
            private_commit_kib: tree.root_private_commit_kib,
            cpu_ns: tree.cpu_ns,
            ..ProcessSample::default()
        });
        for &pid in tree.members.iter().flatten() {
            if !seen.insert(pid) {
                continue;
            }
            if out.len() >= limit {
                truncated = true;
                break;
            }
            out.push(ProcessSample {
                pid,
                parent: Some(tree.pid),
                cpu_counted_with: tree.cpu_ns.map(|_| tree.pid),
                ..ProcessSample::default()
            });
        }
    }
    (out, truncated)
}

/// What a process-tree walk could not account for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WalkGaps {
    /// More processes than the limit, or a child list that may be cut.
    pub truncated: bool,
    /// Processes or child lists the system refused or failed to read.
    pub unreadable: usize,
    /// Listed processes that were no longer the listed child when read
    /// (pid reused, or moved to another parent): not counted.
    pub changed: usize,
}

/// A sample from one E-06 reading (macOS measures and Windows measures
/// as the platform gives them).
pub fn sample_from_usage(u: &ide_sys::process_metrics::ProcessUsage) -> ProcessSample {
    ProcessSample {
        pid: u.pid,
        parent: u.parent,
        name: u.name.clone(),
        start: Some(u.start),
        rss_kib: u.memory.resident_kib,
        phys_footprint_kib: u.memory.phys_footprint_kib,
        working_set_kib: u.memory.working_set_kib,
        private_commit_kib: u.memory.private_commit_kib,
        threads: u.threads,
        cpu_ns: u.cpu_ns,
        ..ProcessSample::default()
    }
}

/// `root` and its descendants from a reader that lists children and
/// reads processes (macOS, E-06), root first, at most `limit` processes.
///
/// Identity across listing and reading: a listed child counts only if,
/// when read, its parent is still the process it was listed under and it
/// started no earlier than that parent (otherwise its pid was reused, or
/// it moved away, and it is not ours). A process that ended in between is
/// skipped; a refusal or failure is counted in [`WalkGaps::unreadable`],
/// never read as "no children". `None` when the root cannot be read.
pub fn walk_tree(
    root: u32,
    limit: usize,
    read: &mut dyn FnMut(
        u32,
    ) -> Result<
        ide_sys::process_metrics::ProcessUsage,
        ide_sys::process_metrics::Unavailable,
    >,
    children: &mut dyn FnMut(
        u32,
        usize,
    )
        -> Result<(Vec<u32>, bool), ide_sys::process_metrics::Unavailable>,
) -> Option<(Vec<ProcessSample>, WalkGaps)> {
    use ide_sys::process_metrics::Unavailable;
    let first = read(root).ok()?;
    let mut out = vec![sample_from_usage(&first)];
    let mut gaps = WalkGaps::default();
    let mut seen = std::collections::HashSet::from([root]);
    let mut queue = std::collections::VecDeque::from([(root, first.start)]);
    while let Some((parent, parent_start)) = queue.pop_front() {
        if out.len() >= limit {
            gaps.truncated = true;
            break;
        }
        let kids = match children(parent, limit) {
            Ok((kids, cut)) => {
                gaps.truncated |= cut;
                kids
            }
            Err(Unavailable::Exited) => continue,
            Err(_) => {
                gaps.unreadable += 1;
                continue;
            }
        };
        for pid in kids {
            if !seen.insert(pid) {
                continue;
            }
            if out.len() >= limit {
                gaps.truncated = true;
                break;
            }
            match read(pid) {
                Ok(u) if u.parent == Some(parent) && u.start >= parent_start => {
                    queue.push_back((pid, u.start));
                    out.push(sample_from_usage(&u));
                }
                Ok(_) => gaps.changed += 1,
                Err(Unavailable::Exited) => {}
                Err(_) => gaps.unreadable += 1,
            }
        }
    }
    Some((out, gaps))
}

/// Processes opened while listed in a job (Windows, E-06), kept only if
/// the job still lists them after the handle was opened: the open handle
/// pins the pid, so a pid still in the same tree (same serial) is the
/// job's process and not an unrelated one that reused the pid. Returns
/// the confirmed ones and how many were dropped.
pub fn confirmed_members<T>(
    opened: Vec<(u64, u32, T)>,
    after: &[ide_process::TreeUsage],
) -> (Vec<(u32, T)>, usize) {
    let mut kept = Vec::new();
    let mut dropped = 0;
    for (serial, pid, handle) in opened {
        let still = after
            .iter()
            .any(|t| t.serial == serial && t.members.as_ref().is_some_and(|m| m.contains(&pid)));
        if still {
            kept.push((pid, handle));
        } else {
            dropped += 1;
        }
    }
    (kept, dropped)
}

/// Put each confirmed job member's own memory on its sample. Its CPU time
/// stays counted with the job's first process (`cpu_counted_with`), so
/// nothing is counted twice; a tree's first process keeps the memory read
/// through its supervisor.
pub fn apply_member_memory(
    samples: &mut [ProcessSample],
    readings: &std::collections::HashMap<u32, ide_sys::process_metrics::Memory>,
) {
    for s in samples.iter_mut() {
        // Roots carry their tree's serial as `start`; members carry none.
        if s.start.is_some() {
            continue;
        }
        if let Some(m) = readings.get(&s.pid) {
            s.working_set_kib = m.working_set_kib;
            s.private_commit_kib = m.private_commit_kib;
        }
    }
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
        let cpu_ns = cpu_ticks.map(|t| t.saturating_mul(super::NS_PER_TICK));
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
            cpu_ns,
            ..super::ProcessSample::default()
        })
    }

    pub fn thread_cpu_ticks() -> Option<u64> {
        let text = fs::read_to_string("/proc/thread-self/stat").ok()?;
        let rest = &text[text.rfind(')')? + 1..];
        let f: Vec<&str> = rest.split_whitespace().collect();
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok());
        num(11).zip(num(12)).map(|(u, s)| u + s)
    }

    pub fn tree_cpu_ticks(root: u32, limit: usize) -> Option<u64> {
        let mut total = stat(root)?.1?;
        let mut stack = children(root);
        let mut seen = std::collections::HashSet::from([root]);
        while let Some(pid) = stack.pop() {
            if seen.len() >= limit || !seen.insert(pid) {
                continue;
            }
            total += stat(pid).and_then(|s| s.1).unwrap_or(0);
            stack.extend(children(pid));
        }
        Some(total)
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

    pub fn tree_cpu_ticks(_root: u32, _limit: usize) -> Option<u64> {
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
    fn a_trees_processor_time_grows_with_work() {
        let own = std::process::id();
        let before = super::tree_cpu_ns(own).unwrap();
        let start = std::time::Instant::now();
        let mut n = 0u64;
        while start.elapsed() < std::time::Duration::from_millis(60) {
            n = std::hint::black_box(n + 1);
        }
        assert!(super::tree_cpu_ns(own).unwrap() > before);
        assert_eq!(super::tree_cpu_ns(u32::MAX), None);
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
        assert!(own.cpu_ns.is_some() && own.threads.is_some_and(|t| t >= 1));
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

/// The E-06 integration rules, with readers standing in for the system:
/// identity across listing and reading, refusals kept apart from empty
/// lists, bounds, and Windows job confirmation.
#[cfg(test)]
mod e06_integration {
    use super::*;
    use ide_sys::process_metrics::{Memory, ProcessUsage, Unavailable};
    use std::collections::HashMap;

    fn usage(pid: u32, parent: u32, start: u64) -> ProcessUsage {
        ProcessUsage {
            pid,
            parent: Some(parent),
            name: format!("p{pid}"),
            start,
            cpu_ns: Some(u64::from(pid) * 1000),
            threads: Some(1),
            memory: Memory {
                resident_kib: Some(100),
                phys_footprint_kib: Some(50),
                ..Memory::default()
            },
        }
    }

    type Table = HashMap<u32, Result<ProcessUsage, Unavailable>>;
    type Kids = HashMap<u32, Result<(Vec<u32>, bool), Unavailable>>;

    fn walk(table: &Table, kids: &Kids, limit: usize) -> Option<(Vec<ProcessSample>, WalkGaps)> {
        let mut read = |pid: u32| table.get(&pid).cloned().unwrap_or(Err(Unavailable::Exited));
        let mut children =
            |pid: u32, _: usize| kids.get(&pid).cloned().unwrap_or(Ok((Vec::new(), false)));
        walk_tree(1, limit, &mut read, &mut children)
    }

    #[test]
    fn a_walk_counts_only_children_that_are_still_ours() {
        let table: Table = HashMap::from([
            (1, Ok(usage(1, 0, 100))),
            (2, Ok(usage(2, 1, 200))),
            // Listed under 1, but read with another parent: moved away.
            (3, Ok(usage(3, 99, 300))),
            // Listed under 1 with its parent, but started before it: the
            // pid was reused by an older process. Impossible for a child.
            (4, Ok(usage(4, 1, 50))),
            // Ended between listing and reading.
            (5, Err(Unavailable::Exited)),
            // Refused.
            (6, Err(Unavailable::AccessDenied)),
            (7, Ok(usage(7, 2, 400))),
        ]);
        let kids: Kids = HashMap::from([
            (1, Ok((vec![2, 3, 4, 5, 6], false))),
            (2, Ok((vec![7], false))),
            // A refused child list is a gap, not "no children".
            (7, Err(Unavailable::Failed(12))),
        ]);
        let (samples, gaps) = walk(&table, &kids, 64).unwrap();
        let pids: Vec<u32> = samples.iter().map(|s| s.pid).collect();
        assert_eq!(pids, [1, 2, 7]);
        assert_eq!(
            gaps,
            WalkGaps {
                truncated: false,
                unreadable: 2,
                changed: 2
            }
        );
        let seven = &samples[2];
        assert_eq!(seven.parent, Some(2));
        assert_eq!(seven.start, Some(400));
        assert_eq!(seven.phys_footprint_kib, Some(50));
        assert_eq!(seven.rss_kib, Some(100));
        assert_eq!(seven.working_set_kib, None, "no Windows measure on macOS");
        assert_eq!(seven.pss_kib, None, "nothing is labelled PSS");
    }

    #[test]
    fn a_walk_is_bounded_and_an_unreadable_root_reads_nothing() {
        let mut table: Table = HashMap::from([(1, Ok(usage(1, 0, 1)))]);
        let mut kids: Kids = HashMap::new();
        kids.insert(1, Ok(((2..40).collect(), true)));
        for pid in 2..40 {
            table.insert(pid, Ok(usage(pid, 1, 10)));
        }
        let (samples, gaps) = walk(&table, &kids, 8).unwrap();
        assert_eq!(samples.len(), 8);
        assert!(gaps.truncated);
        table.insert(1, Err(Unavailable::AccessDenied));
        assert!(walk(&table, &kids, 8).is_none());
    }

    fn tree(serial: u64, pid: u32, members: &[u32]) -> ide_process::TreeUsage {
        ide_process::TreeUsage {
            pid,
            serial,
            members: Some(members.to_vec()),
            cpu_ns: Some(5_000),
            active: Some(u32::try_from(members.len()).unwrap()),
            ..ide_process::TreeUsage::default()
        }
    }

    #[test]
    fn only_members_the_job_still_lists_after_opening_are_read() {
        let opened = vec![(1, 11, "a"), (1, 12, "b"), (2, 21, "c"), (1, 13, "d")];
        let after = [
            tree(1, 10, &[10, 11, 13]),
            // Tree 2 was replaced by a new tree reusing pid 20: serial 3.
            tree(3, 20, &[20, 21]),
        ];
        let (kept, dropped) = confirmed_members(opened, &after);
        assert_eq!(kept, vec![(11, "a"), (13, "d")]);
        assert_eq!(dropped, 2);
    }

    #[test]
    fn member_memory_is_added_and_job_cpu_is_counted_once() {
        let trees = [tree(1, 10, &[10, 11, 12])];
        let (mut samples, _) =
            samples_from_jobs(1, ide_process::ProcessMemory::default(), &trees, 64);
        let readings = HashMap::from([
            (
                11,
                Memory {
                    working_set_kib: Some(300),
                    private_commit_kib: Some(200),
                    ..Memory::default()
                },
            ),
            // A reading for the tree's first process is ignored: its memory
            // comes from the supervisor.
            (
                10,
                Memory {
                    working_set_kib: Some(9),
                    ..Memory::default()
                },
            ),
        ]);
        apply_member_memory(&mut samples, &readings);
        let by = |pid: u32| samples.iter().find(|s| s.pid == pid).unwrap();
        assert_eq!(by(11).private_commit_kib, Some(200));
        assert_eq!(by(11).working_set_kib, Some(300));
        assert_eq!(by(12).private_commit_kib, None, "unread stays unknown");
        assert_eq!(by(10).working_set_kib, None);
        // CPU: the job total on its first process only.
        assert_eq!(by(10).cpu_ns, Some(5_000));
        assert_eq!(by(11).cpu_ns, None);
        assert_eq!(by(11).cpu_counted_with, Some(10));
    }
}

#[cfg(test)]
mod own_usage_tests {
    /// Memory and CPU time of this process on every system Sorite runs on:
    /// before, Windows and macOS measuring runs printed no memory at all.
    #[test]
    fn this_process_reads_itself_on_every_platform() {
        let own = super::own_usage().expect("this process can read itself");
        assert_eq!(own.pid, std::process::id());
        let memory = own
            .pss_kib
            .or(own.phys_footprint_kib)
            .or(own.private_commit_kib);
        assert!(memory.is_some_and(|kib| kib > 500), "{own:?}");
        assert!(own.cpu_ns.is_some(), "{own:?}");
        let json: serde_json::Value = serde_json::from_str(&own.measures_json()).unwrap();
        assert!(json.get("cpu_ms").is_some(), "{json}");
        assert!(
            json.as_object().unwrap().values().all(|v| v.is_u64()),
            "{json}"
        );
    }
}
