//! Measurement driver for background process launches (Windows console
//! window defect, see `docs/docs/architecture/process-supervision.md`). Opens a
//! Git workspace with Python, JavaScript and Rust projects on the real
//! machine and drives it through phases; run it under
//! `strace -f -e trace=execve` (or a process monitor) to count launches.
//! Each phase starts by running `true phase-<name>` as a marker.
//!
//! `cargo run -p ide-core --example process_counts`

use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::{Ide, IdeOptions};

fn marker(name: &str) {
    let _ = Command::new("true").arg(format!("phase-{name}")).status();
}

fn run(ide: &mut Ide, how_long: Duration, mut each: impl FnMut(&mut Ide, u32)) {
    let end = Instant::now() + how_long;
    let mut i = 0;
    while Instant::now() < end {
        each(ide, i);
        i += 1;
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(5));
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let ok = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .output()
        .is_ok_and(|o| o.status.success());
    assert!(ok, "git {args:?}");
}

fn main() {
    let dir = std::env::temp_dir().join(format!("sorite-process-counts-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let ws = dir.join("ws");
    fs::create_dir_all(ws.join("src")).unwrap();
    fs::write(
        ws.join("pyproject.toml"),
        "[project]\nname = \"a\"\nversion = \"1\"\n",
    )
    .unwrap();
    fs::write(
        ws.join("package.json"),
        "{\"name\": \"a\", \"version\": \"1.0.0\"}\n",
    )
    .unwrap();
    fs::write(
        ws.join("Cargo.toml"),
        "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::write(ws.join("src/main.rs"), "fn main() {}\n").unwrap();
    git(&ws, &["init", "-q"]);
    git(&ws, &["add", "."]);
    git(&ws, &["commit", "-q", "-m", "init"]);

    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.join("config"))));
    ide.open_workspace(&ws).unwrap();

    marker("open");
    ide.vcs_activate();
    let _ = ide.request_projects();
    run(&mut ide, Duration::from_secs(6), |_, _| {});

    // A window flashing every 100 ms for 3 s: focus lost and regained.
    marker("focus");
    run(&mut ide, Duration::from_secs(3), |ide, i| {
        if i % 5 == 0 {
            ide.check_external_changes_async();
        }
    });
    run(&mut ide, Duration::from_secs(2), |_, _| {});

    // The Windows feedback loop: every status read showed console windows
    // that took focus, and focus came back to the IDE. Modelled as a focus
    // event whenever version control reports a change, for 10 s.
    marker("feedback");
    ide.check_external_changes_async();
    let mut seen = ide.vcs_version();
    run(&mut ide, Duration::from_secs(10), |ide, _| {
        if ide.vcs_version() != seen {
            seen = ide.vcs_version();
            ide.check_external_changes_async();
        }
    });
    run(&mut ide, Duration::from_secs(2), |_, _| {});

    // A build writing a file every 50 ms for 3 s.
    marker("edits");
    run(&mut ide, Duration::from_secs(3), |_, i| {
        if i % 2 == 0 {
            fs::write(ws.join(format!("src/gen{}.rs", i % 10)), i.to_string()).unwrap();
        }
    });
    run(&mut ide, Duration::from_secs(2), |_, _| {});

    // Internal rediscovery triggers (version files, new ecosystems).
    marker("rediscover");
    for _ in 0..3 {
        ide.toolchains_rediscover();
        run(&mut ide, Duration::from_secs(2), |_, _| {});
    }
    marker("end");
    let _ = fs::remove_dir_all(&dir);
}
