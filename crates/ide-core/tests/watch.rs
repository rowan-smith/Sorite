//! Phase 3 task 003: the shared file system watcher. Real platform
//! events (inotify, FSEvents, ReadDirectoryChangesW) refresh loaded
//! explorer folders, reload clean documents changed outside, flag dirty
//! ones, re-mark ignored files when `.gitignore` changes, and fall back to
//! polling. Bounds: folders, not trees, are watched; ignored folders are
//! polled; links out of the workspace are not watched; an overflowing
//! queue becomes one rescan; removing a root drops its subscriptions.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DiskState;
use ide_core::text::EditCommand;
use ide_core::watch::WatchLimits;
use ide_core::workspace::NodeId;
use ide_core::{Ide, IdeOptions, ProjectsState};

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
    ide: Ide,
}

fn fixture(limits: WatchLimits) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::create_dir_all(root.join("out")).unwrap();
    fs::write(root.join("src/a.txt"), "one\n").unwrap();
    fs::write(root.join("out/o.bin"), "x").unwrap();
    fs::write(root.join(".gitignore"), "out/\n").unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.watch = limits;
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    let mut f = Fixture {
        _dir: dir,
        base,
        root,
        ide,
    };
    f.settle(|ide| {
        let tree = &ide.workspace().unwrap().tree;
        tree.node(tree.root()).children.is_some()
    });
    f
}

fn fast() -> WatchLimits {
    WatchLimits {
        debounce: Duration::from_millis(20),
        poll_interval: Duration::from_millis(100),
        ..WatchLimits::default()
    }
}

