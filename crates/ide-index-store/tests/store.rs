//! The index store under normal use, damage, crashes, full disks, unusable
//! folders and two processes (P4-003).

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use ide_index_store::*;

const FILES: FamilySpec = FamilySpec {
    name: "files",
    schema: 1,
};
const SYMBOLS: FamilySpec = FamilySpec {
    name: "symbols",
    schema: 3,
};

fn open(dir: &Path) -> IndexStore {
    IndexStore::open(dir, &Options::default())
}

fn put(store: &IndexStore, family: &FamilySpec, pairs: &[(&str, &str)]) {
    let mut batch = Batch::new();
    for (k, v) in pairs {
        batch.put(k.as_bytes(), v.as_bytes()).unwrap();
    }
    store.write(family, &batch).unwrap();
}

fn get(store: &IndexStore, family: &FamilySpec, key: &str) -> Option<String> {
    store
        .read(family)
        .unwrap()
        .get(key.as_bytes())
        .unwrap()
        .map(|v| String::from_utf8(v).unwrap())
}

#[test]
fn batches_snapshots_and_prefixes() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    assert_eq!(store.mode(), &Mode::Writer);
    assert!(store.take_notices().is_empty(), "a new store says nothing");
    put(
        &store,
        &FILES,
        &[("src/a.rs", "1"), ("src/b.rs", "2"), ("tests/t.rs", "3")],
    );
    let before = store.read(&FILES).unwrap();
    let mut batch = Batch::new();
    batch.delete(b"src/a.rs").unwrap();
    batch.put(b"src/c.rs", b"4").unwrap();
    store.write(&FILES, &batch).unwrap();
    // The snapshot taken before still sees the old state.
    assert_eq!(before.get(b"src/a.rs").unwrap(), Some(b"1".to_vec()));
    assert_eq!(before.len().unwrap(), 3);
    let now = store.read(&FILES).unwrap();
    assert_eq!(now.get(b"src/a.rs").unwrap(), None);
    let (src, more) = now.prefix(b"src/", 10).unwrap();
    assert_eq!(
        src.iter().map(|(k, _)| k.as_slice()).collect::<Vec<_>>(),
        [b"src/b.rs".as_slice(), b"src/c.rs"]
    );
    assert!(!more);
    let (one, more) = now.prefix(b"src/", 1).unwrap();
    assert_eq!(one.len(), 1);
    assert!(more);
    // Visiting streams the same entries and can stop early.
    let mut seen = Vec::new();
    let stopped = now
        .visit_prefix(b"src/", &mut |k, v| {
            seen.push((k.to_vec(), v.to_vec()));
            true
        })
        .unwrap();
    assert!(!stopped);
    assert_eq!(seen, src);
    let mut count = 0;
    assert!(
        now.visit_prefix(b"", &mut |_, _| {
            count += 1;
            false
        })
        .unwrap()
    );
    assert_eq!(count, 1);
    // A replacing batch empties the family first.
    let mut batch = Batch::replacing();
    batch.put(b"only", b"x").unwrap();
    store.write(&FILES, &batch).unwrap();
    assert_eq!(store.read(&FILES).unwrap().len().unwrap(), 1);
    // A family never written reads empty.
    assert!(store.read(&SYMBOLS).unwrap().is_empty().unwrap());
}

#[test]
fn batches_and_names_are_bounded() {
    let mut batch = Batch::new();
    assert_eq!(batch.put(b"", b"v"), Err(StoreError::Limit("key size")));
    assert_eq!(
        batch.put(&vec![b'k'; MAX_KEY_BYTES + 1], b"v"),
        Err(StoreError::Limit("key size"))
    );
    assert_eq!(
        batch.put(b"k", &vec![0; MAX_VALUE_BYTES + 1]),
        Err(StoreError::Limit("value size"))
    );
    let value = vec![0u8; MAX_VALUE_BYTES];
    let mut filled = 0;
    let err = loop {
        match batch.put(format!("k{filled}").as_bytes(), &value) {
            Ok(()) => filled += 1,
            Err(e) => break e,
        }
    };
    assert_eq!(err, StoreError::Limit("bytes in one batch"));
    assert!(filled < 64);
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let bad = FamilySpec {
        name: "Bad Name",
        schema: 1,
    };
    assert!(matches!(store.read(&bad), Err(StoreError::Invalid(_))));
}

