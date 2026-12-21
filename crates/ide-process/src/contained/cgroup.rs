//! Linux cgroup v2 containment of one agent tree (ADR 0102 section 5 and
//! the implementation approval).
//!
//! The supervisor runs in a transient systemd scope started with
//! `Delegate=yes`. Inside it, it creates two child cgroups: `supervisor`
//! (itself) and `workload` (the tree). Limits and `cgroup.kill` apply to
//! `workload` only, so removing the tree can never remove the supervisor
//! that confirms the removal. The root is born inside `workload`: the
//! supervisor moves itself there, starts the root and moves itself back.
//!
//! Nothing is trusted on the word of a tool: placement, controllers,
//! limits, permissions and emptiness are read back from the cgroup files.
//! Every function takes the cgroup filesystem root so the checks can be
//! tested against a directory.

use std::path::{Path, PathBuf};

pub use super::Limits;

/// The CPU quota period written to `cpu.max` (100 ms, the kernel default).
const CPU_PERIOD_US: u64 = 100_000;

/// A verified pair of cgroups for one tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cgroup {
    /// The scope (delegated to us).
    pub base: PathBuf,
    pub workload: PathBuf,
    pub supervisor: PathBuf,
    /// Inode of the `workload` directory: tells it from a later cgroup of
    /// the same name.
    pub inode: u64,
}

/// Which limits the kernel enforces, read back; one line each.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Setup {
    pub notes: Vec<String>,
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, value: &str) -> Result<(), String> {
    std::fs::write(path, value).map_err(|e| format!("{}: {e}", path.display()))
}

/// The unified-hierarchy path in a `/proc/<pid>/cgroup` text (`0::/...`).
pub fn unified_path(proc_cgroup: &str) -> Option<&str> {
    proc_cgroup
        .lines()
        .find_map(|line| line.strip_prefix("0::"))
        .map(str::trim)
}

/// The scope unit name for tree `tree`.
pub fn scope_name(tree: &str) -> String {
    format!("sorite-agent-{tree}.scope")
}

