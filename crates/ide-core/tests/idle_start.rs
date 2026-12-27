//! P4H-004: a start without a folder does nothing that was not asked for.
//! It opens no store, starts no program and no analysis, indexing or
//! version control worker, whether or not the session was prepared ahead.
//! It counts and measures no time, so it may fail a build. One test in its
//! own binary: the process is looked at as a whole. Linux only: the
//! figures come from `/proc`.
#![cfg(target_os = "linux")]

use std::collections::BTreeSet;
use std::path::Path;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::prepare::Prepared;
use ide_core::{Ide, IdeOptions};

/// The threads every session has, asleep until a file is read, listed,
/// parsed or saved.
const WAITING: [&str; 4] = ["file-work", "scan-", "structured", "syntax"];

fn threads() -> BTreeSet<String> {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("comm")).ok())
        .map(|name| name.trim().to_owned())
        .collect()
}

/// Page faults of every child that ended and was waited for: any program
/// that ran, however briefly, left some.
fn ended_children() -> u64 {
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap();
    let after_name = stat.rsplit_once(')').unwrap().1;
    // `cminflt` is the 11th field; the state after the name is the third.
    after_name
        .split_whitespace()
        .nth(8)
        .unwrap()
        .parse()
        .unwrap()
}

fn running_children() -> String {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("children")).ok())
        .collect()
}

fn files_below(folder: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        match entry.path() {
            path if path.is_dir() => files_below(&path, out),
            path => out.push(path.file_name().unwrap().to_string_lossy().into_owned()),
        }
    }
}

fn idle(ide: &mut Ide) {
    for _ in 0..60 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_start_without_a_folder_opens_no_store_and_starts_no_program() {
    let dir = tempfile::tempdir().unwrap();
    let before = threads();
    for prepared in [false, true] {
        let config = dir.path().join(format!("config-{prepared}"));
        let mut options = IdeOptions::new(ConfigPaths::at(&config));
        if prepared {
            options.prepared = Prepared::start();
            assert!(options.prepared.is_some());
        }
        let mut ide = Ide::new(options);
        idle(&mut ide);

        let mut files = Vec::new();
        files_below(&config, &mut files);
        let stores: Vec<&String> = (files.iter())
            .filter(|f| {
                [".sqlite", ".db", ".redb", "-wal"]
                    .iter()
                    .any(|e| f.ends_with(e))
            })
            .collect();
        assert!(stores.is_empty(), "{stores:?}");
        // Nothing but the test itself and the pools that wait for work.
        let more: Vec<String> = threads()
            .difference(&before)
            .filter(|t| !WAITING.iter().any(|name| t.starts_with(name)))
            .cloned()
            .collect();
        assert!(more.is_empty(), "{more:?}");
        assert_eq!(running_children(), "");
        assert_eq!(ended_children(), 0, "a program ran and ended");
    }

    // The checks see what they look for: a folder starts such workers, and
    // a program that ran is counted.
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path().join("config"))));
    let root = dir.path().join("work");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("a.rs"), "fn a() {}\n").unwrap();
    ide.open_workspace(&root).unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !threads().iter().any(|t| t.starts_with("index")) {
        assert!(Instant::now() < deadline, "{:?}", threads());
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
    std::process::Command::new("true").status().unwrap();
    assert!(ended_children() > 0);
}
