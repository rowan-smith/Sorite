//! PF-007 budget B-6: cost of command dispatch, advisory only.
//!
//! Compares a direct call (`Ide::select_all`) with dispatching the same
//! built-in through the registry (`execute_command`, and
//! `execute_command_in` with enablement), and the id lookup with 10, 1,000
//! and 10,000 extension commands registered. Five rounds, so the spread
//! between rounds shows the noise. Uses only APIs that existed before
//! PF-007, so the same file runs against an older checkout.
//!
//! Run: `cargo run --release -p ide-core --example command_dispatch`

use std::time::Instant;

use ide_core::commands::{CommandRegistry, CommandState, ids};
use ide_core::config::ConfigPaths;
use ide_core::extensions::{ActiveContributions, Contributed};
use ide_core::{Ide, IdeOptions};

const RUNS: usize = 20_000;
const ROUNDS: usize = 5;

fn time(mut f: impl FnMut()) -> (f64, f64) {
    let mut ns = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let start = Instant::now();
        f();
        ns.push(start.elapsed().as_nanos());
    }
    ns.sort_unstable();
    let at = |q: f64| ns[((ns.len() - 1) as f64 * q) as usize] as f64 / 1000.0;
    (at(0.5), at(0.95))
}

fn report(name: &str, mut f: impl FnMut()) {
    let rounds: Vec<(f64, f64)> = (0..ROUNDS).map(|_| time(&mut f)).collect();
    let p50: Vec<f64> = rounds.iter().map(|r| r.0).collect();
    let p95: Vec<f64> = rounds.iter().map(|r| r.1).collect();
    let span = |v: &[f64]| {
        (
            v.iter().copied().fold(f64::INFINITY, f64::min),
            v.iter().copied().fold(0.0, f64::max),
        )
    };
    let (a, b) = span(&p50);
    let (c, d) = span(&p95);
    println!("{name:<44} {a:6.2}-{b:<6.2} {c:6.2}-{d:<6.2}");
}

fn main() {
    let dir = tempfile::tempdir().unwrap();
    let root = ide_core::workspace::canonicalize(dir.path())
        .unwrap()
        .join("work");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.rs"), "fn main() {}\n".repeat(100)).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    ide.open_workspace(&root).unwrap();
    let doc = ide.open_file(&root.join("a.rs")).unwrap();
    println!("measure (min-max over {ROUNDS} rounds)          p50_us        p95_us");
    report("direct: select_all", || ide.select_all(doc));
    report("dispatch: execute_command(select all)", || {
        let _ = ide.execute_command(ids::SELECT_ALL, Some(doc));
    });
    let state = CommandState::default();
    report("dispatch: execute_command_in(select all)", || {
        let _ = ide.execute_command_in(ids::SELECT_ALL, Some(doc), state);
    });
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
        let start = Instant::now();
        let _ = registry.set_extension_commands(&contributions);
        let took = start.elapsed().as_secs_f64() * 1000.0;
        let last = format!("bench.e{}/c{}", (n - 1) % 100, n - 1);
        report(&format!("lookup, {n:>6} extension commands"), || {
            let _ = std::hint::black_box(registry.get(&last));
        });
        println!("register {n:>6} extension commands: {took:.2} ms");
    }
}
