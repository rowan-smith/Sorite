//! P4-004: the indexing coordinator end to end. A trivial test indexer
//! (line counts) runs through the real coordinator, store and watcher:
//! initial indexing, incremental updates for create, modify, delete and
//! rename, rename storms, resumable checkpoints after a kill, a folder
//! removed mid-run, visible limits, Power Save Mode, typing, unsaved
//! buffers laid over the index, and a bounded stress run with files
//! changing while the coordinator works.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::indexing::{
    IndexLimits, Indexer, IndexerSpec, IndexingStatus, LimitHit, Mode, Phase, Priority, Reason,
};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};
use ide_index_store::FamilySpec;

const LINES: FamilySpec = FamilySpec {
    name: "test.lines",
    schema: 1,
};

/// Counts lines of `.txt` files. Records every file it is asked to
/// index; can be slowed down per file.
#[derive(Debug, Default)]
struct LineCounter {
    calls: Mutex<Vec<String>>,
    delay: Mutex<Duration>,
    /// While set, every call waits.
    hold: AtomicBool,
    spec: Option<IndexerSpec>,
}

impl LineCounter {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            spec: Some(IndexerSpec {
                id: "test.lines",
                family: LINES,
                extensions: &["txt"],
                manifests: &["lines.toml"],
                max_file_bytes: 64 * 1024,
                postings: None,
            }),
            ..Self::default()
        })
    }

    fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn count(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

impl Indexer for LineCounter {
    fn spec(&self) -> &IndexerSpec {
        self.spec.as_ref().unwrap()
    }

    fn index(
        &self,
        rel: &str,
        bytes: &[u8],
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> Result<(), String> {
        self.calls.lock().unwrap().push(rel.to_owned());
        while self.hold.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(1));
        }
        let delay = *self.delay.lock().unwrap();
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let lines = bytes.iter().filter(|b| **b == b'\n').count();
        out.push((b"lines".to_vec(), lines.to_string().into_bytes()));
        Ok(())
    }
}

struct Fixture {
    dir: tempfile::TempDir,
    root: PathBuf,
    indexer: Arc<LineCounter>,
    ide: Ide,
}

fn ide_with(base: &Path, indexer: &Arc<LineCounter>) -> Ide {
    // Only this indexer reads text files here.
    let config = base.join("config");
    write(&config, "settings.toml", "[search]\ntext_index = false\n");
    let mut options = IdeOptions::new(ConfigPaths::at(config));
    options.indexers = vec![Arc::clone(indexer) as Arc<dyn Indexer>];
    Ide::new(options)
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn lines(n: usize) -> String {
    "x\n".repeat(n)
}

/// A workspace of `files` text files spread over folders, plus a file
/// the indexer does not read.
fn fixture(files: usize) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    for i in 0..files {
        write(&root, &format!("d{}/f{i}.txt", i % 7), &lines(i % 5 + 1));
    }
    write(&root, "notes.md", "not indexed\n");
    let indexer = LineCounter::new();
    let ide = ide_with(&base, &indexer);
    Fixture {
        dir,
        root,
        indexer,
        ide,
    }
}

fn status(ide: &Ide) -> Option<IndexingStatus> {
    ide.indexing_status().cloned()
}

fn until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(ide) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}",
            status(ide)
        );
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn idle(ide: &Ide) -> bool {
    ide.indexing_idle()
}

fn lines_of(ide: &Ide, path: &Path) -> Option<String> {
    let entries = ide
        .index_reader()?
        .file_entries("test.lines", path)
        .unwrap();
    entries
        .into_iter()
        .find(|(k, _)| k == b"lines")
        .map(|(_, v)| String::from_utf8(v).unwrap())
}

/// Everything the index holds, by file: what the indexer recorded.
fn indexed_files(f: &Fixture) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for entry in walk(&f.root) {
        let rel = entry
            .strip_prefix(&f.root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if let Some(n) = lines_of(&f.ide, &entry) {
            out.insert(rel, n);
        }
    }
    out
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

/// What the index should hold: every `.txt` file and its line count.
fn expected(root: &Path) -> BTreeMap<String, String> {
    walk(root)
        .into_iter()
        .filter(|p| p.extension().is_some_and(|e| e == "txt"))
        .map(|p| {
            let n = fs::read(&p)
                .unwrap()
                .iter()
                .filter(|b| **b == b'\n')
                .count();
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (rel, n.to_string())
        })
        .collect()
}

#[test]
fn nothing_runs_without_an_indexer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    write(&root, "a.txt", "1\n");
    // The symbol index is a standard indexer, on by default (P4-006): turn
    // it off so the session has none. Whether the store opened within the
    // polls below was a race before this setting (macOS lost it).
    let config = dir.path().join("config");
    write(
        &config,
        "settings.toml",
        "[search]\ntext_index = false\nsymbol_index = false\ndefaults = 2\n",
    );
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(config)));
    ide.open_workspace(&root).unwrap();
    for _ in 0..20 {
        ide.poll(Instant::now());
    }
    assert!(ide.indexing_status().is_none());
    assert!(ide.index_reader().is_none());
    assert!(!ide.index_store_status().exists, "no store is created");
}

