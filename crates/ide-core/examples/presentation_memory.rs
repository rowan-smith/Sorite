//! PF-010 budgets B-3 and B-4: what hidden contributions cost, advisory
//! only.
//!
//! Counts heap bytes held by the core after registering 0, 10 and 100
//! synthetic declarative views (two extensions, each under its limit),
//! with no frontend asking for their data, and checks that no capability
//! call was made. The registry's heap is counted from its capacities
//! (`PresentationRegistry::heap_bytes`, an estimate without allocator
//! overhead); the process's resident size is shown beside it on Linux, at
//! page granularity, so small deltas there are noise.
//!
//! Run: `cargo run --release -p ide-core --example presentation_memory`

use std::time::{Duration, Instant};

use ide_contracts::{ExtensionId, Origin};
use ide_core::config::ConfigPaths;
use ide_core::presentation::{Dock, Presentation, ViewContent, ViewDescriptor, ViewModelKind};
use ide_core::{Ide, IdeOptions};

/// Resident set size in KiB (Linux; `None` elsewhere).
fn rss_kib() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn view(i: usize) -> Presentation {
    let ext = if i < 50 { "acme.one" } else { "acme.two" };
    Presentation::View(ViewDescriptor {
        id: format!("{ext}/view-{i}"),
        title: format!("Synthetic view {i}"),
        icon: Some("list-tree".into()),
        default_dock: Dock::Left,
        when: Vec::new(),
        content: ViewContent::Declarative {
            model: ViewModelKind::Tree,
            source: "sorite.vcs_status".into(),
        },
        refresh_on: vec!["vcs".into()],
        badge: None,
        origin: Origin::Extension {
            id: ExtensionId::parse(ext).unwrap(),
        },
    })
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    std::fs::create_dir_all(base.join("work")).unwrap();
    println!(
        "contributions  registry bytes  delta  per contribution  RSS delta KiB  capability calls"
    );
    for count in [0usize, 10, 100] {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
        ide.open_workspace(&base.join("work")).unwrap();
        // Let start-up work settle before measuring.
        for _ in 0..20 {
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(5));
        }
        let calls = |ide: &Ide| {
            ide.capability_registry()
                .caller_counters()
                .iter()
                .map(|(_, c)| c.calls)
                .sum::<u64>()
        };
        let calls_before = calls(&ide);
        let before = ide.presentation().heap_bytes();
        let rss_before = rss_kib();
        for i in 0..count {
            ide.register_presentation(view(i)).unwrap();
        }
        for _ in 0..20 {
            ide.poll(Instant::now());
            ide.wait_for_background(Duration::from_millis(5));
        }
        let after = ide.presentation().heap_bytes();
        let delta = after - before;
        let per = delta.checked_div(count).unwrap_or(0);
        let rss = match (rss_before, rss_kib()) {
            (Some(a), Some(b)) => (b as i64 - a as i64).to_string(),
            _ => "n/a".into(),
        };
        println!(
            "{count:>13}  {after:>14}  {delta:>5}  {per:>16}  {rss:>13}  {:>16}",
            calls(&ide) - calls_before
        );
    }
}
