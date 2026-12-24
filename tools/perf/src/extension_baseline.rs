//! Extension management baseline (EM-001, owner amendment 5 of the
//! extension management plan): the core side of start, first use of each
//! bundled language and of version control, the extension list, disabling,
//! enable and disable cycles, workspace switching, idle memory and idle CPU.
//!
//! Run in a fresh process:
//! `cargo run --release -p sorite-perf -- --extension-baseline [--iterations N] [--json]`.
//! The GUI side (window start, whole-app idle memory) is measured by the
//! desktop binary (`sorite --perf-startup`, `--perf-idle-memory`). Numbers are
//! advisory and only comparable on the same machine.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::Ide;
use serde_json::{Value, json};

use super::{measure, memory_json, new_ide, summarize};

/// One small file per bundled language, plus their project files, so that
/// first use activates each language exactly once.
const FILES: &[(&str, &str, &str)] = &[
    (
        "rust",
        "rust/src/main.rs",
        "fn main() {\n    println!(\"hi\");\n}\n",
    ),
    ("python", "python/app.py", "def main():\n    print('hi')\n"),
    (
        "csharp",
        "dotnet/Program.cs",
        "class Program { static void Main() { } }\n",
    ),
    (
        "java",
        "java/src/Main.java",
        "class Main { public static void main(String[] a) { } }\n",
    ),
    (
        "typescript",
        "web/src/index.ts",
        "export const x: number = 1;\n",
    ),
    ("cpp", "cpp/main.cpp", "int main() { return 0; }\n"),
];