#[test]
fn a_workspace_is_indexed_and_follows_creates_changes_deletes_and_renames() {
    let mut f = fixture(40);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "initial indexing", idle);
    assert_eq!(indexed_files(&f), expected(&f.root));
    let s = status(&f.ide).unwrap();
    assert_eq!(s.indexed, 40);
    assert!(!s.incomplete(), "{s:?}");
    // Each file once.
    assert_eq!(f.indexer.count(), 40);

    // Create, modify, delete and rename, then ask for the folders.
    write(&f.root, "d1/new.txt", &lines(9));
    write(&f.root, "d2/f2.txt", &lines(12));
    fs::remove_file(f.root.join("d3/f3.txt")).unwrap();
    fs::rename(f.root.join("d4/f4.txt"), f.root.join("d4/renamed.txt")).unwrap();
    fs::remove_dir_all(f.root.join("d5")).unwrap();
    let before = f.indexer.count();
    for d in ["d1", "d2", "d3", "d4"] {
        f.ide
            .prioritise_indexing(&f.root.join(d), Priority::Interactive);
    }
    f.ide.prioritise_indexing(&f.root, Priority::Interactive);
    until(&mut f.ide, "the changes", |ide| {
        idle(ide) && lines_of(ide, &f.root.join("d1/new.txt")).is_some()
    });
    assert_eq!(indexed_files(&f), expected(&f.root));
    assert_eq!(
        lines_of(&f.ide, &f.root.join("d2/f2.txt")).as_deref(),
        Some("12")
    );
    // Only what changed was indexed again: the new, the modified and
    // the renamed file.
    let again: Vec<String> = f.indexer.calls()[before..].to_vec();
    let mut again_sorted = again.clone();
    again_sorted.sort();
    assert_eq!(
        again_sorted,
        ["d1/new.txt", "d2/f2.txt", "d4/renamed.txt"],
        "{again:?}"
    );
    assert!(status(&f.ide).unwrap().forgotten >= 2);
}

#[test]
fn the_watcher_feeds_changes_in_watched_folders() {
    let mut f = fixture(5);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "initial indexing", idle);
    // The root folder is listed (and watched) when the workspace opens.
    write(&f.root, "top.txt", &lines(3));
    until(&mut f.ide, "the watcher", |ide| {
        lines_of(ide, &f.root.join("top.txt")).as_deref() == Some("3")
    });
    fs::remove_file(f.root.join("top.txt")).unwrap();
    until(&mut f.ide, "the delete", |ide| {
        idle(ide) && lines_of(ide, &f.root.join("top.txt")).is_none()
    });
}

#[test]
fn a_rename_storm_leaves_the_index_equal_to_the_disk() {
    let mut f = fixture(10);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "initial indexing", idle);
    for i in 0..300 {
        let from = f.root.join(format!("storm/a{}.txt", i % 30));
        let to = f.root.join(format!("storm/a{}.txt", (i + 1) % 30));
        if i < 30 {
            write(&f.root, &format!("storm/a{i}.txt"), &lines(i));
        } else if from.exists() {
            let _ = fs::rename(&from, &to);
        }
    }
    f.ide.prioritise_indexing(&f.root, Priority::Interactive);
    f.ide
        .prioritise_indexing(&f.root.join("storm"), Priority::Interactive);
    until(&mut f.ide, "the storm", idle);
    assert_eq!(indexed_files(&f), expected(&f.root));
}

#[test]
fn a_killed_session_resumes_without_redoing_committed_work() {
    let mut f = fixture(300);
    *f.indexer.delay.lock().unwrap() = Duration::from_millis(20);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "some progress", |ide| {
        status(ide).is_some_and(|s| s.indexed >= 40)
    });
    let committed = status(&f.ide).unwrap().indexed as usize;
    // The session ends mid-run (shutdown cancels at the next file). Files
    // in flight keep being indexed until then, and shutdown waits for the
    // coordinator only up to its bound, so the first session's calls are
    // counted once the second session has finished (a slow runner could
    // otherwise index one more file after an early count).
    f.ide.shutdown();
    let first = f.indexer.clone();
    drop(std::mem::replace(
        &mut f.ide,
        Ide::new(IdeOptions::new(ConfigPaths::at(
            f.dir.path().join("unused"),
        ))),
    ));
    let base = f.root.parent().unwrap().to_path_buf();
    let second = LineCounter::new();
    let mut ide = ide_with(&base, &second);
    ide.open_workspace(&f.root).unwrap();
    until(&mut ide, "the rest", idle);
    let redone = second.count();
    let first_calls = first.count();
    eprintln!(
        "P4-004 resume: {committed} committed of {first_calls} started before the kill; {redone} indexed after"
    );
    // Committed files are never indexed again; files in flight at the kill
    // (at most one batch) may be.
    assert!(redone <= 300 - committed + 64, "{redone} redone");
    assert!(redone >= 300usize.saturating_sub(first_calls), "{redone}");
    f.ide = ide;
    f.indexer = second;
    assert_eq!(indexed_files(&f), expected(&f.root));
}

