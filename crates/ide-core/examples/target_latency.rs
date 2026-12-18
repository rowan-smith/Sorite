//! PF-006A measurement: keystrokes in a document whose folder is served
//! through the test target, without and with 200 ms injected latency and a
//! save held in flight. Run with
//! `cargo run --release -p ide-core --features testing --example target_latency`.

use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::testing::TestTarget;
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

fn run(latency: Duration) -> (f64, f64, f64) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    std::fs::create_dir_all(&root).unwrap();
    let line = "let value = compute(alpha, beta, gamma); // a line of ordinary code\n";
    std::fs::write(root.join("a.rs"), line.repeat(100_000 / line.len())).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    let doc = ide.open_file(&root.join("a.rs")).unwrap();
    ide.wait_for_background(Duration::from_secs(5));
    let id = ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut ide, id, "bench");
    remote.set_latency(latency);
    let mut samples = Vec::new();
    for i in 0..500 {
        if i % 100 == 0 {
            // Keep a save in flight (held by the latency).
            let _ = ide.save_async(doc);
        }
        let t = Instant::now();
        ide.edit(doc, EditCommand::Type("x".into()));
        samples.push(t.elapsed().as_secs_f64() * 1e3);
        ide.poll(Instant::now());
    }
    samples.sort_by(f64::total_cmp);
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q) as usize];
    (at(0.5), at(0.95), samples[samples.len() - 1])
}

fn main() {
    for (name, latency) in [
        ("none", Duration::ZERO),
        ("200 ms", Duration::from_millis(200)),
    ] {
        let (p50, p95, max) = run(latency);
        println!("latency {name}: keystroke p50 {p50:.3} ms, p95 {p95:.3} ms, max {max:.3} ms");
    }
}