const PROJECT_FILES: &[(&str, &str)] = &[
    (
        "rust/Cargo.toml",
        "[package]\nname = \"baseline\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    ),
    (
        "python/pyproject.toml",
        "[project]\nname = \"baseline\"\nversion = \"0.1\"\n",
    ),
    (
        "dotnet/Baseline.csproj",
        "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Exe</OutputType><TargetFramework>net10.0</TargetFramework></PropertyGroup></Project>\n",
    ),
    (
        "web/package.json",
        "{ \"name\": \"baseline\", \"version\": \"0.1.0\" }\n",
    ),
    (
        "cpp/CMakeLists.txt",
        "cmake_minimum_required(VERSION 3.21)\nproject(b CXX)\nadd_executable(b main.cpp)\n",
    ),
];

fn corpus(root: &Path) -> Result<Vec<(&'static str, PathBuf)>, String> {
    for (rel, text) in PROJECT_FILES {
        write(&root.join(rel), text)?;
    }
    let mut out = Vec::new();
    for (language, rel, text) in FILES {
        let path = root.join(rel);
        write(&path, text)?;
        out.push((*language, path));
    }
    // A Git repository, for the first version control action.
    let git = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status();
    if !git.is_ok_and(|s| s.success()) {
        return Err("git init failed (git is needed for the VCS measurement)".into());
    }
    Ok(out)
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    fs::write(path, text).map_err(|e| e.to_string())
}

fn single(name: &str, d: Duration) -> Value {
    let ms = (d.as_secs_f64() * 1e6).round() / 1e3;
    json!({ "name": name, "samples": 1, "min_ms": ms, "median_ms": ms, "p95_ms": ms, "max_ms": ms })
}

/// Seconds of CPU this process used (user + system), Linux only.
fn cpu_seconds() -> Option<f64> {
    let stat = fs::read_to_string("/proc/self/stat").ok()?;
    let after = stat.rsplit_once(')')?.1;
    let fields: Vec<&str> = after.split_whitespace().collect();
    // Fields 14 and 15 of the whole line are 12 and 13 after the name.
    let ticks: f64 = fields.get(11)?.parse::<f64>().ok()? + fields.get(12)?.parse::<f64>().ok()?;
    Some(ticks / 100.0)
}

fn active(ide: &Ide, id: &str) -> bool {
    ide.extensions()
        .records()
        .iter()
        .any(|r| r.id == id && r.is_active())
}

fn pump(ide: &mut Ide, limit: Duration, mut done: impl FnMut(&Ide) -> bool) -> Option<Duration> {
    let started = Instant::now();
    while started.elapsed() < limit {
        ide.poll(Instant::now());
        if done(ide) {
            return Some(started.elapsed());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

/// Timings, memory samples and notes, as `report` prints them.
type Baseline = (Vec<Value>, Vec<Value>, Vec<String>);

pub fn run(iterations: usize) -> Result<Baseline, String> {
    let mut results = Vec::new();
    let mut memory = Vec::new();
    let mut notes = Vec::new();
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let root = dir.path().join("corpus");
    let other = dir.path().join("other");
    fs::create_dir_all(&other).map_err(|e| e.to_string())?;
    write(&other.join("notes.md"), "# other\n")?;
    let files = corpus(&root)?;
    memory.push(memory_json("process before any session"));

    // Session start: a new session that opens the corpus (warm caches).
    let mut samples = measure(iterations, || {
        let config = tempfile::tempdir().expect("config");
        let mut ide = new_ide(config.path(), None);
        ide.open_workspace(&root).expect("open workspace");
    });
    results.push(summarize("session_new_plus_open_corpus", &mut samples));

    // First use of each bundled language in a fresh session: opening its
    // first file, then until its extension is active.
    for (language, path) in &files {
        let mut opens = Vec::new();
        let mut activations = Vec::new();
        for _ in 0..iterations.min(10) {
            let config = tempfile::tempdir().map_err(|e| e.to_string())?;
            let mut ide = new_ide(config.path(), None);
            ide.open_workspace(&root).map_err(|e| e.to_string())?;
            let started = Instant::now();
            ide.open_file(path).map_err(|e| format!("{e:?}"))?;
            opens.push(started.elapsed());
            let owner = ide
                .extensions()
                .records()
                .iter()
                .find(|r| {
                    r.manifest
                        .as_ref()
                        .is_some_and(|m| m.contributes.languages.iter().any(|l| l.id == *language))
                })
                .map(|r| r.id.clone());
            if let Some(owner) = owner
                && let Some(more) =
                    pump(&mut ide, Duration::from_secs(5), |ide| active(ide, &owner))
            {
                activations.push(started.elapsed().max(more));
            }
        }
        results.push(summarize(&format!("first_open_{language}"), &mut opens));
        if activations.is_empty() {
            notes.push(format!(
                "{language}: its extension did not report active within 5 s"
            ));
        } else {
            results.push(summarize(
                &format!("first_open_to_active_{language}"),
                &mut activations,
            ));
        }
    }

    // First version control action: activation until the repository is known.
    {
        let config = tempfile::tempdir().map_err(|e| e.to_string())?;
        let mut ide = new_ide(config.path(), None);
        ide.open_workspace(&root).map_err(|e| e.to_string())?;
        let started = Instant::now();
        ide.vcs_activate();
        match pump(&mut ide, Duration::from_secs(10), |ide| {
            !ide.vcs_repositories().is_empty()
        }) {
            Some(_) => results.push(single("first_vcs_repositories", started.elapsed())),
            None => notes.push("version control found no repository within 10 s".into()),
        }
    }

    // A long-lived session with every language's file open.
    let config = tempfile::tempdir().map_err(|e| e.to_string())?;
    let mut ide = new_ide(config.path(), None);
    ide.open_workspace(&root).map_err(|e| e.to_string())?;
    for (_, path) in &files {
        ide.open_file(path).map_err(|e| format!("{e:?}"))?;
    }
    pump(&mut ide, Duration::from_secs(2), |_| false);
    memory.push(memory_json(
        "session with the corpus and one file per language open",
    ));

    // Idle CPU over 10 s, polling like a frontend's idle loop (every 100 ms).
    if let Some(before) = cpu_seconds() {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(100));
        }
        if let Some(after) = cpu_seconds() {
            notes.push(format!(
                "idle CPU over 10 s with a 100 ms poll loop: {:.2} s (clock-tick resolution 0.01 s)",
                after - before
            ));
        }
    } else {
        notes.push("idle CPU: /proc/self/stat is Linux only".into());
    }

    // The data behind today's Extensions dialog: the registry's records.
    let mut samples = measure(iterations * 50, || {
        std::hint::black_box(ide.extensions().records().len());
    });
    results.push(summarize("extension_records", &mut samples));
    // The Extensions view's data (EM-004) and a filter (EM-003).
    let mut samples = measure(iterations * 10, || {
        std::hint::black_box(ide.extensions_view("").rows.len());
    });
    results.push(summarize("extensions_view_open", &mut samples));
    let mut samples = measure(iterations * 10, || {
        std::hint::black_box(
            ide.extensions_view("@category:languages @enabled rust")
                .rows
                .len(),
        );
    });
    results.push(summarize("extensions_view_filter", &mut samples));

    // Disabling and enabling a language extension (current path).
    let mut off = Vec::new();
    let mut on = Vec::new();
    for _ in 0..iterations {
        let started = Instant::now();
        ide.set_extension_enabled("sorite.python", false)?;
        off.push(started.elapsed());
        let started = Instant::now();
        ide.set_extension_enabled("sorite.python", true)?;
        on.push(started.elapsed());
    }
    results.push(summarize("disable_sorite_python", &mut off));
    results.push(summarize("enable_sorite_python", &mut on));
    // Git is a bundled extension since EM-009: its disable and enable.
    let (mut off, mut on) = (Vec::new(), Vec::new());
    for _ in 0..iterations {
        let started = Instant::now();
        ide.set_extension_enabled("sorite.git", false)?;
        off.push(started.elapsed());
        let started = Instant::now();
        ide.set_extension_enabled("sorite.git", true)?;
        on.push(started.elapsed());
    }
    results.push(summarize("disable_sorite_git", &mut off));
    results.push(summarize("enable_sorite_git", &mut on));

    // 100 enable and disable cycles, with memory before and after.
    memory.push(memory_json("before 100 enable and disable cycles"));
    let started = Instant::now();
    for _ in 0..100 {
        ide.set_extension_enabled("sorite.python", false)?;
        ide.set_extension_enabled("sorite.python", true)?;
        ide.poll(Instant::now());
    }
    results.push(single(
        "cycles_100_enable_disable_sorite_python",
        started.elapsed(),
    ));
    pump(&mut ide, Duration::from_secs(1), |_| false);
    memory.push(memory_json("after 100 enable and disable cycles"));

    // Workspace switching between the corpus and a small folder.
    let mut away = Vec::new();
    let mut back = Vec::new();
    for _ in 0..iterations {
        let started = Instant::now();
        ide.open_workspace(&other).map_err(|e| e.to_string())?;
        away.push(started.elapsed());
        let started = Instant::now();
        ide.open_workspace(&root).map_err(|e| e.to_string())?;
        back.push(started.elapsed());
    }
    results.push(summarize("switch_to_small_folder", &mut away));
    results.push(summarize("switch_back_to_corpus", &mut back));
    pump(&mut ide, Duration::from_secs(1), |_| false);
    memory.push(memory_json("after workspace switching"));
    drop(ide);
    Ok((results, memory, notes))
}