/// Whether a file can be read changes without the file changing.
#[test]
#[cfg(unix)]
fn an_unreadable_file_is_tried_again_in_the_next_session() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = fixture(3);
    let secret = f.root.join("d1/f1.txt");
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&secret).is_ok() {
        return; // root reads everything
    }
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    assert_eq!(lines_of(&f.ide, &secret), None);
    f.ide.shutdown();
    let base = f.root.parent().unwrap().to_path_buf();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o600)).unwrap();
    drop(std::mem::replace(
        &mut f.ide,
        Ide::new(IdeOptions::new(ConfigPaths::at(base.join("unused")))),
    ));
    f.indexer = LineCounter::new();
    f.ide = ide_with(&base, &f.indexer);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "the next session", idle);
    assert_eq!(f.indexer.calls(), ["d1/f1.txt"]);
    assert_eq!(indexed_files(&f), expected(&f.root));
}

#[test]
fn a_folder_removed_mid_run_stops_its_work() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let a = base.join("a");
    let b = base.join("b");
    for i in 0..200 {
        write(&a, &format!("f{i}.txt"), "1\n");
    }
    for i in 0..10 {
        write(&b, &format!("g{i}.txt"), "1\n2\n");
    }
    let indexer = LineCounter::new();
    *indexer.delay.lock().unwrap() = Duration::from_millis(2);
    let mut ide = ide_with(&base, &indexer);
    ide.open_workspace(&a).unwrap();
    ide.add_roots(vec![b.clone()]).unwrap();
    until(&mut ide, "work under a", |_| indexer.count() >= 10);
    let a_id = ide.roots().iter().find(|r| r.root() == a).unwrap().id();
    ide.remove_root(a_id).unwrap();
    let at_removal = indexer.count();
    until(&mut ide, "b indexed", |ide| {
        idle(ide) && lines_of(ide, &b.join("g9.txt")).as_deref() == Some("2")
    });
    // Nothing of a started after the removal (one file per worker may
    // have been in flight).
    let late: Vec<String> = indexer.calls()[at_removal..]
        .iter()
        .filter(|c| c.starts_with('f'))
        .cloned()
        .collect();
    assert!(late.len() <= 8, "{late:?}");
}

#[test]
fn limits_that_are_hit_are_reported() {
    let mut f = fixture(3);
    write(&f.root, "big.txt", &"y".repeat(100 * 1024));
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    let s = status(&f.ide).unwrap();
    let big = s
        .limits
        .iter()
        .find(|l| l.hit == LimitHit::FileTooLarge)
        .expect("the large file is reported");
    assert_eq!(big.examples, ["big.txt"]);
    assert!(s.incomplete());
    assert!(lines_of(&f.ide, &f.root.join("big.txt")).is_none());
    // Reported again in the next session, without reading the file.
    let base = f.root.parent().unwrap().to_path_buf();
    f.ide.shutdown();
    let indexer = LineCounter::new();
    let mut ide = ide_with(&base, &indexer);
    ide.open_workspace(&f.root).unwrap();
    until(&mut ide, "indexing", idle);
    assert_eq!(indexer.count(), 0);
    assert!(status(&ide).unwrap().incomplete());
}

