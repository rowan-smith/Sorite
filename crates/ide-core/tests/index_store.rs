//! P4-003: the workspace's index store in the core. Located in the cache
//! folder by workspace identity, opened off the owner thread only on
//! request, released when the workspace closes, damage reported, and
//! Invalidate Caches clearing it with a notification.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::notifications::{NotificationLevel, NotificationSource};
use ide_core::{Ide, IdeOptions};
use ide_index_store::{Batch, FamilySpec, Mode};

const FAMILY: FamilySpec = FamilySpec {
    name: "test.files",
    schema: 1,
};

/// A session with the symbol index off: these tests are about the store's
/// life cycle, and an indexing coordinator would reopen a cleared store
/// as soon as it is free (tests/indexing.rs and tests/symbol_index.rs
/// cover the coordinator).
fn ide_in(base: &Path) -> Ide {
    let config = base.join("config");
    fs::create_dir_all(&config).unwrap();
    fs::write(
        config.join("settings.toml"),
        "[search]\ntext_index = false\nsymbol_index = false\ndefaults = 2\n",
    )
    .unwrap();
    Ide::new(IdeOptions::new(ConfigPaths::at(config)))
}

fn folder(base: &Path, name: &str) -> std::path::PathBuf {
    let root = base.join(name);
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.rs"), "fn main() {}\n").unwrap();
    root
}

/// Poll until `done` or a deadline.
fn until(ide: &mut Ide, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out");
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn opened(ide: &mut Ide) -> Arc<ide_index_store::IndexStore> {
    ide.request_index_store();
    until(ide, |ide| ide.index_store().is_some());
    ide.index_store().unwrap()
}

fn index_notifications(ide: &Ide) -> Vec<(NotificationLevel, String, bool)> {
    ide.notifications_since(0)
        .changed
        .into_iter()
        .filter(|n| n.source == NotificationSource::Subsystem("index"))
        .map(|n| (n.level, n.text, n.finished))
        .collect()
}

#[test]
fn nothing_is_opened_until_an_index_asks() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide_in(dir.path());
    let status = ide.index_store_status();
    assert_eq!(status.dir, None);
    assert!(!status.exists);
    ide.request_index_store();
    assert!(!ide.index_store_status().busy, "no folder, no store");
    assert!(ide.invalidate_caches().is_err());

    let root = folder(dir.path(), "shop");
    ide.open_workspace(&root).unwrap();
    let status = ide.index_store_status();
    let store_dir = status.dir.clone().expect("a folder has a store location");
    assert!(!status.exists, "opening a folder creates nothing");
    assert!(status.mode.is_none());
    assert!(!store_dir.exists());
    // In the cache folder, never in the workspace.
    assert!(store_dir.starts_with(dir.path().join("config").join("cache").join("index")));
    assert!(!store_dir.starts_with(&root));
    assert_eq!(
        ide.invalidate_caches().unwrap_err(),
        "This workspace has no index caches to clear."
    );
}

#[test]
fn a_requested_store_opens_off_thread_and_persists() {
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path(), "shop");
    {
        let mut ide = ide_in(dir.path());
        ide.open_workspace(&root).unwrap();
        let store = opened(&mut ide);
        assert_eq!(store.mode(), &Mode::Writer);
        let mut batch = Batch::new();
        batch.put(b"src/main.rs", b"1").unwrap();
        store.write(&FAMILY, &batch).unwrap();
        assert!(ide.index_store_exists());
        // The listing names the folders.
        let listed = ide_index_store::list_stores(&ide.config_paths().cache_base());
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].roots, vec![ide.roots()[0].root().to_path_buf()]);
    }
    // The next session of the same workspace finds it.
    let mut ide = ide_in(dir.path());
    ide.open_workspace(&root).unwrap();
    assert!(ide.index_store_exists(), "known before it is opened");
    let store = opened(&mut ide);
    assert_eq!(
        store.read(&FAMILY).unwrap().get(b"src/main.rs").unwrap(),
        Some(b"1".to_vec())
    );
}

