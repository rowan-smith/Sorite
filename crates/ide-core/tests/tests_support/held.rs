//! What this process holds: from `/proc` on Linux, and as the system's own
//! programs say it on macOS and Windows. The program that is asked counts
//! as one child each time.

#[cfg(target_os = "linux")]
use std::fs;

#[derive(Debug, Clone, Copy, Default)]
#[allow(dead_code)] // `returns_to_rest.rs` counts and leaves memory out.
pub struct Held {
    pub pss_kib: u64,
    /// Private memory outside files: what a leak would add to.
    pub anon_kib: u64,
    /// Open files; on Windows every handle.
    pub files: usize,
    pub threads: usize,
    pub children: usize,
}

impl Held {
    /// What this counts more than `rest`, in words. Memory is not counted:
    /// the allocator keeps some, and how much differs from run to run.
    #[allow(dead_code)] // `soak.rs` compares medians instead.
    pub fn beyond(self, rest: Self) -> Option<String> {
        let more: Vec<String> = [
            ("open files", self.files, rest.files),
            ("threads", self.threads, rest.threads),
            ("programs", self.children, rest.children),
        ]
        .into_iter()
        .filter(|(_, now, then)| now > then)
        .map(|(what, now, then)| format!("{} {what}", now - then))
        .collect();
        (!more.is_empty()).then(|| more.join(", "))
    }
}

/// What a program of the system prints.
#[cfg(not(target_os = "linux"))]
fn said(program: &str, args: &[&str]) -> String {
    let out = std::process::Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|e| panic!("{program}: {e}"));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Memory is the resident size here, and what is private is not told.
#[cfg(target_os = "macos")]
pub fn held() -> Held {
    let me = std::process::id().to_string();
    let of_me = said("ps", &["-o", "rss=", "-p", &me]);
    let parents = said("ps", &["-axo", "ppid="]);
    Held {
        pss_kib: of_me.trim().parse().unwrap(),
        anon_kib: 0,
        // The first line of both is the heading.
        files: said("lsof", &["-n", "-P", "-p", &me]).lines().count() - 1,
        threads: said("ps", &["-M", "-p", &me]).lines().count() - 1,
        children: parents.lines().filter(|l| l.trim() == me).count(),
    }
}

/// The working set, and the memory only this process has.
#[cfg(windows)]
pub fn held() -> Held {
    let me = std::process::id();
    let ask = format!(
        "$p = Get-Process -Id {me}; \
         $c = @(Get-CimInstance Win32_Process -Filter 'ParentProcessId={me}').Count; \
         \"$($p.WorkingSet64) $($p.PrivateMemorySize64) $($p.HandleCount) $($p.Threads.Count) $c\""
    );
    let text = said(
        "powershell",
        &["-NoProfile", "-NonInteractive", "-Command", &ask],
    );
    let n: Vec<u64> = text
        .split_whitespace()
        .map(|n| n.parse().unwrap_or_else(|_| panic!("{text}")))
        .collect();
    let count = |n: u64| usize::try_from(n).unwrap();
    Held {
        pss_kib: n[0] / 1024,
        anon_kib: n[1] / 1024,
        files: count(n[2]),
        threads: count(n[3]),
        children: count(n[4]),
    }
}

#[cfg(target_os = "linux")]
pub fn held() -> Held {
    let rollup = fs::read_to_string("/proc/self/smaps_rollup").unwrap();
    let kib = |key: &str| {
        rollup
            .lines()
            .find_map(|l| l.strip_prefix(key)?.split_whitespace().next()?.parse().ok())
            .unwrap_or_default()
    };
    let me = std::process::id().to_string();
    let children = fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .filter_map(|e| fs::read_to_string(e.path().join("stat")).ok())
        .filter(|stat| {
            stat.rsplit_once(") ")
                .and_then(|(_, rest)| rest.split(' ').nth(1))
                == Some(me.as_str())
        })
        .count();
    Held {
        pss_kib: kib("Pss:"),
        anon_kib: kib("Pss_Anon:"),
        files: fs::read_dir("/proc/self/fd").unwrap().count(),
        threads: fs::read_dir("/proc/self/task").unwrap().count(),
        children,
    }
}
