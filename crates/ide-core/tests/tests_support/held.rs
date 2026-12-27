//! What this process holds, from `/proc` (Linux).

use std::fs;

#[derive(Debug, Clone, Copy, Default)]
#[allow(dead_code)] // `returns_to_rest.rs` counts and leaves memory out.
pub struct Held {
    pub pss_kib: u64,
    /// Private memory outside files: what a leak would add to.
    pub anon_kib: u64,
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
