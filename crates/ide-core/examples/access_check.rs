//! PF-005 budget B-7: cost of the access check, advisory only.
//!
//! Measures `Ide::check` for a user command, an agent's content query and
//! a privileged process step, and the command-class lookup a command
//! execution needs, with 10, 1,000 and 10,000 extension commands
//! registered. The check itself reads no registry; the lookup is the
//! command registry's own.
//!
//! Run: `cargo run --release -p ide-core --example access_check`

use std::time::Instant;

use ide_core::access::{
    AccessClass, CallContext, Caller, CancelToken, Deadline, Privilege, Request, Sensitivity,
};
use ide_core::commands::CommandRegistry;
use ide_core::config::ConfigPaths;
use ide_core::extensions::{ActiveContributions, Contributed};
use ide_core::trust::Permission;
use ide_core::{Ide, IdeOptions};

const RUNS: usize = 20_000;

fn percentiles(mut ns: Vec<u128>) -> (f64, f64) {
    ns.sort_unstable();
    let at = |q: f64| ns[((ns.len() - 1) as f64 * q) as usize] as f64 / 1000.0;
    (at(0.5), at(0.95))
}

fn time(mut f: impl FnMut()) -> (f64, f64) {
    let mut ns = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let start = Instant::now();
        f();
        ns.push(start.elapsed().as_nanos());
    }
    percentiles(ns)
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    std::fs::create_dir_all(&root).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let user = ide_core::access::user();
    let agent = CallContext::new(
        Caller::Agent {
            run: 1,
            provider: "p".into(),
            model: "m".into(),
        },
        CancelToken::new(),
        Deadline::NONE,
    );
    println!("measure                                   p50_us  p95_us");
    let (p50, p95) = time(|| {
        let _ = ide.check(&user, Request::new(AccessClass::Command).at(&root));
    });
    println!("check: user command                       {p50:6.2}  {p95:6.2}");
    let (p50, p95) = time(|| {
        let _ = ide.check(
            &agent,
            Request::new(AccessClass::Query(Sensitivity::Content)).at(&root),
        );
    });
    println!("check: agent content query                {p50:6.2}  {p95:6.2}");
    let privileged = Request::new(AccessClass::Privileged(Privilege::Process))
        .at(&root)
        .needs(Permission::WorkspaceExecution);
    let (p50, p95) = time(|| {
        let _ = ide.check(&user, privileged);
    });
    println!("check: user process step (trusted root)   {p50:6.2}  {p95:6.2}");
    for n in [10usize, 1_000, 10_000] {
        let mut registry = CommandRegistry::with_builtins();
        let mut contributions = ActiveContributions::default();
        for i in 0..n {
            let item = serde_json::from_value(serde_json::json!({
                "id": format!("c{i}"),
                "title": format!("Command {i}"),
                "action": {"insert_text": "x"},
            }))
            .unwrap();
            contributions.commands.push(Contributed {
                extension_id: format!("bench.e{}", i % 100),
                item,
            });
        }
        let _ = registry.set_extension_commands(&contributions);
        let last = format!("bench.e{}/c{}", (n - 1) % 100, n - 1);
        let (p50, p95) = time(|| {
            let _ = std::hint::black_box(registry.get(&last));
        });
        println!("command lookup, {n:>6} extension commands {p50:6.2}  {p95:6.2}");
    }
}