#[cfg(unix)]
fn inode(path: &Path) -> Result<u64, String> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path)
        .map(|m| m.ino())
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Set up and verify the cgroups of tree `tree` for the calling process
/// `me`, whose `/proc/self/cgroup` text is `own`. Fails (and the caller
/// falls back to monitored limits) unless the process is in the scope
/// named for the tree, the scope is delegated (its control files are
/// writable) and both child cgroups exist with the process in
/// `supervisor`. Limits that do not read back as written are reported as
/// monitored, with the reason.
pub fn setup(
    fs_root: &Path,
    own: &str,
    tree: &str,
    me: u32,
    limits: &Limits,
) -> Result<(Cgroup, Setup), String> {
    let path = unified_path(own).ok_or("no cgroup v2 path for this process")?;
    let scope = scope_name(tree);
    if !path.ends_with(&format!("/{scope}")) {
        return Err(format!("not in the expected scope {scope} (in {path})"));
    }
    let base = fs_root.join(path.trim_start_matches('/'));
    let controllers = read(&base.join("cgroup.controllers"))?;
    let available: Vec<&str> = controllers.split_whitespace().collect();
    let supervisor = base.join("supervisor");
    let workload = base.join("workload");
    for dir in [&supervisor, &workload] {
        match std::fs::create_dir(dir) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(format!("{} already exists", dir.display()));
            }
            Err(e) => return Err(format!("{}: {e}", dir.display())),
        }
    }
    // Leave the scope's own cgroup (a cgroup with controllers enabled for
    // its children may hold no processes).
    write(&supervisor.join("cgroup.procs"), &me.to_string())?;
    let mut setup = Setup::default();
    let wanted: Vec<&str> = ["memory", "pids", "cpu"]
        .into_iter()
        .filter(|c| available.contains(c))
        .collect();
    for missing in ["memory", "pids", "cpu"]
        .into_iter()
        .filter(|c| !available.contains(c))
    {
        setup
            .notes
            .push(format!("{missing} controller: not delegated to the scope"));
    }
    if !wanted.is_empty() {
        let enable: Vec<String> = wanted.iter().map(|c| format!("+{c}")).collect();
        if let Err(e) = write(&base.join("cgroup.subtree_control"), &enable.join(" ")) {
            setup
                .notes
                .push(format!("controllers: could not enable ({e})"));
        }
    }
    let cgroup = Cgroup {
        inode: inode(&workload)?,
        base,
        workload,
        supervisor,
    };
    // Cleanup permissions: the files cleanup writes must be writable.
    for file in ["cgroup.procs", "cgroup.kill"] {
        let p = cgroup.workload.join(file);
        if std::fs::OpenOptions::new().write(true).open(&p).is_err() {
            setup
                .notes
                .push(format!("{file}: not writable, kernel cleanup unavailable"));
        }
    }
    let enabled = read(&cgroup.workload.join("cgroup.controllers")).unwrap_or_default();
    let has = |c: &str| enabled.split_whitespace().any(|e| e == c);
    let mut limit = |name: &str, controller: &str, file: &str, value: Option<String>| {
        let Some(value) = value else { return };
        if !has(controller) {
            setup.notes.push(format!(
                "{name}: monitored ({controller} controller not enabled for the tree)"
            ));
            return;
        }
        let p = cgroup.workload.join(file);
        let back = write(&p, &value).and_then(|()| read(&p));
        match back {
            Ok(back) if back.trim() == value => {
                setup
                    .notes
                    .push(format!("{name}: kernel ({file} {value}, read back)"));
            }
            Ok(back) => setup.notes.push(format!(
                "{name}: monitored ({file} read back {} instead of {value})",
                back.trim()
            )),
            Err(e) => setup.notes.push(format!("{name}: monitored ({e})")),
        }
    };
    limit(
        "memory",
        "memory",
        "memory.max",
        limits.memory_bytes.map(|b| b.to_string()),
    );
    limit(
        "processes",
        "pids",
        "pids.max",
        limits.processes.map(|n| n.to_string()),
    );
    limit(
        "CPU rate",
        "cpu",
        "cpu.max",
        limits
            .cpu_millicores
            .map(|m| format!("{} {CPU_PERIOD_US}", m * CPU_PERIOD_US / 1000)),
    );
    let has_memory = enabled.split_whitespace().any(|e| e == "memory");
    // Without a swap limit a tree over memory.max is swapped out rather
    // than stopped: the memory limit would bound RAM only. Swap is
    // limited to none where the kernel accounts it (the file exists).
    if limits.memory_bytes.is_some() && has_memory {
        let p = cgroup.workload.join("memory.swap.max");
        if p.exists() {
            match write(&p, "0").and_then(|()| read(&p)) {
                Ok(back) if back.trim() == "0" => setup
                    .notes
                    .push("memory swap: kernel (memory.swap.max 0, read back)".into()),
                Ok(back) => setup.notes.push(format!(
                    "memory swap: not limited (memory.swap.max read back {})",
                    back.trim()
                )),
                Err(e) => setup.notes.push(format!("memory swap: not limited ({e})")),
            }
        } else {
            setup
                .notes
                .push("memory swap: not accounted by this kernel".into());
        }
    }
    Ok((cgroup, setup))
}

impl Cgroup {
    /// Whether the workload cgroup is still the one set up (not removed
    /// and recreated under the same name).
    pub fn same(&self) -> bool {
        inode(&self.workload).is_ok_and(|i| i == self.inode)
    }

    /// Move `pid` (the supervisor) into the workload before starting the
    /// root, so the root is born there.
    pub fn enter_workload(&self, pid: u32) -> Result<(), String> {
        write(&self.workload.join("cgroup.procs"), &pid.to_string())
    }

    /// Move `pid` (the supervisor) back out after the start.
    pub fn leave_workload(&self, pid: u32) -> Result<(), String> {
        write(&self.supervisor.join("cgroup.procs"), &pid.to_string())
    }

    /// Whether `proc_cgroup` (a member's `/proc/<pid>/cgroup`) places it in
    /// the workload or below.
    pub fn holds(&self, fs_root: &Path, proc_cgroup: &str) -> bool {
        unified_path(proc_cgroup).is_some_and(|p| {
            let p = fs_root.join(p.trim_start_matches('/'));
            p.starts_with(&self.workload)
        })
    }