#[test]
fn a_family_of_another_schema_is_rebuilt_alone() {
    let dir = tempfile::tempdir().unwrap();
    {
        let store = open(dir.path());
        put(&store, &FILES, &[("a", "1")]);
        put(&store, &SYMBOLS, &[("Cart", "x")]);
    }
    let store = open(dir.path());
    let symbols_v4 = FamilySpec {
        name: "symbols",
        schema: 4,
    };
    assert_eq!(get(&store, &symbols_v4, "Cart"), None);
    assert_eq!(
        store.take_notices(),
        [StoreNotice::FamilyReset {
            family: "symbols".into(),
            reason: "schema 3 replaced by 4".into()
        }]
    );
    assert_eq!(get(&store, &FILES, "a").as_deref(), Some("1"), "kept");
    put(&store, &symbols_v4, &[("Cart", "y")]);
    drop(store);
    // The new version is now the stored one.
    let store = open(dir.path());
    assert_eq!(get(&store, &symbols_v4, "Cart").as_deref(), Some("y"));
    assert!(store.take_notices().is_empty());
}

#[test]
fn reset_clear_and_size() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    put(&store, &FILES, &[("a", "1"), ("b", "2")]);
    put(&store, &SYMBOLS, &[("c", "3")]);
    let size = store.size();
    assert!(size.file_bytes > 0);
    assert_eq!(
        size.families,
        [("files".to_owned(), 2), ("symbols".to_owned(), 1)]
    );
    store.reset(&FILES).unwrap();
    assert_eq!(get(&store, &FILES, "a"), None);
    assert_eq!(get(&store, &SYMBOLS, "c").as_deref(), Some("3"));
    store.clear().unwrap();
    assert_eq!(get(&store, &SYMBOLS, "c"), None);
    assert!(store.size().families.is_empty());
    // Still usable after a clear.
    put(&store, &FILES, &[("a", "again")]);
    assert_eq!(get(&store, &FILES, "a").as_deref(), Some("again"));
}

#[cfg(unix)]
#[test]
fn the_store_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let base = tempfile::tempdir().unwrap();
    let dir = store_dir(base.path(), &[PathBuf::from("/work/shop")]);
    let store = open(&dir);
    drop(store);
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&dir.join(STORE_FILE)), 0o600);
}

#[test]
fn stores_are_keyed_listed_and_deleted() {
    let base = tempfile::tempdir().unwrap();
    let shop = vec![PathBuf::from("/work/shop"), PathBuf::from("/work/lib")];
    let same = vec![PathBuf::from("/work/lib"), PathBuf::from("/work/shop")];
    let other = vec![PathBuf::from("/work/other")];
    let dir = store_dir(base.path(), &shop);
    assert_eq!(
        dir,
        store_dir(base.path(), &same),
        "root order does not matter"
    );
    assert_ne!(dir, store_dir(base.path(), &other));
    assert!(dir.starts_with(stores_dir(base.path())));
    assert!(
        !dir.to_string_lossy().contains("shop"),
        "no path in the name"
    );
    let store = open(&dir);
    record_roots(&dir, &shop).unwrap();
    put(&store, &FILES, &[("a", "1")]);
    let listed = list_stores(base.path());
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].roots, shop);
    assert!(listed[0].bytes > 0);
    drop(store);
    delete_store(&dir).unwrap();
    assert!(list_stores(base.path()).is_empty());
    delete_store(&dir).unwrap();
}