/// The limit is one on files, not on readings: a session that goes on for
/// days reads the same files again and again.
#[test]
fn a_file_that_changes_often_counts_once_towards_the_limit() {
    let limits = || IndexLimits {
        // The three, a note that no indexer reads, and one more.
        max_files_per_root: 5,
        ..IndexLimits::default()
    };
    let too_many = |ide: &Ide| {
        let s = status(ide).unwrap();
        (s.limits.iter()).any(|l| l.hit == LimitHit::TooManyFiles)
    };
    let mut f = fixture(3);
    f.ide.set_index_limits_for_test(limits());
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    let file = f.root.join("d0/f0.txt");
    let changed = |ide: &mut Ide, n: usize| {
        write(&f.root, "d0/f0.txt", &lines(n));
        ide.prioritise_indexing(file.parent().unwrap(), Priority::Interactive);
        until(ide, "the change", |ide| {
            idle(ide) && lines_of(ide, &file) == Some(n.to_string())
        });
    };
    for n in 10..16 {
        changed(&mut f.ide, n);
    }
    assert!(!too_many(&f.ide));
    // The next session knows how many there are: one more fits, and what
    // changes is read when there is no more room.
    let base = f.root.parent().unwrap().to_path_buf();
    f.ide.shutdown();
    let mut ide = ide_with(&base, &LineCounter::new());
    ide.set_index_limits_for_test(limits());
    write(&f.root, "d9/a.txt", &lines(1));
    ide.open_workspace(&f.root).unwrap();
    until(&mut ide, "indexing", idle);
    assert!(!too_many(&ide));
    write(&f.root, "d9/b.txt", &lines(1));
    ide.prioritise_indexing(&f.root.join("d9"), Priority::Interactive);
    until(&mut ide, "the limit", |ide| idle(ide) && too_many(ide));
    assert!(lines_of(&ide, &f.root.join("d9/a.txt")).is_some());
    assert!(lines_of(&ide, &f.root.join("d9/b.txt")).is_none());
    changed(&mut ide, 20);
}

#[test]
fn power_save_mode_pauses_background_indexing_and_says_why() {
    let mut f = fixture(20);
    f.ide.set_power_save(true);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "the pause", |ide| {
        status(ide).is_some_and(|s| s.phase == Phase::Waiting)
    });
    let s = status(&f.ide).unwrap();
    assert_eq!((s.mode, s.reason), (Mode::Paused, Reason::PowerSave));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(f.indexer.count(), 0);
    f.ide.set_power_save(false);
    until(&mut f.ide, "indexing", idle);
    assert_eq!(f.indexer.count(), 20);
}

