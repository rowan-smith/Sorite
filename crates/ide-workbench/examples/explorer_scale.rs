//! NF-012 measurement: the Explorer model over a very large tree. Builds
//! `DIRS` folders of `FILES` empty files (default 200 x 5000 = one
//! million entries; the core lists at most 5000 entries a folder),
//! expands every folder and times what a frame and a change cost:
//! flattening all rows, drawing the rows of one screen, finding the
//! focused row and moving focus. Advisory; run with
//! `cargo run --release -p ide-workbench --example explorer_scale [dirs] [files]`.

use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};
use ide_workbench::model::explorer::{Explorer, Key, Nav, View};

fn rss_mib() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
        })
        .map_or(f64::NAN, |kib| kib / 1024.0)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn percentile(samples: &mut [f64], p: f64) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[((samples.len() - 1) as f64 * p).round() as usize]
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dirs: usize = args.next().map_or(200, |a| a.parse().unwrap());
    let files: usize = args.next().map_or(5000, |a| a.parse().unwrap());

    // EXPLORER_SCALE_DIR keeps the files between runs (creating a million
    // takes minutes); the default is a temporary folder.
    let dir = tempfile::tempdir().unwrap();
    let base = match std::env::var_os("EXPLORER_SCALE_DIR") {
        Some(d) => {
            std::fs::create_dir_all(&d).unwrap();
            ide_core::workspace::canonicalize(std::path::Path::new(&d)).unwrap()
        }
        None => ide_core::workspace::canonicalize(dir.path()).unwrap(),
    };
    let root = base.join("ws");
    let _ = std::fs::remove_dir_all(base.join("config"));
    let t = Instant::now();
    for d in (0..dirs).filter(|d| !root.join(format!("d{d:04}")).is_dir()) {
        let folder = root.join(format!("d{d:04}"));
        std::fs::create_dir_all(&folder).unwrap();
        for f in 0..files {
            std::fs::File::create(folder.join(format!("f{f:05}.txt"))).unwrap();
        }
    }
    eprintln!(
        "created {} entries in {:.1} s",
        dirs * (files + 1),
        t.elapsed().as_secs_f64()
    );

    let rss_start = rss_mib();
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();
    let rid = ide.workspace().unwrap().id();
    let mut explorer = Explorer::new(View::Files);
    for d in 0..dirs {
        explorer.toggle(&Key::new(rid, format!("d{d:04}")), Some(true));
    }

    // List every folder: the core reads them in the background.
    let t = Instant::now();
    loop {
        let load = explorer.refresh(&ide);
        for (r, node) in &load {
            let _ = ide.expand_root_directory(*r, *node);
        }
        ide.poll(Instant::now());
        let pending = ide
            .roots()
            .iter()
            .any(|r| r.tree.node(r.tree.root()).loading)
            || explorer.len() < dirs * (files + 1);
        if !pending && load.is_empty() {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(600),
            "listing timed out at {} rows",
            explorer.len()
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    let listed = t.elapsed();
    let rows = explorer.len();
    let rss_listed = rss_mib();

    // A change anywhere flattens every shown row again.
    let mut flatten = Vec::new();
    for i in 0..10 {
        let key = Key::new(rid, format!("d{:04}", i % dirs));
        explorer.toggle(&key, Some(false));
        explorer.refresh(&ide);
        explorer.toggle(&key, Some(true));
        let t = Instant::now();
        explorer.refresh(&ide);
        flatten.push(ms(t.elapsed()));
    }

    // One screen of rows (50) at the middle, as a frame draws them.
    let mut screen = Vec::new();
    for i in 0..200 {
        let first = rows / 2 + i * 50;
        let t = Instant::now();
        for r in first..first + 50 {
            std::hint::black_box(explorer.row(&ide, r, None));
        }
        screen.push(ms(t.elapsed()));
    }

    // Focus near the end, then keys: the focused row is found by its hint.
    let last = explorer.key_of(&ide, rows - 1).unwrap();
    let t = Instant::now();
    explorer.set_focus(&ide, last.clone());
    let set_focus_far = ms(t.elapsed());
    let mut keys = Vec::new();
    for _ in 0..200 {
        let t = Instant::now();
        explorer.nav(&ide, Nav::Up);
        keys.push(ms(t.elapsed()));
    }
    let t = Instant::now();
    explorer.focus_row(&ide, rows / 2);
    let focus_row = ms(t.elapsed());
    // A miss: the hint is stale (rows changed above the focus).
    let t = Instant::now();
    let found = explorer.index_of(&ide, &last);
    let index_miss = ms(t.elapsed());
    assert_eq!(found, Some(rows - 1));

    // UI-007: the focused view of the same folder (no project provider
    // describes it: the note, then the same files), and Follow Active
    // File to the last file, which opens one folder only.
    explorer.set_view(View::Project);
    let mut project_flatten = Vec::new();
    for _ in 0..5 {
        explorer.toggle(&Key::new(rid, "d0000"), Some(false));
        explorer.refresh(&ide);
        explorer.toggle(&Key::new(rid, "d0000"), Some(true));
        let t = Instant::now();
        explorer.refresh(&ide);
        project_flatten.push(ms(t.elapsed()));
    }
    let project_rows = explorer.len();
    explorer.set_view(View::Files);
    explorer.collapse_all();
    explorer.refresh(&ide);
    let deep = root
        .join(format!("d{:04}", dirs - 1))
        .join(format!("f{:05}.txt", files - 1));
    let doc = ide.open_file(&deep).unwrap();
    let t = Instant::now();
    explorer.follow_active(&ide, Some(doc));
    explorer.refresh(&ide);
    let follow = ms(t.elapsed());
    let follow_rows = explorer.len();
    assert_eq!(follow_rows, dirs + files, "only the file's folder opens");

    println!("explorer_scale: {dirs} folders x {files} files");
    println!("  rows shown           {rows}");
    println!("  listing (core)       {:.0} ms", ms(listed));
    println!(
        "  flatten all rows     p50 {:.1} ms  max {:.1} ms",
        percentile(&mut flatten.clone(), 0.5),
        percentile(&mut flatten, 1.0)
    );
    println!(
        "  one screen (50 rows) p50 {:.3} ms  p95 {:.3} ms",
        percentile(&mut screen.clone(), 0.5),
        percentile(&mut screen, 0.95)
    );
    println!(
        "  key Up               p50 {:.3} ms  p95 {:.3} ms",
        percentile(&mut keys.clone(), 0.5),
        percentile(&mut keys, 0.95)
    );
    println!("  set focus far        {set_focus_far:.1} ms");
    println!("  focus a clicked row  {focus_row:.3} ms");
    println!("  find row, hint miss  {index_miss:.1} ms");
    println!(
        "  project view flatten p50 {:.1} ms  max {:.1} ms ({project_rows} rows)",
        percentile(&mut project_flatten.clone(), 0.5),
        percentile(&mut project_flatten, 1.0)
    );
    println!("  follow to last file  {follow:.1} ms ({follow_rows} rows after)");
    println!(
        "  RSS                  {rss_start:.0} MiB start, {rss_listed:.0} MiB listed ({:.0} B a row)",
        (rss_listed - rss_start) * 1024.0 * 1024.0 / rows as f64
    );
}