#[test]
fn closing_the_workspace_releases_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let mut ide = ide_in(dir.path());
    let first = folder(dir.path(), "shop");
    ide.open_workspace(&first).unwrap();
    let store = Arc::downgrade(&opened(&mut ide));
    assert!(store.upgrade().is_some());
    let id = ide.roots()[0].id();
    ide.remove_root(id).unwrap();
    assert!(
        store.upgrade().is_none(),
        "the store and its cache are gone"
    );
    assert_eq!(ide.index_store_status().dir, None);
    // Another workspace gets its own store.
    let second = folder(dir.path(), "other");
    ide.open_workspace(&second).unwrap();
    let other = opened(&mut ide);
    assert_ne!(other.dir().unwrap(), dir.path().join("shop"));
    assert!(other.read(&FAMILY).unwrap().is_empty().unwrap());
}

#[test]
fn a_damaged_store_is_replaced_with_a_notice() {
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path(), "shop");
    let store_dir = {
        let mut ide = ide_in(dir.path());
        ide.open_workspace(&root).unwrap();
        let store = opened(&mut ide);
        let mut batch = Batch::new();
        batch.put(b"k", b"v").unwrap();
        store.write(&FAMILY, &batch).unwrap();
        store.dir().unwrap().to_path_buf()
    };
    fs::write(
        store_dir.join(ide_index_store::STORE_FILE),
        vec![0x5a; 64 * 1024],
    )
    .unwrap();
    let mut ide = ide_in(dir.path());
    ide.open_workspace(&root).unwrap();
    let store = opened(&mut ide);
    assert!(store.read(&FAMILY).unwrap().is_empty().unwrap());
    ide.poll(Instant::now());
    let notes = index_notifications(&ide);
    assert!(
        notes
            .iter()
            .any(|(level, _, _)| *level == NotificationLevel::Warning),
        "{notes:?}"
    );
}

#[test]
fn invalidate_caches_clears_the_store_with_progress() {
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path(), "shop");
    let mut ide = ide_in(dir.path());
    ide.open_workspace(&root).unwrap();
    let store = opened(&mut ide);
    let mut batch = Batch::new();
    for i in 0..1000u32 {
        batch.put(&i.to_be_bytes(), &[7; 256]).unwrap();
    }
    store.write(&FAMILY, &batch).unwrap();
    let weak = Arc::downgrade(&store);
    drop(store);
    let store_dir = ide.index_store_status().dir.unwrap();

    ide.invalidate_caches().unwrap();
    assert!(weak.upgrade().is_none(), "this window let go first");
    let running = index_notifications(&ide);
    assert_eq!(running.len(), 1);
    assert!(!running[0].2, "running");
    assert!(ide.invalidate_caches().is_err(), "one at a time");
    until(&mut ide, |ide| !ide.index_store_status().busy);
    let done = index_notifications(&ide);
    assert_eq!(done[0].0, NotificationLevel::Success, "{done:?}");
    assert!(done[0].1.starts_with("Cleared "), "{done:?}");
    assert!(!store_dir.exists());
    assert!(!ide.index_store_exists());

    // Rebuilt empty on the next request.
    let store = opened(&mut ide);
    assert!(store.read(&FAMILY).unwrap().is_empty().unwrap());
}

#[test]
fn invalidate_caches_is_refused_while_another_window_holds_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let root = folder(dir.path(), "shop");
    let mut ide = ide_in(dir.path());
    ide.open_workspace(&root).unwrap();
    let store_dir = opened(&mut ide).dir().unwrap().to_path_buf();
    drop(ide);
    // Another window (here: a handle outside this Ide) holds it.
    let other = ide_index_store::IndexStore::open(&store_dir, &Default::default());
    assert_eq!(other.mode(), &Mode::Writer);

    let mut ide = ide_in(dir.path());
    ide.open_workspace(&root).unwrap();
    ide.invalidate_caches().unwrap();
    until(&mut ide, |ide| !ide.index_store_status().busy);
    let done = index_notifications(&ide);
    assert_eq!(done[0].0, NotificationLevel::Error, "{done:?}");
    assert!(done[0].1.contains("Another Sorite window"), "{done:?}");
    assert!(store_dir.join(ide_index_store::STORE_FILE).is_file());
}