/// Overwrite part of the file, or cut it short, after a clean or an unclean
/// close: the store opens, never panics, and ends up usable, with the
/// damage reported.
#[test]
fn damaged_and_truncated_stores_are_replaced_or_reset() {
    for (case, unclean) in [
        ("garbage", false),
        ("garbage", true),
        ("truncate", false),
        ("truncate", true),
        ("empty", false),
        ("header", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        {
            let store = open(dir.path());
            for i in 0..20 {
                let pairs: Vec<(String, String)> = (0..200)
                    .map(|j| (format!("k{i:03}{j:04}"), "v".repeat(100)))
                    .collect();
                let mut batch = Batch::new();
                for (k, v) in &pairs {
                    batch.put(k.as_bytes(), v.as_bytes()).unwrap();
                }
                store.write(&FILES, &batch).unwrap();
            }
        }
        let path = dir.path().join(STORE_FILE);
        let len = fs::metadata(&path).unwrap().len();
        let mut file = OpenOptions::new().write(true).open(&path).unwrap();
        match case {
            "garbage" => {
                for at in [len / 3, len / 2, 2 * len / 3] {
                    file.seek(SeekFrom::Start(at)).unwrap();
                    file.write_all(&[0xa5; 4096]).unwrap();
                }
            }
            "truncate" => file.set_len(len / 2).unwrap(),
            "empty" => file.set_len(0).unwrap(),
            "header" => {
                file.seek(SeekFrom::Start(0)).unwrap();
                file.write_all(&[0xff; 512]).unwrap();
            }
            _ => unreachable!(),
        }
        drop(file);
        if unclean {
            fs::remove_file(dir.path().join(CLEAN_MARKER)).unwrap();
        }
        let store = open(dir.path());
        assert_eq!(store.mode(), &Mode::Writer, "{case}");
        // Read everything; damage shows as a reset family, not a panic.
        let mut damaged = false;
        match store.read(&FILES) {
            Ok(snap) => {
                for i in 0..20 {
                    match snap.prefix(format!("k{i:03}").as_bytes(), 1000) {
                        Ok(_) => {}
                        Err(_) => damaged = true,
                    }
                }
            }
            Err(_) => damaged = true,
        }
        let notices = store.take_notices();
        let reported = notices.iter().any(|n| {
            matches!(
                n,
                StoreNotice::Replaced(_) | StoreNotice::FamilyReset { .. } | StoreNotice::Checked
            )
        });
        assert!(reported || !damaged, "{case} {unclean}: {notices:?}");
        // Whatever happened, the store takes new writes and reads them.
        if damaged {
            let _ = store.reset(&FILES);
        }
        put(&store, &FILES, &[("after", "ok")]);
        assert_eq!(
            get(&store, &FILES, "after").as_deref(),
            Some("ok"),
            "{case}"
        );
    }
}

#[test]
fn a_store_of_another_layout_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    {
        let db = redb::Database::create(dir.path().join(STORE_FILE)).unwrap();
        let tx = db.begin_write().unwrap();
        {
            let mut meta = tx
                .open_table(redb::TableDefinition::<&str, u32>::new("sorite.meta"))
                .unwrap();
            meta.insert("layout", 99).unwrap();
        }
        tx.commit().unwrap();
    }
    fs::File::create(dir.path().join(CLEAN_MARKER)).unwrap();
    let store = open(dir.path());
    assert_eq!(store.mode(), &Mode::Writer);
    assert!(matches!(
        store.take_notices().as_slice(),
        [StoreNotice::Replaced(why)] if why.contains("layout 99")
    ));
    put(&store, &FILES, &[("a", "1")]);
}

#[test]
fn an_unusable_folder_runs_in_memory() {
    let base = tempfile::tempdir().unwrap();
    let file = base.path().join("not-a-folder");
    fs::write(&file, "x").unwrap();
    let store = open(&file.join("index"));
    assert!(matches!(store.mode(), Mode::Memory(_)));
    assert!(matches!(
        store.take_notices().as_slice(),
        [StoreNotice::NotPersistent(_)]
    ));
    put(&store, &FILES, &[("a", "1")]);
    assert_eq!(get(&store, &FILES, "a").as_deref(), Some("1"));
    assert_eq!(store.dir(), None);
}

#[cfg(unix)]
#[test]
fn a_read_only_cache_folder_runs_in_memory() {
    use std::os::unix::fs::PermissionsExt;
    let base = tempfile::tempdir().unwrap();
    let ro = base.path().join("ro");
    fs::create_dir(&ro).unwrap();
    fs::set_permissions(&ro, fs::Permissions::from_mode(0o500)).unwrap();
    // Root ignores permissions; then there is nothing to test here.
    let probe = fs::write(ro.join("probe"), "x");
    if probe.is_ok() {
        eprintln!("skipped: permissions are not enforced for this user");
        return;
    }
    let store = open(&ro.join("index"));
    assert!(matches!(store.mode(), Mode::Memory(_)));
    fs::set_permissions(&ro, fs::Permissions::from_mode(0o700)).unwrap();
}

/// A backend that fails writes once `budget` bytes would be exceeded, like
/// a full disk.
#[derive(Debug)]
struct FullDisk {
    inner: redb::backends::FileBackend,
    budget: u64,
    written: AtomicU64,
}