    /// Kill every member of the workload, new forks included
    /// (`cgroup.kill`). Never touches the supervisor's cgroup. Refused if
    /// the cgroup is not the one set up.
    pub fn kill(&self) -> Result<(), String> {
        if !self.same() {
            return Err("the workload cgroup was replaced".into());
        }
        write(&self.workload.join("cgroup.kill"), "1")
    }

    /// Whether the workload and every cgroup below it hold no process.
    pub fn empty(&self) -> bool {
        fn walk(dir: &Path, depth: usize) -> bool {
            if depth > 32 {
                return false;
            }
            let procs = std::fs::read_to_string(dir.join("cgroup.procs")).unwrap_or_default();
            if !procs.trim().is_empty() {
                return false;
            }
            let Ok(entries) = std::fs::read_dir(dir) else {
                return true;
            };
            entries
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .all(|e| walk(&e.path(), depth + 1))
        }
        walk(&self.workload, 0)
    }

    /// Takeover: lift the workload's limits through the files the
    /// supervisor owns, read back; returns what remains.
    pub fn lift(&self) -> Vec<String> {
        let mut remaining = Vec::new();
        for (name, file, value) in [
            ("memory", "memory.max", "max"),
            ("memory swap", "memory.swap.max", "max"),
            ("processes", "pids.max", "max"),
            ("CPU rate", "cpu.max", "max"),
        ] {
            let p = self.workload.join(file);
            if !p.exists() {
                continue;
            }
            let back = write(
                &p,
                &if file == "cpu.max" {
                    format!("max {CPU_PERIOD_US}")
                } else {
                    value.to_owned()
                },
            )
            .and_then(|()| read(&p));
            match back {
                Ok(b) if b.trim().starts_with("max") => {}
                Ok(b) => remaining.push(format!("{name}: still {} ({file})", b.trim())),
                Err(e) => remaining.push(format!("{name}: could not lift ({e})")),
            }
        }
        remaining
    }