/// Found by the soak run (P4-040): every save makes and renames a
/// temporary file, and each of those names waited in the queue for as long
/// as background work was held back.
#[test]
fn names_that_came_and_went_do_not_pile_up_while_work_is_held() {
    let mut f = fixture(5);
    let notes = f.root.join("notes.md");
    let gone = f.root.join("gone.txt");
    write(&f.root, "gone.txt", &lines(3));
    f.ide.open_workspace(&f.root).unwrap();
    let doc = f.ide.open_file(&notes).unwrap();
    until(&mut f.ide, "initial indexing", idle);
    assert!(lines_of(&f.ide, &gone).is_some());
    f.ide.set_power_save(true);
    for i in 0..60 {
        f.ide.edit(doc, EditCommand::Type(format!("{i} ")));
        f.ide.save(doc).unwrap();
        // Each save's names arrive in a batch of their own.
        for _ in 0..4 {
            f.ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fs::remove_file(&gone).unwrap();
    // The removed file is known to the index, so it waits its turn.
    until(&mut f.ide, "the changes to be queued", |ide| {
        status(ide).is_some_and(|s| s.queued >= 2)
    });
    // Only what is there may wait, and the removed file the index knows.
    // How many that are depends on the system: Windows also reports the
    // folders. A name that came and went waits for nothing. The last save's
    // may still be on their way. All work is held, so what piles up stays,
    // however long this waits.
    let settled = Instant::now() + Duration::from_secs(10);
    let waiting = loop {
        f.ide.poll(Instant::now());
        let waiting = status(&f.ide).unwrap().waiting;
        let went: Vec<_> = waiting
            .iter()
            .filter(|p| **p != gone && !p.exists())
            .collect();
        if went.is_empty() {
            break waiting;
        }
        assert!(
            Instant::now() < settled,
            "after 60 saves of one file these wait and are not there: {went:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    };
    let queued = status(&f.ide).unwrap().queued;
    let entries = fs::read_dir(&f.root).unwrap().count();
    assert_eq!(waiting.len(), queued, "each is waiting once: {waiting:?}");
    // The folder itself, what is in it, and the removed file.
    assert!(queued <= entries + 2, "{waiting:?}");
    f.ide.set_power_save(false);
    until(&mut f.ide, "the held work", |ide| {
        idle(ide) && lines_of(ide, &gone).is_none()
    });
    assert_eq!(indexed_files(&f), expected(&f.root));
}

#[test]
fn typing_slows_background_indexing_at_once() {
    let mut f = fixture(150);
    *f.indexer.delay.lock().unwrap() = Duration::from_millis(2);
    let notes = f.root.join("notes.md");
    f.ide.open_workspace(&f.root).unwrap();
    let doc = f.ide.open_file(&notes).unwrap();
    until(&mut f.ide, "indexing to start", |_| f.indexer.count() > 5);
    f.ide.edit(doc, EditCommand::Type("k".into()));
    until(&mut f.ide, "typing mode", |ide| {
        status(ide).is_some_and(|s| s.mode == Mode::Typing)
    });
    // While typing goes on, background work stays held.
    let held = f.indexer.count();
    for _ in 0..20 {
        f.ide.edit(doc, EditCommand::Type("k".into()));
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    let during = f.indexer.count() - held;
    eprintln!("P4-004 typing: {during} files indexed during 200 ms of typing");
    // At most what was in flight when typing began (one per worker).
    assert!(during <= 8, "{during}");
    until(&mut f.ide, "indexing resumes after typing", idle);
}

#[test]
fn unsaved_buffers_overlay_the_index_at_query_time() {
    let mut f = fixture(3);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    let path = f.root.join("d0/f0.txt");
    assert_eq!(lines_of(&f.ide, &path).as_deref(), Some("1"));
    let doc = f.ide.open_file(&path).unwrap();
    f.ide.edit(doc, EditCommand::Type("a\nb\nc\n".into()));
    assert_eq!(lines_of(&f.ide, &path).as_deref(), Some("4"));
    // Saved or not, the store still holds what is on disk.
    assert_eq!(f.indexer.count(), 4, "the overlay ran the indexer once");
}

#[test]
fn a_manifest_change_reindexes_what_its_indexer_reads_below_it() {
    let mut f = fixture(6);
    write(&f.root, "d1/lines.toml", "x = 1\n");
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    let before = f.indexer.count();
    write(&f.root, "d1/lines.toml", "x = 2\n");
    f.ide
        .prioritise_indexing(&f.root.join("d1"), Priority::Interactive);
    until(&mut f.ide, "the folder", idle);
    // Prioritising alone finds no change (the manifest is not indexed).
    assert_eq!(f.indexer.count(), before);
    f.ide.invalidate_indexer("test.lines");
    until(&mut f.ide, "the forced reindex", |ide| {
        idle(ide) && f.indexer.count() >= before + 6
    });
}

/// P4H-009: a folder with more text than one batch takes was begun anew
/// each time, so an indexer that was turned on never got to the end.
#[test]
fn reindexing_a_folder_larger_than_a_batch_gets_to_the_end() {
    let mut f = fixture(6);
    let text = "a line of text\n".repeat(4000);
    for n in 0..700 {
        write(&f.root, &format!("large/f{n:03}.txt"), &text);
    }
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    let before = f.indexer.count();
    f.ide.invalidate_indexer("test.lines");
    until(&mut f.ide, "the forced reindex", |ide| {
        idle(ide) && f.indexer.count() >= before + 706
    });
    // Once each; files in flight when a batch ends may come again.
    let again = f.indexer.count() - before;
    assert!(again <= 706 + 64, "{again}");
    assert_eq!(indexed_files(&f), expected(&f.root));
}

/// What a forced reindex had not reached when the session ended is still
/// to do in the next one.
#[test]
fn a_reindex_that_a_shutdown_cuts_off_goes_on_in_the_next_session() {
    let mut f = fixture(300);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    let before = f.indexer.count();
    *f.indexer.delay.lock().unwrap() = Duration::from_millis(20);
    f.ide.invalidate_indexer("test.lines");
    until(&mut f.ide, "some progress", |_| {
        f.indexer.count() >= before + 40
    });
    f.ide.shutdown();
    let first = f.indexer.clone();
    drop(std::mem::replace(
        &mut f.ide,
        Ide::new(IdeOptions::new(ConfigPaths::at(
            f.dir.path().join("unused"),
        ))),
    ));
    let base = f.root.parent().unwrap().to_path_buf();
    let second = LineCounter::new();
    let mut ide = ide_with(&base, &second);
    ide.open_workspace(&f.root).unwrap();
    until(&mut ide, "the rest", idle);
    let done: std::collections::BTreeSet<String> = first.calls()[before..]
        .iter()
        .cloned()
        .chain(second.calls())
        .collect();
    assert_eq!(done.len(), 300, "files were left with stale outputs");
}

/// Files that were read within moments of a change are looked at once more
/// when that window has passed. Each had a write of its own then, and a
/// write waits for the disk: 300 small files took over 30 s on a Windows
/// runner with a slow one (extended run 52971181795).
#[test]
fn files_read_right_after_a_change_are_confirmed_together() {
    let mut f = fixture(300);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    until(&mut f.ide, "the second look", |ide| {
        // A folder read again on the way can confirm some of them first.
        idle(ide) && status(ide).is_some_and(|s| s.confirmations > 0 && s.to_confirm == 0)
    });
    let s = status(&f.ide).unwrap();
    assert_eq!(f.indexer.count(), 300, "nothing was indexed again");
    assert!((1..=20).contains(&s.confirmations), "{s:?}");
    // What was confirmed is known in the next session: nothing to confirm.
    f.ide.shutdown();
    let base = f.root.parent().unwrap().to_path_buf();
    f.ide = Ide::new(IdeOptions::new(ConfigPaths::at(
        f.dir.path().join("unused"),
    )));
    let second = LineCounter::new();
    let mut ide = ide_with(&base, &second);
    ide.open_workspace(&f.root).unwrap();
    until(&mut ide, "indexing", idle);
    let s = status(&ide).unwrap();
    assert_eq!((second.count(), s.confirmations), (0, 0), "{s:?}");
}

/// Times of files are compared in whole seconds. Files on both sides of a
/// second had their second look when it was too early for the later ones,
/// which then waited for a third (extended run 53134238601 on Windows).
#[test]
fn files_on_both_sides_of_a_second_are_confirmed_together() {
    let into_the_second = || {
        let now = std::time::SystemTime::now();
        now.duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .subsec_millis()
    };
    let mut tries = 0;
    let mut f = loop {
        let mut f = fixture(0);
        while !(900..950).contains(&into_the_second()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        write(&f.root, "before.txt", "a\n");
        // The times of files may be some milliseconds behind the clock.
        while !(20..500).contains(&into_the_second()) {
            std::thread::sleep(Duration::from_millis(1));
        }
        write(&f.root, "after.txt", "b\n");
        let written = Instant::now();
        f.ide.open_workspace(&f.root).unwrap();
        // Read first when they were no longer new, they need no second
        // look: a slow machine is not what this is about.
        let mut read = None;
        until(&mut f.ide, "the second look", |ide| {
            let Some(s) = status(ide) else {
                return false;
            };
            if s.indexed == 2 && read.is_none() {
                read = Some(written.elapsed());
            }
            // A folder read again on the way can confirm some of them first.
            let late = read.is_some_and(|r| r > Duration::from_millis(900));
            idle(ide) && s.to_confirm == 0 && (s.confirmations > 0 || late)
        });
        if status(&f.ide).unwrap().confirmations > 0 {
            break f;
        }
        tries += 1;
        assert!(tries < 10, "always read too late");
    };
    f.ide.shutdown();
    // One that was left would be confirmed at once by then.
    std::thread::sleep(Duration::from_secs(1));
    let base = f.root.parent().unwrap().to_path_buf();
    f.ide = Ide::new(IdeOptions::new(ConfigPaths::at(
        f.dir.path().join("unused"),
    )));
    let second = LineCounter::new();
    let mut ide = ide_with(&base, &second);
    ide.open_workspace(&f.root).unwrap();
    until(&mut ide, "indexing", idle);
    let s = status(&ide).unwrap();
    assert_eq!((second.count(), s.confirmations), (0, 0), "{s:?}");
}

/// Bounded stress: files change from another thread while the
/// coordinator runs with several workers; once the writer stops and a
/// rescan finishes, the index equals the disk. The seed is fixed.
#[test]
fn concurrent_changes_while_indexing_converge() {
    let mut f = fixture(120);
    f.ide.open_workspace(&f.root).unwrap();
    let root = f.root.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let writes = Arc::new(AtomicUsize::new(0));
    let writer = {
        let stop = Arc::clone(&stop);
        let writes = Arc::clone(&writes);
        std::thread::spawn(move || {
            let mut seed: u64 = 0x5eed;
            while !stop.load(Ordering::Relaxed) {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let i = (seed % 150) as usize;
                let rel = format!("d{}/f{i}.txt", i % 7);
                match seed % 3 {
                    0 => write(&root, &rel, &lines((seed % 9) as usize + 1)),
                    1 => {
                        let _ = fs::remove_file(root.join(&rel));
                    }
                    _ => write(&root, &format!("d{}/n{i}.txt", i % 5), "z\n"),
                }
                writes.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_micros(300));
            }
        })
    };
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(600) {
        f.ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    stop.store(true, Ordering::Relaxed);
    writer.join().unwrap();
    for d in 0..7 {
        f.ide
            .prioritise_indexing(&f.root.join(format!("d{d}")), Priority::Interactive);
    }
    until(&mut f.ide, "convergence", idle);
    eprintln!(
        "P4-004 stress: {} writes during indexing",
        writes.load(Ordering::Relaxed)
    );
    assert_eq!(indexed_files(&f), expected(&f.root));
}

fn indexing_notification(ide: &Ide) -> Option<ide_core::notifications::Notification> {
    ide.notifications_since(0)
        .changed
        .into_iter()
        .find(|n| n.key.as_deref() == Some("index:progress"))
}

#[test]
fn power_save_and_pause_run_through_their_commands() {
    use ide_core::commands::ids;
    let mut f = fixture(10);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "indexing", idle);
    f.ide.execute_command(ids::TOGGLE_POWER_SAVE, None).unwrap();
    assert!(f.ide.power_save());
    until(&mut f.ide, "the pause", |ide| {
        status(ide).is_some_and(|s| s.reason == Reason::PowerSave)
    });
    f.ide.execute_command(ids::TOGGLE_POWER_SAVE, None).unwrap();
    assert!(!f.ide.power_save());
    f.ide.execute_command(ids::PAUSE_INDEXING, None).unwrap();
    assert!(f.ide.indexing_paused());
    write(&f.root, "late.txt", &lines(3));
    let root = f.root.clone();
    f.ide.prioritise_indexing(&root, Priority::Project);
    until(&mut f.ide, "the person's pause", |ide| {
        status(ide).is_some_and(|s| s.reason == Reason::PausedByPerson && s.queued > 0)
    });
    assert!(!f.indexer.calls().contains(&"late.txt".to_owned()));
    f.ide.execute_command(ids::PAUSE_INDEXING, None).unwrap();
    until(&mut f.ide, "indexing after resuming", |ide| {
        idle(ide) && f.indexer.calls().contains(&"late.txt".to_owned())
    });
}

#[test]
fn a_long_run_reports_progress_in_one_background_notification() {
    let mut f = fixture(12);
    f.indexer.hold.store(true, Ordering::Relaxed);
    f.ide.open_workspace(&f.root).unwrap();
    until(&mut f.ide, "work to start", |_| f.indexer.count() > 0);
    assert!(
        indexing_notification(&f.ide).is_none(),
        "not for a short run"
    );
    until(&mut f.ide, "the progress notification", |ide| {
        indexing_notification(ide).is_some()
    });
    let n = indexing_notification(&f.ide).unwrap();
    assert!(n.progress.is_some() && !n.finished);
    assert!(!n.awaited, "background work never appears over the editor");
    assert!(n.text.contains("queued"), "{}", n.text);
    f.indexer.hold.store(false, Ordering::Relaxed);
    until(&mut f.ide, "indexing", idle);
    until(&mut f.ide, "the notification to finish", |ide| {
        indexing_notification(ide).is_some_and(|n| n.finished)
    });
    let n = indexing_notification(&f.ide).unwrap();
    assert_eq!(n.text, "Indexed 12 files.");
    let count = f
        .ide
        .notifications_since(0)
        .changed
        .iter()
        .filter(|n| n.key.as_deref() == Some("index:progress"))
        .count();
    assert_eq!(count, 1, "one notification, updated in place");
}

/// Reads every source-like file and counts its lines: a stand-in for a
/// real index that costs a read and a pass over the bytes.
#[derive(Debug)]
struct SourceLines(IndexerSpec);

impl Indexer for SourceLines {
    fn spec(&self) -> &IndexerSpec {
        &self.0
    }

    fn index(
        &self,
        _: &str,
        bytes: &[u8],
        out: &mut Vec<(Vec<u8>, Vec<u8>)>,
    ) -> Result<(), String> {
        let lines = bytes.iter().filter(|b| **b == b'\n').count();
        out.push((b"lines".to_vec(), lines.to_string().into_bytes()));
        Ok(())
    }
}

fn process_cpu_ms() -> u64 {
    // utime + stime of this process, in clock ticks (100 Hz on Linux).
    let stat = fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let fields: Vec<&str> = stat
        .rsplit_once(')')
        .map(|(_, rest)| rest.split_whitespace().collect())
        .unwrap_or_default();
    let tick = |i: usize| {
        fields
            .get(i)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
    };
    (tick(11) + tick(12)) * 10
}

fn percentile(samples: &mut [f64], p: f64) -> f64 {
    samples.sort_by(|a, b| a.total_cmp(b));
    samples[((samples.len() as f64 - 1.0) * p).round() as usize]
}

/// P4-004 measurement on a corpus entry (`SORITE_INDEX_CORPUS=<folder>`):
/// initial indexing throughput, edit latency while it runs, incremental
/// latency and idle CPU afterwards. Advisory; run in release:
/// `SORITE_INDEX_CORPUS=~/.cache/sorite-corpus/cpp-medium cargo test
/// --release -p ide-core --features testing --test indexing measure -- --ignored --nocapture`.
#[test]
#[ignore = "measurement on a corpus entry"]
fn measure_indexing_on_a_corpus_entry() {
    let Some(corpus) = std::env::var_os("SORITE_INDEX_CORPUS") else {
        eprintln!("set SORITE_INDEX_CORPUS");
        return;
    };
    let corpus = ide_core::workspace::canonicalize(Path::new(&corpus)).unwrap();
    const FAMILY: FamilySpec = FamilySpec {
        name: "measure.lines",
        schema: 1,
    };
    let indexer = Arc::new(SourceLines(IndexerSpec {
        id: "measure.lines",
        family: FAMILY,
        extensions: &[
            "rs", "cs", "java", "kt", "js", "jsx", "ts", "tsx", "py", "c", "cc", "cpp", "h", "hpp",
            "go", "toml", "json", "md", "xml", "yml", "yaml", "cmake", "txt",
        ],
        manifests: &[],
        max_file_bytes: 1024 * 1024,
        postings: None,
    }));
    for round in ["cold", "warm", "typing"] {
        let dir = tempfile::tempdir().unwrap();
        // The same config (and so the same store) across rounds.
        let config = std::env::temp_dir().join("sorite-index-measure");
        if round != "warm" {
            let _ = fs::remove_dir_all(&config);
        }
        let mut options = IdeOptions::new(ConfigPaths::at(config.clone()));
        options.indexers = vec![Arc::clone(&indexer) as Arc<dyn Indexer>];
        let mut ide = Ide::new(options);
        let scratch = corpus.join("sorite-measure-scratch.txt");
        let _ = fs::remove_file(&scratch);
        let started = Instant::now();
        ide.open_workspace(&corpus).unwrap();
        // An editor to type into while the initial run goes on.
        let typed = dir.path().join("typing.txt");
        fs::write(&typed, "x\n").unwrap();
        let doc = ide.open_file(&typed).ok();
        let mut edits = Vec::new();
        let mut cpu_before = process_cpu_ms();
        let mut typed_indexed = 0;
        while !ide.indexing_idle() {
            assert!(started.elapsed() < Duration::from_secs(600));
            // The typing round types 200 keys from the start (about 1 s);
            // the others do not type.
            if let Some(doc) = doc
                && round == "typing"
                && edits.len() < 200
            {
                let t = Instant::now();
                ide.edit(doc, EditCommand::Type("k".into()));
                ide.poll(Instant::now());
                edits.push(t.elapsed().as_secs_f64() * 1000.0);
                typed_indexed = ide.indexing_status().map_or(0, |s| s.indexed);
            } else {
                ide.poll(Instant::now());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let initial = started.elapsed();
        let during_typing = typed_indexed;
        let cpu_initial = process_cpu_ms() - cpu_before;
        let s = ide.indexing_status().cloned().unwrap();
        let p95 = if edits.is_empty() {
            0.0
        } else {
            percentile(&mut edits, 0.95)
        };
        // Incremental: a new file, seen by the watcher, indexed.
        let mut incremental = Vec::new();
        for i in 0..5 {
            let before = ide.indexing_status().map_or(0, |s| s.indexed);
            let t = Instant::now();
            fs::write(&scratch, "a\n".repeat(i + 1)).unwrap();
            while ide.indexing_status().map_or(0, |s| s.indexed) <= before {
                assert!(t.elapsed() < Duration::from_secs(30), "incremental");
                ide.poll(Instant::now());
                std::thread::sleep(Duration::from_millis(1));
            }
            incremental.push(t.elapsed().as_secs_f64() * 1000.0);
            std::thread::sleep(Duration::from_millis(200));
        }
        let _ = fs::remove_file(&scratch);
        // Idle: nothing queued, the session polled as a frontend would on
        // wake-ups only.
        let until = Instant::now() + Duration::from_millis(500);
        while Instant::now() < until {
            ide.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(20));
        }
        cpu_before = process_cpu_ms();
        std::thread::sleep(Duration::from_secs(10));
        let idle_cpu = process_cpu_ms() - cpu_before;
        // The cost of one idle poll (the P4-001 runner polls every 100 ms).
        let mut polls: Vec<f64> = (0..100)
            .map(|_| {
                let t = Instant::now();
                ide.poll(Instant::now());
                std::thread::sleep(Duration::from_millis(2));
                t.elapsed().as_secs_f64() * 1000.0 - 2.0
            })
            .collect();
        eprintln!(
            "P4-004 measure {round}: idle poll median {:.3} ms, p95 {:.3} ms",
            percentile(&mut polls, 0.5),
            percentile(&mut polls, 0.95)
        );
        eprintln!(
            "P4-004 measure {round} {}: {} indexed, {} unchanged, {} folders in {:.0} ms \
             ({:.0} files/s), CPU {cpu_initial} ms; edit+poll p95 {p95:.2} ms over {} edits ({during_typing} files indexed meanwhile); \
             incremental median {:.0} ms (max {:.0}); idle CPU over 10 s {idle_cpu} ms; limits {:?}",
            corpus.file_name().unwrap().to_string_lossy(),
            s.indexed,
            s.unchanged,
            s.folders,
            initial.as_secs_f64() * 1000.0,
            (s.indexed + s.unchanged) as f64 / initial.as_secs_f64(),
            edits.len(),
            percentile(&mut incremental.clone(), 0.5),
            percentile(&mut incremental, 1.0),
            s.limits
                .iter()
                .map(|l| (l.hit, l.count))
                .collect::<Vec<_>>()
        );
        drop(ide);
        if round == "typing" {
            let _ = fs::remove_dir_all(&config);
        }
    }
}