impl redb::StorageBackend for FullDisk {
    fn len(&self) -> Result<u64, redb::BackendError> {
        self.inner.len()
    }
    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), redb::BackendError> {
        self.inner.read(offset, out)
    }
    fn set_len(&self, len: u64) -> Result<(), redb::BackendError> {
        if len > self.budget {
            return Err(redb::BackendError::Io(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "no space left on device",
            )));
        }
        self.inner.set_len(len)
    }
    fn sync_data(&self) -> Result<(), redb::BackendError> {
        self.inner.sync_data()
    }
    fn write(&self, offset: u64, data: &[u8]) -> Result<(), redb::BackendError> {
        let total = self.written.fetch_add(data.len() as u64, Ordering::SeqCst);
        if total + data.len() as u64 > self.budget || offset + data.len() as u64 > self.budget {
            return Err(redb::BackendError::Io(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "no space left on device",
            )));
        }
        self.inner.write(offset, data)
    }
}

#[test]
fn a_full_disk_refuses_the_batch_and_keeps_earlier_commits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("full.redb");
    let file = || {
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .unwrap()
    };
    {
        let store = IndexStore::on_backend(
            FullDisk {
                inner: redb::backends::FileBackend::new(file()),
                budget: 4 * 1024 * 1024,
                written: AtomicU64::new(0),
            },
            &Options::default(),
        );
        assert_eq!(store.mode(), &Mode::Writer);
        put(&store, &FILES, &[("kept", "yes")]);
        let mut big = Batch::new();
        for i in 0..400 {
            big.put(format!("big{i}").as_bytes(), &[7u8; 16 * 1024])
                .unwrap();
        }
        let err = store.write(&FILES, &big).unwrap_err();
        assert_eq!(err, StoreError::Full);
        // The engine takes nothing more until the store is opened again.
        assert!(store.write(&FILES, &Batch::replacing()).is_err());
    }
    // Reopened with room: the earlier commit is there, the failed batch is
    // not.
    let store = IndexStore::on_backend(
        redb::backends::FileBackend::new(file()),
        &Options::default(),
    );
    assert_eq!(store.mode(), &Mode::Writer);
    assert_eq!(get(&store, &FILES, "kept").as_deref(), Some("yes"));
    assert_eq!(get(&store, &FILES, "big0"), None);
}

// --- Other processes ---------------------------------------------------------

const CHILD_ENV: &str = "SORITE_INDEX_STORE_CHILD";

/// Run as a child: `write:<dir>` writes batches until killed; `hold:<dir>`
/// writes one batch and waits.
#[test]
fn child_process() {
    let Ok(role) = std::env::var(CHILD_ENV) else {
        return;
    };
    let (what, dir) = role.split_once(':').unwrap();
    let store = open(Path::new(dir));
    let marker = |s: &IndexStore| {
        s.read(&FILES)
            .unwrap()
            .get(b"m")
            .unwrap()
            .map_or(0, |v| u64::from_le_bytes(v.try_into().unwrap()))
    };
    let start = marker(&store);
    match what {
        "write" => {
            println!("ready {start}");
            std::io::stdout().flush().unwrap();
            // Bounded, and stops once the parent is gone (its pipe closes),
            // so a failed test never fills the disk.
            for i in start + 1..start + 2000 {
                if i % 50 == 0 && writeln!(std::io::stdout(), "batch {i}").is_err() {
                    return;
                }
                let mut batch = Batch::new();
                for j in 0..200u32 {
                    batch
                        .put(
                            format!("c{i:010}{j:04}").as_bytes(),
                            &[(i % 251) as u8; 300],
                        )
                        .unwrap();
                }
                batch.put(b"m", &i.to_le_bytes()).unwrap();
                store.write(&FILES, &batch).unwrap();
            }
        }
        "hold" => {
            put(&store, &FILES, &[("held", "by the child")]);
            println!("ready {:?}", store.mode());
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(60));
        }
        _ => unreachable!(),
    }
}

fn spawn(role: &str, dir: &Path) -> (std::process::Child, String) {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "child_process",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CHILD_ENV, format!("{role}:{}", dir.display()))
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    loop {
        line.clear();
        assert!(reader.read_line(&mut line).unwrap() > 0, "the child ended");
        // The harness prints the test name on the same line first.
        if let Some(at) = line.find("ready ") {
            line = line[at..].to_owned();
            break;
        }
    }
    // Keep reading so the child never blocks on a full pipe.
    std::thread::spawn(move || std::io::copy(&mut reader, &mut std::io::sink()));
    (child, line.trim().to_owned())
}