impl Fixture {
    /// Settle while asking for the projects, as the window does.
    fn settle_asking(&mut self, done: impl Fn(&Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done(&self.ide) {
            assert!(Instant::now() < deadline, "the edit was not noticed");
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            let _ = self.ide.request_projects();
        }
    }

    fn settle(&mut self, mut done: impl FnMut(&Ide) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            self.ide.poll(Instant::now());
            self.ide.wait_for_background(Duration::from_millis(5));
            if done(&self.ide) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "timed out; watcher: {:?}",
                self.ide.watch_status()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn node(&self, path: &Path) -> Option<NodeId> {
        self.ide.workspace().unwrap().tree.find(path)
    }

    fn expand(&mut self, path: &Path) {
        let id = self.node(path).expect("listed");
        self.ide.expand_directory(id).unwrap();
        let path = path.to_path_buf();
        self.settle(move |ide| {
            let tree = &ide.workspace().unwrap().tree;
            tree.find(&path)
                .is_some_and(|id| tree.node(id).children.is_some())
        });
    }

    fn listed(&self, path: &Path) -> bool {
        self.node(path).is_some()
    }
}

#[test]
fn created_renamed_and_deleted_files_refresh_loaded_folders() {
    let mut f = fixture(fast());
    let src = f.root.join("src");
    f.expand(&src);
    let (native, _) = f.ide.watch_subscriptions();
    assert!(native.contains(&src), "loaded folder watched: {native:?}");
    assert!(native.contains(&f.root));

    let kept = f.node(&src.join("a.txt")).unwrap();
    fs::write(src.join("b.txt"), "two").unwrap();
    let b = src.join("b.txt");
    f.settle(|ide| ide.workspace().unwrap().tree.find(&b).is_some());
    assert_eq!(
        f.node(&src.join("a.txt")),
        Some(kept),
        "unchanged entries keep their ids"
    );

    fs::rename(&b, src.join("c.txt")).unwrap();
    let c = src.join("c.txt");
    f.settle(|ide| {
        let tree = &ide.workspace().unwrap().tree;
        tree.find(&c).is_some() && tree.find(&b).is_none()
    });

    fs::remove_file(&c).unwrap();
    f.settle(|ide| ide.workspace().unwrap().tree.find(&c).is_none());

    fs::create_dir(f.root.join("new-folder")).unwrap();
    let new = f.root.join("new-folder");
    f.settle(|ide| ide.workspace().unwrap().tree.find(&new).is_some());
    assert!(f.ide.watch_status().batches >= 4);
    assert_eq!(f.ide.watch_status().rescans, 0);
}

#[test]
fn documents_changed_outside_reload_when_clean_and_are_flagged_when_dirty() {
    let mut f = fixture(fast());
    let a = f.root.join("src/a.txt");
    let doc = f.ide.open_file(&a).unwrap();
    let (native, _) = f.ide.watch_subscriptions();
    assert!(
        native.contains(&f.root.join("src")),
        "an open document's folder is watched even when not expanded"
    );
    fs::write(&a, "changed outside\n").unwrap();
    f.settle(|ide| ide.document(doc).unwrap().text.text() == "changed outside\n");

    f.ide.edit(doc, EditCommand::Insert("mine ".into()));
    fs::write(&a, "again outside\n").unwrap();
    f.settle(|ide| ide.document(doc).unwrap().disk_state == DiskState::ModifiedOnDisk);
    assert!(
        f.ide.document(doc).unwrap().text.text().contains("mine "),
        "unsaved edits are never replaced"
    );

    fs::remove_file(&a).unwrap();
    f.settle(|ide| ide.document(doc).unwrap().disk_state == DiskState::DeletedOnDisk);
}

#[test]
fn ignore_rule_changes_re_mark_the_tree_and_ignored_folders_are_polled() {
    let mut f = fixture(fast());
    let out = f.root.join("out");
    let src = f.root.join("src");
    assert!(
        f.ide
            .workspace()
            .unwrap()
            .tree
            .node(f.node(&out).unwrap())
            .ignored
    );
    f.expand(&out);
    f.expand(&src);
    let (native, polled) = f.ide.watch_subscriptions();
    assert!(
        !native.contains(&out),
        "ignored folders are not watched natively"
    );
    assert!(polled.contains(&out), "an open ignored folder is polled");

    fs::write(f.root.join(".gitignore"), "src/\n").unwrap();
    f.settle(|ide| {
        let tree = &ide.workspace().unwrap().tree;
        let src = tree.node(tree.find(&src).unwrap()).ignored;
        let out = tree.node(tree.find(&out).unwrap()).ignored;
        src && !out
    });
    let (native, polled) = f.ide.watch_subscriptions();
    assert!(native.contains(&out) && polled.contains(&src));

    // A polled folder still notices new files (at the poll interval).
    fs::write(src.join("late.txt"), "x").unwrap();
    let late = src.join("late.txt");
    f.settle(|ide| ide.workspace().unwrap().tree.find(&late).is_some());
}

#[test]
fn without_a_platform_watcher_everything_is_polled() {
    let mut f = fixture(WatchLimits {
        native: false,
        ..fast()
    });
    let src = f.root.join("src");
    f.expand(&src);
    let status = f.ide.watch_status();
    assert_eq!(status.native, 0);
    assert_eq!(status.native_error.as_deref(), Some("turned off"));
    let (_, polled) = f.ide.watch_subscriptions();
    assert!(polled.contains(&src));

    let doc = f.ide.open_file(&src.join("a.txt")).unwrap();
    // Folder modification times can be coarse: wait past a tick first.
    std::thread::sleep(Duration::from_millis(150));
    fs::write(src.join("a.txt"), "polled change\n").unwrap();
    fs::write(src.join("d.txt"), "new").unwrap();
    let d = src.join("d.txt");
    f.settle(|ide| {
        ide.document(doc).unwrap().text.text() == "polled change\n"
            && ide.workspace().unwrap().tree.find(&d).is_some()
    });
}

#[test]
fn polling_budget_is_bounded_and_extra_folders_are_left_to_focus_checks() {
    let mut f = fixture(WatchLimits {
        native: false,
        max_polled_dirs: 2,
        ..fast()
    });
    for n in 0..4 {
        fs::create_dir(f.root.join(format!("d{n}"))).unwrap();
    }
    f.ide.check_external_changes_async();
    let root = f.root.clone();
    // Reload the root listing so the new folders show up, then load them.
    let d3 = root.join("d3");
    let mut f = {
        f.ide.open_workspace(&root).unwrap();
        f.settle(|ide| ide.workspace().unwrap().tree.find(&d3).is_some());
        f
    };
    for n in 0..4 {
        f.expand(&root.join(format!("d{n}")));
    }
    let status = f.ide.watch_status();
    assert_eq!(status.polled, 2);
    assert!(status.unwatched >= 4, "{status:?}");
}

#[test]
fn an_overflowing_event_queue_becomes_one_rescan() {
    let mut f = fixture(WatchLimits {
        max_queued_events: 4,
        debounce: Duration::from_millis(200),
        ..fast()
    });
    let src = f.root.join("src");
    f.expand(&src);
    for n in 0..64 {
        fs::write(src.join(format!("f{n}.txt")), "x").unwrap();
    }
    let last = src.join("f63.txt");
    f.settle(|ide| ide.workspace().unwrap().tree.find(&last).is_some());
    let status = f.ide.watch_status();
    assert!(status.rescans >= 1, "{status:?}");
    for n in 0..64 {
        assert!(f.listed(&src.join(format!("f{n}.txt"))), "f{n}");
    }
}

#[cfg(unix)]
#[test]
fn links_out_of_the_workspace_are_not_watched() {
    let mut f = fixture(fast());
    let outside = f.base.join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("x.txt"), "x").unwrap();
    std::os::unix::fs::symlink(&outside, f.root.join("link")).unwrap();
    let link = f.root.join("link");
    f.settle(|ide| ide.workspace().unwrap().tree.find(&link).is_some());
    if f.ide
        .workspace()
        .unwrap()
        .tree
        .node(f.node(&link).unwrap())
        .kind
        == ide_core::workspace::NodeKind::Directory
    {
        let id = f.node(&link).unwrap();
        let _ = f.ide.expand_directory(id);
        f.settle(|ide| ide.background_jobs() == 0);
    }
    f.ide.poll(Instant::now());
    let (native, polled) = f.ide.watch_subscriptions();
    for path in native.iter().chain(&polled) {
        assert!(!path.starts_with(&link), "{} watched", path.display());
        assert!(!path.starts_with(&outside), "{} watched", path.display());
    }
}

#[test]
fn removing_a_root_drops_its_subscriptions() {
    let mut f = fixture(fast());
    let second = f.base.join("second");
    fs::create_dir_all(second.join("lib")).unwrap();
    f.ide.add_roots(vec![second.clone()]).unwrap();
    f.settle(|ide| ide.roots().len() == 2);
    f.ide.poll(Instant::now());
    let (native, _) = f.ide.watch_subscriptions();
    assert!(native.contains(&second), "{native:?}");
    let id = f.ide.roots()[1].id();
    f.ide.remove_root(id).unwrap();
    f.settle(|ide| ide.roots().len() == 1);
    f.ide.poll(Instant::now());
    let (native, polled) = f.ide.watch_subscriptions();
    assert!(
        native
            .iter()
            .chain(&polled)
            .all(|p| !p.starts_with(&second)),
        "{native:?} {polled:?}"
    );
}

/// P4H-009: each event put the batch off again, so a log that is written
/// without a pause kept every other change from being seen.
#[test]
fn a_file_that_is_written_all_the_time_holds_no_change_up() {
    let mut f = fixture(WatchLimits {
        debounce: Duration::from_millis(200),
        ..WatchLimits::default()
    });
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let log = f.root.join("run.log");
    let writer = std::thread::spawn({
        let done = done.clone();
        move || {
            use std::io::Write;
            let mut file = fs::File::create(log).unwrap();
            while !done.load(std::sync::atomic::Ordering::Relaxed) {
                file.write_all(b"line\n").unwrap();
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    });
    std::thread::sleep(Duration::from_millis(50));
    let new = f.root.join("new.txt");
    fs::write(&new, "x").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !f.listed(&new) && Instant::now() < deadline {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(5));
    }
    let seen = f.listed(&new);
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    writer.join().unwrap();
    assert!(seen, "{:?}", f.ide.watch_status());
}

/// What the owner thread does for one batch and one round of polling with
/// many files open. Run with `--ignored --nocapture --release`.
#[test]
#[ignore]
fn measure_a_large_batch_with_many_files_open() {
    let mut f = fixture(WatchLimits {
        max_native_dirs: 1,
        ..fast()
    });
    let mut paths = Vec::new();
    for n in 0..5000 {
        let path = f.root.join(format!("many/d{:03}/f{n}.txt", n % 200));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "x\n").unwrap();
        paths.push(path);
    }
    for path in &paths {
        f.ide.open_file(path).unwrap();
    }
    let polls = f.ide.watch_status().polls;
    let round = |f: &mut Fixture, until: &dyn Fn(&Ide) -> bool| {
        let mut longest = Duration::ZERO;
        while !until(&f.ide) {
            f.ide.wait_for_background(Duration::from_millis(5));
            let started = Instant::now();
            f.ide.poll(Instant::now());
            longest = longest.max(started.elapsed());
        }
        longest
    };
    round(&mut f, &|ide| ide.watch_status().polls >= polls + 3);
    let longest = round(&mut f, &|ide| ide.watch_status().polls >= polls + 13);
    eprintln!(
        "longest turn while {} folders are polled: {longest:?}",
        f.ide.watch_status().polled
    );
    for path in &paths {
        fs::write(path, "changed\n").unwrap();
    }
    let batches = f.ide.watch_status().batches;
    let longest = round(&mut f, &|ide| ide.watch_status().batches > batches);
    eprintln!(
        "longest turn with {} changed files: {longest:?}",
        paths.len()
    );
}

/// A manifest that changes after the search for projects read it, and
/// before its folder is watched, is read again. Nothing else tells of it.
fn a_manifest_that_changed_before_its_folder_was_watched(limits: WatchLimits) {
    let mut f = fixture(limits);
    let member = f.root.join("member/Cargo.toml");
    fs::create_dir_all(member.parent().unwrap().join("src")).unwrap();
    fs::write(member.parent().unwrap().join("src/lib.rs"), "").unwrap();
    fs::write(
        f.root.join("Cargo.toml"),
        "[workspace]\nmembers = [\"member\"]\n",
    )
    .unwrap();
    let package = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
    fs::write(&member, package("before")).unwrap();
    // What the watch of the open folder says of these files is over.
    let quiet = Instant::now() + Duration::from_millis(300);
    f.settle(|_| Instant::now() > quiet);
    assert!(matches!(f.ide.projects(), ProjectsState::NotRequested));
    f.ide.request_projects().unwrap();
    // The search ends, and its folders are watched at the next turn.
    f.ide.wait_for_background(Duration::from_secs(20));
    let names = |ide: &Ide| match ide.projects() {
        ProjectsState::Ready(r) => r.projects.iter().map(|p| format!("{p:?}")).collect(),
        _ => Vec::new(),
    };
    assert!(
        names(&f.ide).iter().any(|n| n.contains("before")),
        "{:?}",
        names(&f.ide)
    );
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&member, package("after")).unwrap();
    f.settle_asking(|ide| names(ide).iter().any(|n| n.contains("after")));
}

#[test]
fn a_manifest_edit_before_the_first_event_is_not_lost() {
    a_manifest_that_changed_before_its_folder_was_watched(fast());
}

#[test]
fn a_manifest_edit_before_the_first_look_is_not_lost() {
    a_manifest_that_changed_before_its_folder_was_watched(WatchLimits {
        native: false,
        ..fast()
    });
}