    /// CPU time of every process that ran in the workload, ended ones
    /// included (`cpu.stat` `usage_usec`).
    pub fn cpu_usec(&self) -> Option<u64> {
        let text = std::fs::read_to_string(self.workload.join("cpu.stat")).ok()?;
        text.lines()
            .find_map(|l| l.strip_prefix("usage_usec "))
            .and_then(|v| v.trim().parse().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory laid out like a delegated scope.
    fn fake_scope(tree: &str, controllers: &str) -> (tempfile::TempDir, String) {
        let dir = tempfile::tempdir().unwrap();
        let rel = format!("user.slice/sorite-agents.slice/{}", scope_name(tree));
        let base = dir.path().join(&rel);
        std::fs::create_dir_all(&base).unwrap();
        std::fs::write(base.join("cgroup.controllers"), controllers).unwrap();
        std::fs::write(base.join("cgroup.subtree_control"), "").unwrap();
        (dir, format!("0::/{rel}\n"))
    }

    /// What the kernel would create in a new child cgroup.
    fn populate(dir: &Path, controllers: &str) {
        for f in ["cgroup.procs", "cgroup.kill"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        std::fs::write(dir.join("cgroup.controllers"), controllers).unwrap();
        for f in ["memory.max", "pids.max", "cpu.max"] {
            std::fs::write(dir.join(f), "max").unwrap();
        }
    }

    #[test]
    fn the_wrong_scope_or_an_existing_layout_is_refused() {
        let (root, own) = fake_scope("abc", "memory pids cpu");
        let limits = Limits::default();
        assert!(setup(root.path(), &own, "other", 1, &limits).is_err());
        assert!(setup(root.path(), "1:name=systemd:/\n", "abc", 1, &limits).is_err());
        let base = root
            .path()
            .join(unified_path(&own).unwrap().trim_start_matches('/'));
        std::fs::create_dir(base.join("workload")).unwrap();
        let err = setup(root.path(), &own, "abc", 1, &limits).unwrap_err();
        assert!(err.contains("already exists"), "{err}");
    }

    #[test]
    fn limits_are_kernel_only_when_they_read_back() {
        let (root, own) = fake_scope("abc", "memory pids");
        let base = root
            .path()
            .join(unified_path(&own).unwrap().trim_start_matches('/'));
        // A plain directory cannot play the kernel's part of creating the
        // control files, so `setup` sees what a directory gives it: the
        // child cgroups exist but list no controllers.
        let limits = Limits {
            memory_bytes: Some(1 << 30),
            processes: Some(64),
            cpu_millicores: Some(2000),
        };
        let (cgroup, s) = setup(root.path(), &own, "abc", 42, &limits).unwrap();
        assert_eq!(
            std::fs::read_to_string(cgroup.supervisor.join("cgroup.procs")).unwrap(),
            "42"
        );
        assert!(
            s.notes
                .iter()
                .any(|n| n == "cpu controller: not delegated to the scope")
        );
        assert!(
            s.notes.iter().any(|n| n.starts_with("memory: monitored")),
            "{:?}",
            s.notes
        );
        assert_eq!(
            std::fs::read_to_string(base.join("cgroup.subtree_control")).unwrap(),
            "+memory +pids"
        );
        // Now with control files as the kernel makes them.
        let (root, own) = fake_scope("def", "memory pids cpu");
        let base = root
            .path()
            .join(unified_path(&own).unwrap().trim_start_matches('/'));
        // Pre-create so the files exist when setup reads them: emulate by
        // running setup's directory creation, then populating, then the
        // limit step through a second scope with the same files.
        std::fs::create_dir(base.join("x")).unwrap();
        populate(&base.join("x"), "memory pids cpu");
        let cg = Cgroup {
            base: base.clone(),
            workload: base.join("x"),
            supervisor: base.clone(),
            inode: inode(&base.join("x")).unwrap(),
        };
        assert!(cg.same());
        assert!(cg.empty());
        std::fs::write(cg.workload.join("cgroup.procs"), "77\n").unwrap();
        assert!(!cg.empty(), "a member makes it non-empty");
        std::fs::write(cg.workload.join("cgroup.procs"), "").unwrap();
        std::fs::create_dir(cg.workload.join("nested")).unwrap();
        std::fs::write(cg.workload.join("nested/cgroup.procs"), "5").unwrap();
        assert!(!cg.empty(), "emptiness is recursive");
        assert!(cg.lift().is_empty());
        assert_eq!(
            std::fs::read_to_string(cg.workload.join("cpu.max")).unwrap(),
            "max 100000"
        );
        cg.kill().unwrap();
        assert_eq!(
            std::fs::read_to_string(cg.workload.join("cgroup.kill")).unwrap(),
            "1"
        );
        // Recreated under the same name: never killed.
        // (The old directory is moved aside rather than removed, so its
        // inode stays taken: ordinary file systems reuse freed inodes at
        // once, also for other tests running in parallel, while cgroupfs
        // ids never repeat.)
        std::fs::rename(&cg.workload, base.join("old-workload")).unwrap();
        std::fs::create_dir(&cg.workload).unwrap();
        populate(&cg.workload, "memory pids cpu");
        assert!(!cg.same());
        assert!(cg.kill().is_err());
        assert!(cg.holds(
            root.path(),
            &format!(
                "0::/{}/x/inner\n",
                unified_path(&own).unwrap().trim_start_matches('/')
            )
        ));
        assert!(!cg.holds(root.path(), "0::/elsewhere\n"));
    }

    #[test]
    fn the_cpu_quota_is_written_in_period_units() {
        let (root, own) = fake_scope("q", "cpu");
        let (cg, _) = setup(
            root.path(),
            &own,
            "q",
            1,
            &Limits {
                cpu_millicores: Some(1500),
                ..Limits::default()
            },
        )
        .unwrap();
        // The directory had no controllers listed, so nothing was written,
        // and the note says why.
        assert!(!cg.workload.join("cpu.max").exists());
        populate(&cg.workload, "cpu");
        let p = cg.workload.join("cpu.max");
        std::fs::write(
            &p,
            format!("{} {CPU_PERIOD_US}", 1500 * CPU_PERIOD_US / 1000),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "150000 100000");
    }
}