/// Kill a writer at random moments: every reopen sees whole batches only.
#[test]
fn a_writer_killed_at_any_moment_leaves_whole_batches() {
    let dir = tempfile::tempdir().unwrap();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut last = 0;
    let mut checked = 0;
    for _ in 0..12 {
        let (mut child, _) = spawn("write", dir.path());
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        std::thread::sleep(Duration::from_millis(30 + seed % 250));
        child.kill().unwrap();
        child.wait().unwrap();
        let store = open(dir.path());
        assert_eq!(store.mode(), &Mode::Writer);
        let notices = store.take_notices();
        assert!(
            notices.iter().all(|n| matches!(n, StoreNotice::Checked)),
            "{notices:?}"
        );
        checked += usize::from(notices.contains(&StoreNotice::Checked));
        let snap = store.read(&FILES).unwrap();
        let m = snap
            .get(b"m")
            .unwrap()
            .map_or(0, |v| u64::from_le_bytes(v.try_into().unwrap()));
        assert!(m >= last, "committed batches never disappear");
        for i in [m.saturating_sub(1), m].into_iter().filter(|i| *i > 0) {
            let (rows, _) = snap.prefix(format!("c{i:010}").as_bytes(), 1000).unwrap();
            assert_eq!(rows.len(), 200, "batch {i} is whole");
        }
        let (next, _) = snap
            .prefix(format!("c{:010}", m + 1).as_bytes(), 10)
            .unwrap();
        assert!(next.is_empty(), "no part of batch {} is kept", m + 1);
        last = m;
    }
    assert!(last > 0, "the children committed something");
    assert!(checked > 0, "an unclean close is checked on open");
}

/// A second process reads while the first writes; it never writes.
#[test]
fn a_second_process_reads_the_writers_store() {
    let dir = tempfile::tempdir().unwrap();
    let (mut child, ready) = spawn("hold", dir.path());
    assert_eq!(ready, "ready Writer");
    let store = open(dir.path());
    assert_eq!(store.mode(), &Mode::Reader);
    assert_eq!(store.take_notices(), [StoreNotice::ReadOnly]);
    assert_eq!(get(&store, &FILES, "held").as_deref(), Some("by the child"));
    let mut batch = Batch::new();
    batch.put(b"x", b"y").unwrap();
    assert_eq!(store.write(&FILES, &batch), Err(StoreError::ReadOnly));
    assert_eq!(store.clear(), Err(StoreError::ReadOnly));
    assert_eq!(delete_store(dir.path()), Err(StoreError::InUse));
    drop(store);
    child.kill().unwrap();
    child.wait().unwrap();
    // The writer is gone: the next process writes.
    let store = open(dir.path());
    assert_eq!(store.mode(), &Mode::Writer);
    assert_eq!(get(&store, &FILES, "held").as_deref(), Some("by the child"));
}

#[test]
fn snapshots_can_be_shared_between_threads() {
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(open(dir.path()));
    put(&store, &FILES, &[("a", "1")]);
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let store = Arc::clone(&store);
            std::thread::spawn(move || {
                for _ in 0..100 {
                    assert!(store.read(&FILES).unwrap().get(b"a").unwrap().is_some());
                }
            })
        })
        .collect();
    for i in 0..50 {
        put(&store, &FILES, &[(&format!("w{i}"), "x")]);
    }
    for r in readers {
        r.join().unwrap();
    }
    assert_eq!(store.read(&FILES).unwrap().len().unwrap(), 51);
}

/// A family owner written against the engine-neutral traits only.
fn count_with<S: ide_index_store::FamilyStore>(store: &S, family: &FamilySpec) -> u64 {
    use ide_index_store::FamilySnapshot;
    let mut batch = Batch::new();
    batch.put(b"a", b"1").unwrap();
    batch.put(b"b", b"2").unwrap();
    store.write(family, &batch).unwrap();
    store.read(family).unwrap().len().unwrap()
}

#[test]
fn owners_need_only_the_engine_neutral_traits() {
    let store = IndexStore::in_memory("test", &Options::default());
    let family = FamilySpec {
        name: "neutral",
        schema: 1,
    };
    assert_eq!(count_with(&store, &family), 2);
}

