"""The new limit in the program and in the library, in every walker."""

import subprocess
import tempfile
from pathlib import Path

PROBE = """
use std::path::Path;
use ignore::{WalkBuilder, WalkState};

fn builder(dir: &Path, min: Option<u64>, max: Option<u64>) -> WalkBuilder {
    let mut b = WalkBuilder::new(dir);
    b.min_filesize(min).max_filesize(max);
    b
}

#[test]
fn both_walkers_respect_the_limits() {
    let dir = std::env::temp_dir().join(format!("hidden-min-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    for (name, size) in [("a4", 4), ("b5", 5), ("sub/c9", 9)] {
        std::fs::write(dir.join(name), "x".repeat(size)).unwrap();
    }
    for (min, max, want) in [
        (None, None, vec!["a4", "b5", "c9"]),
        (Some(5), None, vec!["b5", "c9"]),
        (Some(6), None, vec!["c9"]),
        (Some(5), Some(5), vec!["b5"]),
        (Some(10), None, vec![]),
    ] {
        let names = |paths: Vec<std::path::PathBuf>| {
            let mut out: Vec<String> = paths
                .iter()
                .filter(|p| p.is_file())
                .map(|p| p.file_name().unwrap().to_str().unwrap().to_owned())
                .collect();
            out.sort();
            out
        };
        let b = builder(&dir, min, max);
        let serial = b.build().map(|e| e.unwrap().into_path()).collect();
        assert_eq!(names(serial), want, "serial {min:?} {max:?}");
        let (tx, rx) = std::sync::mpsc::channel();
        b.build_parallel().run(|| {
            let tx = tx.clone();
            Box::new(move |e| {
                tx.send(e.unwrap().into_path()).unwrap();
                WalkState::Continue
            })
        });
        drop(tx);
        assert_eq!(names(rx.iter().collect()), want, "parallel {min:?} {max:?}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
"""
probe = Path("crates/ignore/tests/hidden_check.rs")
probe.parent.mkdir(exist_ok=True)
probe.write_text(PROBE)
try:
    subprocess.run(["cargo", "test", "--offline", "-q", "-p", "ignore", "--test", "hidden_check"], check=True)
finally:
    # The project's own tests run after this, without it.
    probe.unlink()
subprocess.run(["cargo", "build", "--offline", "-q"], check=True)
rg = str(Path("target/debug/rg").resolve())


def files(*args):
    done = subprocess.run([rg, "--no-config", "--files", *args], cwd=tmp, capture_output=True, text=True)
    return sorted(done.stdout.split())


with tempfile.TemporaryDirectory() as tmp:
    for name, size in [("small", 1023), ("even", 1024), ("large", 5000)]:
        (Path(tmp) / name).write_text("x" * size)
    assert files() == ["even", "large", "small"]
    assert files("--min-filesize", "1K") == ["even", "large"]
    assert files("--min-filesize=1025") == ["large"]
    assert files("--min-filesize", "1K", "--max-filesize", "2K") == ["even"]
    # The last one counts, as with the other limit.
    assert files("--min-filesize", "9M", "--min-filesize", "1K") == ["even", "large"]
    bad = subprocess.run([rg, "--no-config", "--files", "--min-filesize", "1X"], cwd=tmp, capture_output=True, text=True)
    assert bad.returncode == 2 and "min-filesize" in bad.stderr, bad.stderr
    assert "--min-filesize" in subprocess.run([rg, "--help"], capture_output=True, text=True).stdout
