//! NF-008 measurement: keystrokes through the editor view, the core
//! adapter and a repaint, in a document whose folder is served by the
//! synthetic target (PF-006A): local, with 2 s injected latency and a save
//! held in flight, and disconnected. Advisory; run with
//! `cargo run --release -p ide-workbench --example boundary_latency`.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::testing::TestTarget;
use ide_core::{Ide, IdeOptions};
use ide_editor_view::{Action, Colors, Scene, Shared, Style, View};
use ide_workbench::doc::{self, CoreSource, DecoCache};

#[derive(Clone, Copy)]
enum Mode {
    Local,
    Slow,
    Disconnected,
}

fn run(mode: Mode) -> (f64, f64, f64) {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    std::fs::create_dir_all(&root).unwrap();
    let line = "let value = compute(alpha, beta, gamma); // a line of ordinary code\n";
    std::fs::write(root.join("a.rs"), line.repeat(100_000 / line.len())).unwrap();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    let id = ide.open_file(&root.join("a.rs")).unwrap();
    ide.wait_for_background(Duration::from_secs(5));
    let rid = ide.workspace().unwrap().id();
    let remote = TestTarget::attach(&mut ide, rid, "bench");
    match mode {
        Mode::Local => {}
        Mode::Slow => remote.set_latency(Duration::from_secs(2)),
        Mode::Disconnected => remote.disconnect(&mut ide),
    }
    let mut shared = Shared::new(Style::new(14.0), Colors::default());
    let cache = RefCell::new(DecoCache::default());
    let mut view = View::new();
    let mut scene = Scene::default();
    let mut samples = Vec::new();
    for i in 0..500 {
        if i % 100 == 0 {
            let _ = ide.save_async(id);
        }
        let t = Instant::now();
        let src = CoreSource {
            ide: &ide,
            id,
            cache: &cache,
        };
        if let Some(intent) = view.act(&mut shared, &src, Action::Text("x".into())) {
            doc::apply_shared(&mut ide, id, &mut view, intent, &mut []);
        }
        let src = CoreSource {
            ide: &ide,
            id,
            cache: &cache,
        };
        view.paint(&mut shared, &src, &mut scene);
        samples.push(t.elapsed().as_secs_f64() * 1e3);
        ide.poll(Instant::now());
    }
    samples.sort_by(f64::total_cmp);
    let at = |q: f64| samples[((samples.len() - 1) as f64 * q) as usize];
    (at(0.5), at(0.95), samples[samples.len() - 1])
}

fn main() {
    for (name, mode) in [
        ("local target", Mode::Local),
        ("2 s latency, save in flight", Mode::Slow),
        ("disconnected", Mode::Disconnected),
    ] {
        let (p50, p95, max) = run(mode);
        println!("{name}: keystroke + paint p50 {p50:.3} ms, p95 {p95:.3} ms, max {max:.3} ms");
    }
}