/// P4H-009: many small writes leave free pages behind, and closing the
/// store keeps them. The next session gives them back before anyone reads.
#[test]
fn a_store_full_of_free_pages_shrinks_when_it_is_opened() {
    const WORDS: FamilySpec = FamilySpec {
        name: "test.words",
        schema: 1,
    };
    let key = |n: u32| n.wrapping_mul(2_654_435_761).to_be_bytes();
    let value = |n: u32| vec![n as u8; 40 + (n % 400) as usize];
    let dir = tempfile::tempdir().unwrap();
    let size = || {
        let file = dir.path().join(STORE_FILE);
        std::fs::metadata(file).unwrap().len()
    };
    let store = open(dir.path());
    for part in 0..100u32 {
        let mut batch = Batch::new();
        for n in part * 1000..(part + 1) * 1000 {
            batch.put(&key(n), &value(n)).unwrap();
        }
        store.write(&WORDS, &batch).unwrap();
    }
    for part in 0..90u32 {
        let mut batch = Batch::new();
        for n in part * 1000..(part + 1) * 1000 {
            batch.delete(&key(n)).unwrap();
        }
        store.write(&WORDS, &batch).unwrap();
    }
    drop(store);
    let grown = size();

    let store = open(dir.path());
    assert!(store.take_notices().is_empty());
    let snap = store.read(&WORDS).unwrap();
    assert_eq!(snap.len().unwrap(), 10_000);
    for n in 90_000..100_000u32 {
        assert_eq!(snap.get(&key(n)).unwrap().unwrap(), value(n));
    }
    drop(snap);
    put(&store, &FILES, &[("after", "written")]);
    drop(store);
    let shrunk = size();
    assert!(shrunk * 3 < grown * 2, "{grown} bytes, then {shrunk}");

    // Nothing is left to do the next time.
    drop(open(dir.path()));
    assert_eq!(size(), shrunk);
}

/// Asked for, free pages go back at once, and each family's share is told.
#[test]
fn a_store_gives_its_free_pages_back_when_asked() {
    const WORDS: FamilySpec = FamilySpec {
        name: "test.words",
        schema: 1,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut store = open(dir.path());
    let mut batch = Batch::new();
    for n in 0..20_000u32 {
        batch.put(&n.to_be_bytes(), &[7; 200]).unwrap();
    }
    store.write(&WORDS, &batch).unwrap();
    put(&store, &FILES, &[("kept", "yes")]);
    let share = |store: &IndexStore, family: &str| {
        let all = store.family_bytes().unwrap();
        all.iter().find(|(name, _)| name == family).map(|f| f.1)
    };
    let words = share(&store, "test.words").unwrap();
    assert!(words > 4_000_000, "{words}");
    assert!(share(&store, FILES.name).unwrap() < 10_000);

    store.reset(&WORDS).unwrap();
    let snap = store.read(&FILES).unwrap();
    assert!(store.compact().is_err(), "someone reads");
    drop(snap);
    let freed = store.compact().unwrap();
    assert!(freed > 3_000_000, "{freed}");
    assert_eq!(share(&store, "test.words"), None);
    assert_eq!(get(&store, &FILES, "kept").as_deref(), Some("yes"));
}

/// Indexes of folders nobody opens any more do not pile up.
#[test]
fn stores_unused_for_long_are_deleted() {
    let base = tempfile::tempdir().unwrap();
    let old = SystemTime::now() - UNUSED_AFTER - Duration::from_secs(3600);
    let store = |name: &str, unused: bool| {
        let roots = [PathBuf::from(name)];
        let dir = store_dir(base.path(), &roots);
        let open = IndexStore::open(&dir, &Options::default());
        record_roots(&dir, &roots).unwrap();
        if unused {
            let file = fs::File::options()
                .write(true)
                .open(dir.join(ROOTS_FILE))
                .unwrap();
            file.set_modified(old).unwrap();
        }
        (dir, open)
    };
    let (mine, _mine) = store("/mine", true);
    let (recent, closed) = store("/recent", false);
    drop(closed);
    let (left, closed) = store("/left", true);
    drop(closed);
    // Open in another window since it was marked.
    let (other, _other) = store("/other", true);
    // Not a store Sorite listed: no roots file.
    let foreign = stores_dir(base.path()).join("notes");
    fs::create_dir_all(&foreign).unwrap();

    assert_eq!(delete_unused(base.path(), &mine, SystemTime::now()), 1);
    assert!(!left.exists());
    for kept in [&mine, &recent, &other, &foreign] {
        assert!(kept.exists(), "{}", kept.display());
    }
}
