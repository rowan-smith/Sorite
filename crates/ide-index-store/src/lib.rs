//! The persistent index store (P4-003, ADR 0100).
//!
//! One store per workspace, under the user's cache folder and never inside
//! the workspace. A store holds named **families** (one per index kind,
//! such as file names or symbols), each with its own schema version. A
//! family whose version does not match, or whose data is found damaged, is
//! discarded alone and reported, so its owner rebuilds it; the other
//! families are kept.
//!
//! - **Writes** are batches: all of a batch or none of it, bounded in
//!   operations and bytes.
//! - **Reads** are snapshots: a [`Snapshot`] sees one committed state while
//!   writes go on.
//! - **One writer.** The first process to open a workspace's store writes;
//!   others open it read-only and follow its commits ([`Mode::Reader`]).
//! - **Never fatal.** When the folder cannot be used (read-only, a file
//!   system without byte-range locks, a damaged store that cannot be
//!   replaced), the store runs in memory for the session
//!   ([`Mode::Memory`]) and says why.
//! - **Recovery.** A store that was not closed cleanly is checked on open;
//!   one that cannot be opened is replaced with an empty one.
//!
//! The engine is behind this API only; nothing outside the crate names it.
//! Opening reads no index data, so it is cheap, but it touches the disk:
//! callers open stores off the UI thread and only when an index is needed.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use redb::{ReadableDatabase, ReadableTable, ReadableTableMetadata, TableDefinition, TableHandle};
use sha2::{Digest, Sha256};

/// The store file in a workspace's folder.
pub const STORE_FILE: &str = "index.redb";
/// Present while no writer has the store open: its absence on open means
/// the last writer did not close cleanly, so the store is checked.
pub const CLEAN_MARKER: &str = "closed-cleanly";
/// The workspace's root folders, one per line, for listing stores.
pub const ROOTS_FILE: &str = "roots.txt";
/// The layout version of the whole store; a store of another layout is
/// replaced.
pub const STORE_LAYOUT: u32 = 1;
/// Default engine page cache (ADR 0100, P4H-011: 16 MiB made a symbol
/// search 4 ms shorter and kept 10 to 18 MiB more; the system keeps the file's
/// pages as well).
pub const DEFAULT_CACHE_BYTES: usize = 4 * 1024 * 1024;
/// Most operations in one batch.
pub const MAX_BATCH_OPS: usize = 200_000;
/// Most key and value bytes in one batch.
pub const MAX_BATCH_BYTES: usize = 64 * 1024 * 1024;
/// Longest key.
pub const MAX_KEY_BYTES: usize = 4 * 1024;
/// Longest value.
pub const MAX_VALUE_BYTES: usize = 1024 * 1024;
/// Most entries one prefix read returns.
pub const MAX_PREFIX_ENTRIES: usize = 100_000;
/// Longest family name.
pub const MAX_FAMILY_NAME: usize = 64;

const META: TableDefinition<&str, u32> = TableDefinition::new("sorite.meta");
const LAYOUT_KEY: &str = "layout";
const FAMILY_PREFIX: &str = "family.";

/// One index kind and the schema version its owner writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FamilySpec {
    /// Lowercase ASCII letters, digits, `.`, `-` and `_`, at most 64 bytes.
    pub name: &'static str,
    pub schema: u32,
}

impl FamilySpec {
    fn check(&self) -> Result<(), StoreError> {
        let ok = !self.name.is_empty()
            && self.name.len() <= MAX_FAMILY_NAME
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        if ok {
            Ok(())
        } else {
            Err(StoreError::Invalid(
                "a family name is lowercase ASCII of at most 64 bytes",
            ))
        }
    }

    fn table(&self) -> String {
        format!("{FAMILY_PREFIX}{}", self.name)
    }
}

/// How this process holds the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mode {
    /// This process writes.
    Writer,
    /// Another process writes; this one reads its commits and cannot
    /// write.
    Reader,
    /// Nothing is kept after the session; the text says why.
    Memory(String),
}

/// Something the person should be told about the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreNotice {
    /// The store was not closed cleanly and was checked on open.
    Checked,
    /// The store could not be used and was replaced with an empty one.
    Replaced(String),
    /// A family was discarded; its owner rebuilds it.
    FamilyReset { family: String, reason: String },
    /// The store runs in memory for this session.
    NotPersistent(String),
    /// Another window writes this workspace's store; this one only reads.
    ReadOnly,
}

impl fmt::Display for StoreNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Checked => f.write_str("The index was not closed cleanly and was checked."),
            Self::Replaced(why) => write!(f, "The index was damaged and is rebuilt ({why})."),
            Self::FamilyReset { family, reason } => {
                write!(f, "The {family} index is rebuilt ({reason}).")
            }
            Self::NotPersistent(why) => {
                write!(f, "Indexes are kept in memory for this session ({why}).")
            }
            Self::ReadOnly => {
                f.write_str("Another window keeps this workspace's index; this window reads it.")
            }
        }
    }
}

/// Why a store operation did not happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// This process is a reader.
    ReadOnly,
    /// A bound was reached (named).
    Limit(&'static str),
    Invalid(&'static str),
    /// The family's data was damaged; it was discarded and must be rebuilt.
    Damaged(String),
    /// The disk refused the write (full, removed, permissions); nothing of
    /// the batch was kept.
    Io(String),
    /// The disk has no room for the write; nothing of the batch was kept.
    /// The engine refuses everything after it until the store is opened
    /// again, as it does after [`StoreError::Io`].
    Full,
    /// The family has not been written since it was created or reset, or
    /// this reader cannot see it yet.
    Missing,
    /// Another process (another window) has the store open.
    InUse,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ReadOnly => f.write_str("another window writes this index"),
            Self::Limit(what) => write!(f, "too large: {what}"),
            Self::Invalid(why) => f.write_str(why),
            Self::Damaged(why) => write!(f, "the index was damaged and is rebuilt ({why})"),
            Self::Io(why) => write!(f, "the index could not be written ({why})"),
            Self::Full => f.write_str("the disk is full"),
            Self::Missing => f.write_str("the index has not been built"),
            Self::InUse => f.write_str("another window is using this index"),
        }
    }
}

impl std::error::Error for StoreError {}

/// A write: puts and deletes applied together.
#[derive(Debug, Default, Clone)]
pub struct Batch {
    ops: Vec<(Vec<u8>, Option<Vec<u8>>)>,
    bytes: usize,
    /// Remove every entry of the family first.
    clear: bool,
}

impl Batch {
    pub fn new() -> Self {
        Self::default()
    }

    /// Replace the family's contents with this batch's puts.
    pub fn replacing() -> Self {
        Self {
            clear: true,
            ..Self::default()
        }
    }

    pub fn put(&mut self, key: &[u8], value: &[u8]) -> Result<(), StoreError> {
        if key.is_empty() || key.len() > MAX_KEY_BYTES {
            return Err(StoreError::Limit("key size"));
        }
        if value.len() > MAX_VALUE_BYTES {
            return Err(StoreError::Limit("value size"));
        }
        self.reserve(key.len() + value.len())?;
        self.ops.push((key.to_vec(), Some(value.to_vec())));
        Ok(())
    }

    pub fn delete(&mut self, key: &[u8]) -> Result<(), StoreError> {
        if key.is_empty() || key.len() > MAX_KEY_BYTES {
            return Err(StoreError::Limit("key size"));
        }
        self.reserve(key.len())?;
        self.ops.push((key.to_vec(), None));
        Ok(())
    }

    fn reserve(&mut self, bytes: usize) -> Result<(), StoreError> {
        if self.ops.len() >= MAX_BATCH_OPS {
            return Err(StoreError::Limit("operations in one batch"));
        }
        if self.bytes + bytes > MAX_BATCH_BYTES {
            return Err(StoreError::Limit("bytes in one batch"));
        }
        self.bytes += bytes;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.ops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty() && !self.clear
    }
}

/// How the store's folder is used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Engine page cache budget.
    pub cache_bytes: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            cache_bytes: DEFAULT_CACHE_BYTES,
        }
    }
}

enum Db {
    Writer(redb::Database),
    Reader(redb::ReadOnlyDatabase),
}

impl fmt::Debug for Db {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Db::Writer(_) => "Writer",
            Db::Reader(_) => "Reader",
        })
    }
}

/// One workspace's index store.
#[derive(Debug)]
pub struct IndexStore {
    db: Db,
    mode: Mode,
    dir: Option<PathBuf>,
    /// Families checked against their spec in this session.
    checked: Mutex<BTreeMap<&'static str, u32>>,
    /// Notices not yet taken.
    notices: Mutex<Vec<StoreNotice>>,
}

/// Run an engine call; a panic inside it (data changed behind the
/// engine's back after the open-time check) becomes [`StoreError::Damaged`].
fn guarded<T>(f: impl FnOnce() -> Result<T, StoreError>) -> Result<T, StoreError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| {
        Err(StoreError::Damaged(
            "the index file changed while it was open".into(),
        ))
    })
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// An engine error: a full disk (or a used-up quota) is told apart.
fn refused(err: &redb::Error) -> StoreError {
    use std::io::ErrorKind::{QuotaExceeded, StorageFull};
    match err {
        redb::Error::Io(e) if matches!(e.kind(), StorageFull | QuotaExceeded) => StoreError::Full,
        other => StoreError::Io(describe(other)),
    }
}

fn describe(err: impl fmt::Display) -> String {
    let text = err.to_string();
    let mut cut: String = text.chars().take(200).collect();
    if cut.len() < text.len() {
        cut.push('…');
    }
    cut
}

impl IndexStore {
    /// Open the store in `dir`, creating it when absent. Never fails: when
    /// the folder cannot be used, the store runs in memory and
    /// [`IndexStore::take_notices`] says why.
    pub fn open(dir: &Path, options: &Options) -> Self {
        let mut notices = Vec::new();
        let (db, mode, dir) = match Self::open_on_disk(dir, options, &mut notices) {
            Ok((db, mode)) => (db, mode, Some(dir.to_path_buf())),
            Err(why) => {
                notices.push(StoreNotice::NotPersistent(why.clone()));
                (Self::memory_db(options), Mode::Memory(why), None)
            }
        };
        let store = Self {
            db,
            mode,
            dir,
            checked: Mutex::new(BTreeMap::new()),
            notices: Mutex::new(notices),
        };
        if store.mode == Mode::Reader {
            locked(&store.notices).push(StoreNotice::ReadOnly);
        }
        store
    }

    /// A store kept in memory only, for `reason`.
    pub fn in_memory(reason: &str, options: &Options) -> Self {
        Self {
            db: Self::memory_db(options),
            mode: Mode::Memory(reason.to_owned()),
            dir: None,
            checked: Mutex::new(BTreeMap::new()),
            notices: Mutex::new(Vec::new()),
        }
    }

    /// A store on a disk that has room for `bytes` only (tests).
    #[doc(hidden)]
    pub fn with_room(bytes: u64, options: &Options) -> Self {
        let disk = SmallDisk(redb::backends::InMemoryBackend::new(), bytes);
        Self::on_backend(disk, options)
    }

    /// Open on a caller-supplied engine backend (tests: full disks and
    /// failing writes). Runs in memory if the backend cannot be opened.
    #[doc(hidden)]
    pub fn on_backend(backend: impl redb::StorageBackend, options: &Options) -> Self {
        let db = redb::Database::builder()
            .set_cache_size(options.cache_bytes)
            .create_with_backend(backend);
        match db {
            Ok(db) => {
                let _ = ensure_layout(&db);
                Self {
                    db: Db::Writer(db),
                    mode: Mode::Writer,
                    dir: None,
                    checked: Mutex::new(BTreeMap::new()),
                    notices: Mutex::new(Vec::new()),
                }
            }
            Err(e) => Self::in_memory(&describe(e), options),
        }
    }

    fn memory_db(options: &Options) -> Db {
        let db = redb::Database::builder()
            .set_cache_size(options.cache_bytes)
            .create_with_backend(redb::backends::InMemoryBackend::new())
            .expect("an in-memory database always opens");
        Db::Writer(db)
    }

    fn open_on_disk(
        dir: &Path,
        options: &Options,
        notices: &mut Vec<StoreNotice>,
    ) -> Result<(Db, Mode), String> {
        create_private_dir(dir)
            .map_err(|e| format!("the cache folder cannot be used: {}", describe(e)))?;
        let path = dir.join(STORE_FILE);
        let marker = dir.join(CLEAN_MARKER);
        let existed = path.exists();
        let unclean = existed && !marker.exists();
        let builder = || {
            let mut b = redb::Database::builder();
            b.set_cache_size(options.cache_bytes)
                .set_concurrency_mode(redb::ConcurrencyMode::SingleWriter);
            b
        };
        let attempt = |check: bool| {
            let mut b = builder();
            b.set_check_integrity_on_open(check);
            b.create(&path)
        };
        // Every open checks every page's checksum: a file changed behind
        // the engine's back would otherwise be trusted, and reading it can
        // panic. Measured at 6 to 70 ms for 6 to 136 MiB (ADR 0100).
        let opened = match attempt(true) {
            Ok(db) => Ok(db),
            Err(redb::DatabaseError::DatabaseAlreadyOpen) => {
                // Another process writes: follow it.
                let mut b = builder();
                b.set_check_integrity_on_open(true);
                return b
                    .open_read_only(&path)
                    .map(|db| (Db::Reader(db), Mode::Reader))
                    .map_err(|e| format!("another window holds the index: {}", describe(e)));
            }
            Err(redb::DatabaseError::Storage(redb::StorageError::Io(e)))
                if e.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                return Err(format!("the cache folder is read-only: {}", describe(e)));
            }
            Err(e) if lock_unsupported(&e) => {
                return Err(format!(
                    "the cache folder's file system cannot lock files (a network folder?): {}",
                    describe(e)
                ));
            }
            Err(e) => Err(e),
        };
        let db = match opened {
            Ok(mut db) => {
                if unclean {
                    notices.push(StoreNotice::Checked);
                }
                if existed {
                    compact(&mut db, &path);
                }
                db
            }
            Err(e) => {
                // Damaged beyond repair, or another layout: start again.
                let why = describe(&e);
                fs::remove_file(&path)
                    .map_err(|e| format!("a damaged index cannot be removed: {}", describe(e)))?;
                notices.push(StoreNotice::Replaced(why));
                attempt(false)
                    .map_err(|e| format!("the index cannot be created: {}", describe(e)))?
            }
        };
        set_private_file(&path);
        // Writing now: the marker comes back when this writer closes.
        if marker.exists() {
            fs::remove_file(&marker)
                .map_err(|e| format!("the cache folder cannot be written: {}", describe(e)))?;
        }
        match ensure_layout(&db) {
            Ok(()) => Ok((Db::Writer(db), Mode::Writer)),
            Err(why) => {
                drop(db);
                fs::remove_file(&path)
                    .map_err(|e| format!("an old index cannot be removed: {}", describe(e)))?;
                notices.push(StoreNotice::Replaced(why));
                let db = attempt(true)
                    .map_err(|e| format!("the index cannot be created: {}", describe(e)))?;
                ensure_layout(&db)?;
                Ok((Db::Writer(db), Mode::Writer))
            }
        }
    }

    pub fn mode(&self) -> &Mode {
        &self.mode
    }

    /// The store's folder; `None` in memory.
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Notices since the last call.
    pub fn take_notices(&self) -> Vec<StoreNotice> {
        std::mem::take(&mut *locked(&self.notices))
    }

    fn notice(&self, notice: StoreNotice) {
        let mut notices = locked(&self.notices);
        if notices.len() < 64 && !notices.contains(&notice) {
            notices.push(notice);
        }
    }

    /// Check `spec` against the stored schema version once per session:
    /// a writer discards a family of another version (and says so); a
    /// reader reports it missing.
    fn check_family(&self, spec: &FamilySpec) -> Result<(), StoreError> {
        spec.check()?;
        if locked(&self.checked).get(spec.name) == Some(&spec.schema) {
            return Ok(());
        }
        let key = spec.table();
        match &self.db {
            Db::Writer(db) => {
                let tx = db.begin_write().map_err(|e| refused(&e.into()))?;
                let stored = {
                    let meta = tx.open_table(META).map_err(|e| refused(&e.into()))?;
                    meta.get(key.as_str())
                        .map_err(|e| refused(&e.into()))?
                        .map(|v| v.value())
                };
                if stored != Some(spec.schema) {
                    let table: TableDefinition<&[u8], &[u8]> = TableDefinition::new(&key);
                    let had = tx.delete_table(table).map_err(|e| refused(&e.into()))?;
                    let mut meta = tx.open_table(META).map_err(|e| refused(&e.into()))?;
                    meta.insert(key.as_str(), spec.schema)
                        .map_err(|e| refused(&e.into()))?;
                    drop(meta);
                    tx.commit().map_err(|e| refused(&e.into()))?;
                    if let (Some(old), true) = (stored, had) {
                        self.notice(StoreNotice::FamilyReset {
                            family: spec.name.to_owned(),
                            reason: format!("schema {old} replaced by {}", spec.schema),
                        });
                    }
                } else {
                    tx.abort().map_err(|e| refused(&e.into()))?;
                }
            }
            Db::Reader(db) => {
                let tx = db.begin_read().map_err(|e| refused(&e.into()))?;
                let stored = match tx.open_table(META) {
                    Ok(meta) => meta
                        .get(key.as_str())
                        .map_err(|e| refused(&e.into()))?
                        .map(|v| v.value()),
                    Err(redb::TableError::TableDoesNotExist(_)) => None,
                    Err(e) => return Err(refused(&e.into())),
                };
                if stored != Some(spec.schema) {
                    return Err(StoreError::Missing);
                }
            }
        }
        locked(&self.checked).insert(spec.name, spec.schema);
        Ok(())
    }

    /// Apply `batch` to `family`: all of it or none of it.
    pub fn write(&self, family: &FamilySpec, batch: &Batch) -> Result<(), StoreError> {
        guarded(|| self.write_unguarded(family, batch))
    }

    fn write_unguarded(&self, family: &FamilySpec, batch: &Batch) -> Result<(), StoreError> {
        let Db::Writer(db) = &self.db else {
            return Err(StoreError::ReadOnly);
        };
        self.check_family(family)?;
        let name = family.table();
        let table: TableDefinition<&[u8], &[u8]> = TableDefinition::new(&name);
        let run = || -> Result<(), redb::Error> {
            let tx = db.begin_write()?;
            if batch.clear {
                tx.delete_table(table)?;
            }
            {
                let mut t = tx.open_table(table)?;
                for (key, value) in &batch.ops {
                    match value {
                        Some(v) => {
                            t.insert(key.as_slice(), v.as_slice())?;
                        }
                        None => {
                            t.remove(key.as_slice())?;
                        }
                    }
                }
            }
            tx.commit()?;
            Ok(())
        };
        run().map_err(|e| self.failed(family, e))
    }

    /// Turn an engine error into a store error; damaged data resets the
    /// family.
    fn failed(&self, family: &FamilySpec, err: redb::Error) -> StoreError {
        let is_damaged = matches!(err, redb::Error::Corrupted(_));
        if is_damaged {
            let why = describe(&err);
            let _ = self.reset(family);
            self.notice(StoreNotice::FamilyReset {
                family: family.name.to_owned(),
                reason: why.clone(),
            });
            StoreError::Damaged(why)
        } else {
            refused(&err)
        }
    }

    /// A consistent view of `family` as of the last commit.
    pub fn read(&self, family: &FamilySpec) -> Result<Snapshot, StoreError> {
        guarded(|| self.read_unguarded(family))
    }

    fn read_unguarded(&self, family: &FamilySpec) -> Result<Snapshot, StoreError> {
        self.check_family(family)?;
        let name = family.table();
        let table: TableDefinition<&[u8], &[u8]> = TableDefinition::new(&name);
        let tx = match &self.db {
            Db::Writer(db) => db.begin_read(),
            Db::Reader(db) => db.begin_read(),
        }
        .map_err(|e| refused(&e.into()))?;
        let table = match tx.open_table(table) {
            Ok(t) => Some(t),
            Err(redb::TableError::TableDoesNotExist(_)) => None,
            Err(e) => return Err(self.failed(family, e.into())),
        };
        Ok(Snapshot {
            table,
            family: *family,
        })
    }

    /// Discard `family`'s contents (invalidate); its schema version stays.
    pub fn reset(&self, family: &FamilySpec) -> Result<(), StoreError> {
        let Db::Writer(db) = &self.db else {
            return Err(StoreError::ReadOnly);
        };
        family.check()?;
        let name = family.table();
        let table: TableDefinition<&[u8], &[u8]> = TableDefinition::new(&name);
        let run = || -> Result<(), redb::Error> {
            let tx = db.begin_write()?;
            tx.delete_table(table)?;
            tx.commit()?;
            Ok(())
        };
        run().map_err(|e| refused(&e))
    }

    /// Discard every family (Invalidate Caches).
    pub fn clear(&self) -> Result<(), StoreError> {
        let Db::Writer(db) = &self.db else {
            return Err(StoreError::ReadOnly);
        };
        let run = || -> Result<(), redb::Error> {
            let tx = db.begin_write()?;
            let names: Vec<String> = tx
                .list_tables()?
                .map(|t| t.name().to_owned())
                .filter(|n| n.starts_with(FAMILY_PREFIX))
                .collect();
            for name in names {
                let table: TableDefinition<&[u8], &[u8]> = TableDefinition::new(&name);
                tx.delete_table(table)?;
            }
            tx.commit()?;
            Ok(())
        };
        run().map_err(|e| refused(&e))?;
        locked(&self.checked).clear();
        Ok(())
    }

    /// Give free pages back to the disk now, however few they are, and
    /// tell by how many bytes the file shrank. It needs the store for
    /// itself: no snapshot may be open. A failure changes nothing.
    pub fn compact(&mut self) -> Result<u64, StoreError> {
        let Db::Writer(db) = &mut self.db else {
            return Err(StoreError::ReadOnly);
        };
        let size = |dir: &Option<PathBuf>| dir.as_deref().map_or(0, file_bytes);
        let before = size(&self.dir);
        guarded(|| {
            db.compact(redb::CompactionMode::Balanced)
                .map(drop)
                .map_err(|e| StoreError::Io(describe(e)))
        })?;
        Ok(before.saturating_sub(size(&self.dir)))
    }

    /// Bytes each family takes, its share of the engine's own pages
    /// included. Reads every page: only off the owner thread, on request.
    pub fn family_bytes(&self) -> Result<Vec<(String, u64)>, StoreError> {
        guarded(|| {
            let tx = match &self.db {
                Db::Writer(db) => db.begin_read(),
                Db::Reader(db) => db.begin_read(),
            }
            .map_err(|e| StoreError::Io(describe(e)))?;
            let mut out = Vec::new();
            for handle in tx.list_tables().map_err(|e| StoreError::Io(describe(e)))? {
                let Some(name) = handle.name().strip_prefix(FAMILY_PREFIX) else {
                    continue;
                };
                let table: TableDefinition<&[u8], &[u8]> = TableDefinition::new(handle.name());
                let stats = tx
                    .open_table(table)
                    .map_err(|e| StoreError::Io(describe(e)))?
                    .stats()
                    .map_err(|e| StoreError::Io(describe(e)))?;
                out.push((
                    name.to_owned(),
                    stats.stored_bytes() + stats.metadata_bytes() + stats.fragmented_bytes(),
                ));
            }
            Ok(out)
        })
    }

    /// Bytes on disk; 0 in memory.
    pub fn file_bytes(&self) -> u64 {
        self.dir.as_deref().map_or(0, file_bytes)
    }

    /// Bytes on disk and entries per family.
    pub fn size(&self) -> StoreSize {
        let file_bytes = self.file_bytes();
        let mut families = Vec::new();
        let tx = match &self.db {
            Db::Writer(db) => db.begin_read(),
            Db::Reader(db) => db.begin_read(),
        };
        if let Ok(tx) = tx
            && let Ok(tables) = tx.list_tables()
        {
            for handle in tables {
                let Some(name) = handle.name().strip_prefix(FAMILY_PREFIX) else {
                    continue;
                };
                let table: TableDefinition<&[u8], &[u8]> = TableDefinition::new(handle.name());
                let entries = tx
                    .open_table(table)
                    .ok()
                    .and_then(|t| t.len().ok())
                    .unwrap_or(0);
                families.push((name.to_owned(), entries));
            }
        }
        StoreSize {
            file_bytes,
            families,
        }
    }
}

/// A disk that is full from some size on ([`IndexStore::with_room`]).
#[derive(Debug)]
struct SmallDisk(redb::backends::InMemoryBackend, u64);

impl redb::StorageBackend for SmallDisk {
    fn len(&self) -> Result<u64, redb::BackendError> {
        self.0.len()
    }
    fn read(&self, at: u64, out: &mut [u8]) -> Result<(), redb::BackendError> {
        self.0.read(at, out)
    }
    fn set_len(&self, len: u64) -> Result<(), redb::BackendError> {
        if len > self.1 {
            let full = std::io::ErrorKind::StorageFull;
            return Err(redb::BackendError::Io(full.into()));
        }
        self.0.set_len(len)
    }
    fn sync_data(&self) -> Result<(), redb::BackendError> {
        self.0.sync_data()
    }
    fn write(&self, at: u64, data: &[u8]) -> Result<(), redb::BackendError> {
        self.0.write(at, data)
    }
}

impl Drop for IndexStore {
    fn drop(&mut self) {
        // A writer that closes normally leaves the marker; a crash does not.
        if self.mode == Mode::Writer
            && let Some(dir) = &self.dir
        {
            let _ = fs::File::create(dir.join(CLEAN_MARKER));
        }
    }
}

fn file_bytes(dir: &Path) -> u64 {
    fs::metadata(dir.join(STORE_FILE)).map_or(0, |m| m.len())
}

/// A smaller file is never compacted.
const COMPACT_FROM_BYTES: u64 = 16 * 1024 * 1024;

/// Give free pages back to the disk when they are at least half as much as
/// what is used. Building an index leaves many, because each of its small
/// writes copies the pages it changes. Only here, where nobody reads yet:
/// the engine needs the file for itself. A failure changes nothing, and
/// one that is cut off leaves a file as whole as any other write does.
fn compact(db: &mut redb::Database, path: &Path) {
    let size = fs::metadata(path).map_or(0, |m| m.len());
    if size < COMPACT_FROM_BYTES {
        return;
    }
    let used = db.begin_write().ok().and_then(|tx| {
        let stats = tx.stats().ok()?;
        let _ = tx.abort();
        Some(stats.allocated_pages() * stats.page_size() as u64)
    });
    if used.is_none_or(|used| size < used + used / 2) {
        return;
    }
    let _ = db.compact(redb::CompactionMode::Balanced);
}

/// Write the layout version into a new store; refuse another layout.
fn ensure_layout(db: &redb::Database) -> Result<(), String> {
    let tx = db.begin_write().map_err(describe)?;
    {
        let mut meta = tx.open_table(META).map_err(describe)?;
        let found = meta.get(LAYOUT_KEY).map_err(describe)?.map(|v| v.value());
        match found {
            Some(STORE_LAYOUT) => {}
            Some(other) => {
                return Err(format!(
                    "index layout {other}, this build uses {STORE_LAYOUT}"
                ));
            }
            None => {
                meta.insert(LAYOUT_KEY, STORE_LAYOUT).map_err(describe)?;
            }
        }
    }
    tx.commit().map_err(describe)
}

fn lock_unsupported(err: &redb::DatabaseError) -> bool {
    match err {
        redb::DatabaseError::Storage(redb::StorageError::Io(e)) => {
            e.kind() == std::io::ErrorKind::Unsupported
        }
        redb::DatabaseError::Storage(redb::StorageError::Unsupported) => true,
        _ => false,
    }
}

/// Bytes on disk and entries per family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreSize {
    pub file_bytes: u64,
    pub families: Vec<(String, u64)>,
}

/// A read-only view of one family at one commit.
pub struct Snapshot {
    table: Option<redb::ReadOnlyTable<&'static [u8], &'static [u8]>>,
    family: FamilySpec,
}

impl fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snapshot")
            .field("family", &self.family.name)
            .finish()
    }
}

impl Snapshot {
    pub fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        let Some(t) = &self.table else {
            return Ok(None);
        };
        guarded(|| {
            t.get(key)
                .map(|v| v.map(|v| v.value().to_vec()))
                .map_err(|e| StoreError::Io(describe(e)))
        })
    }

    /// Entries whose key starts with `prefix`, in key order, at most
    /// `limit` (and at most [`MAX_PREFIX_ENTRIES`]); the flag says whether
    /// more were left.
    #[allow(clippy::type_complexity)]
    pub fn prefix(
        &self,
        prefix: &[u8],
        limit: usize,
    ) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, bool), StoreError> {
        let Some(t) = &self.table else {
            return Ok((Vec::new(), false));
        };
        let limit = limit.min(MAX_PREFIX_ENTRIES);
        guarded(|| Self::scan(t, prefix, limit))
    }

    #[allow(clippy::type_complexity)]
    fn scan(
        t: &redb::ReadOnlyTable<&'static [u8], &'static [u8]>,
        prefix: &[u8],
        limit: usize,
    ) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, bool), StoreError> {
        let mut out = Vec::new();
        for item in t.range(prefix..).map_err(|e| StoreError::Io(describe(e)))? {
            let (k, v) = item.map_err(|e| StoreError::Io(describe(e)))?;
            if !k.value().starts_with(prefix) {
                return Ok((out, false));
            }
            if out.len() == limit {
                return Ok((out, true));
            }
            out.push((k.value().to_vec(), v.value().to_vec()));
        }
        Ok((out, false))
    }

    /// Visit the entries whose key starts with `prefix`, in key order,
    /// without collecting them; `visit` returns `false` to stop. Returns
    /// whether the visit was stopped early.
    pub fn visit_prefix(
        &self,
        prefix: &[u8],
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<bool, StoreError> {
        let Some(t) = &self.table else {
            return Ok(false);
        };
        guarded(|| {
            for item in t.range(prefix..).map_err(|e| StoreError::Io(describe(e)))? {
                let (k, v) = item.map_err(|e| StoreError::Io(describe(e)))?;
                if !k.value().starts_with(prefix) {
                    return Ok(false);
                }
                if !visit(k.value(), v.value()) {
                    return Ok(true);
                }
            }
            Ok(false)
        })
    }

    pub fn len(&self) -> Result<u64, StoreError> {
        match &self.table {
            Some(t) => guarded(|| t.len().map_err(|e| StoreError::Io(describe(e)))),
            None => Ok(0),
        }
    }

    pub fn is_empty(&self) -> Result<bool, StoreError> {
        Ok(self.len()? == 0)
    }
}

// --- Engine-neutral surface --------------------------------------------------

/// What an index family's owner needs from a store, with no engine type in
/// it: the seam where another engine would go (ADR 0100). One engine ships.
pub trait FamilyStore: Send + Sync {
    /// A read-only view of one family at one commit.
    type Snapshot: FamilySnapshot;
    fn mode(&self) -> &Mode;
    fn write(&self, family: &FamilySpec, batch: &Batch) -> Result<(), StoreError>;
    fn read(&self, family: &FamilySpec) -> Result<Self::Snapshot, StoreError>;
    fn reset(&self, family: &FamilySpec) -> Result<(), StoreError>;
    fn clear(&self) -> Result<(), StoreError>;
    fn size(&self) -> StoreSize;
    fn take_notices(&self) -> Vec<StoreNotice>;
}

/// Reads of one family at one commit.
pub trait FamilySnapshot {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError>;
    /// Entries whose key starts with `prefix`, at most `limit`, and whether
    /// more were left.
    #[allow(clippy::type_complexity)]
    fn prefix(
        &self,
        prefix: &[u8],
        limit: usize,
    ) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, bool), StoreError>;
    /// Entries whose key starts with `prefix`, visited in key order without
    /// collecting them; `visit` returns `false` to stop. Returns whether
    /// the visit was stopped early.
    fn visit_prefix(
        &self,
        prefix: &[u8],
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<bool, StoreError>;
    fn len(&self) -> Result<u64, StoreError>;
    fn is_empty(&self) -> Result<bool, StoreError> {
        Ok(self.len()? == 0)
    }
}

impl FamilyStore for IndexStore {
    type Snapshot = Snapshot;
    fn mode(&self) -> &Mode {
        IndexStore::mode(self)
    }
    fn write(&self, family: &FamilySpec, batch: &Batch) -> Result<(), StoreError> {
        IndexStore::write(self, family, batch)
    }
    fn read(&self, family: &FamilySpec) -> Result<Snapshot, StoreError> {
        IndexStore::read(self, family)
    }
    fn reset(&self, family: &FamilySpec) -> Result<(), StoreError> {
        IndexStore::reset(self, family)
    }
    fn clear(&self) -> Result<(), StoreError> {
        IndexStore::clear(self)
    }
    fn size(&self) -> StoreSize {
        IndexStore::size(self)
    }
    fn take_notices(&self) -> Vec<StoreNotice> {
        IndexStore::take_notices(self)
    }
}

impl FamilySnapshot for Snapshot {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, StoreError> {
        Snapshot::get(self, key)
    }
    fn prefix(
        &self,
        prefix: &[u8],
        limit: usize,
    ) -> Result<(Vec<(Vec<u8>, Vec<u8>)>, bool), StoreError> {
        Snapshot::prefix(self, prefix, limit)
    }
    fn visit_prefix(
        &self,
        prefix: &[u8],
        visit: &mut dyn FnMut(&[u8], &[u8]) -> bool,
    ) -> Result<bool, StoreError> {
        Snapshot::visit_prefix(self, prefix, visit)
    }
    fn len(&self) -> Result<u64, StoreError> {
        Snapshot::len(self)
    }
}

// --- Locations ---------------------------------------------------------------

/// The folder that holds every workspace's store, under `cache_base` (the
/// user's cache folder for Sorite).
pub fn stores_dir(cache_base: &Path) -> PathBuf {
    cache_base.join("index")
}

/// The store folder of the workspace with these root folders: a hash of
/// their paths, so a workspace keeps its store across sessions and no path
/// appears in the folder name.
pub fn store_dir(cache_base: &Path, roots: &[PathBuf]) -> PathBuf {
    let mut roots: Vec<String> = roots
        .iter()
        .map(|r| r.to_string_lossy().into_owned())
        .collect();
    roots.sort();
    roots.dedup();
    let mut hasher = Sha256::new();
    for root in &roots {
        hasher.update(root.as_bytes());
        hasher.update([0]);
    }
    let digest = hasher.finalize();
    let key: String = digest[..12].iter().map(|b| format!("{b:02x}")).collect();
    stores_dir(cache_base).join(key)
}

/// Record the roots beside the store, for the store list.
pub fn record_roots(dir: &Path, roots: &[PathBuf]) -> std::io::Result<()> {
    create_private_dir(dir)?;
    let text: String = roots
        .iter()
        .map(|r| format!("{}\n", r.to_string_lossy()))
        .collect();
    let path = dir.join(ROOTS_FILE);
    fs::write(&path, text)?;
    set_private_file(&path);
    Ok(())
}

/// One workspace's store on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreInfo {
    pub dir: PathBuf,
    /// The roots recorded beside it (empty when unknown).
    pub roots: Vec<PathBuf>,
    pub bytes: u64,
}

/// Every store under `cache_base`, at most 1,000.
pub fn list_stores(cache_base: &Path) -> Vec<StoreInfo> {
    let Ok(entries) = fs::read_dir(stores_dir(cache_base)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten().take(1000) {
        let dir = entry.path();
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let roots = fs::read_to_string(dir.join(ROOTS_FILE))
            .map(|t| t.lines().take(64).map(PathBuf::from).collect())
            .unwrap_or_default();
        let bytes = fs::read_dir(&dir)
            .map(|d| {
                d.flatten()
                    .filter_map(|e| e.metadata().ok())
                    .map(|m| m.len())
                    .sum()
            })
            .unwrap_or(0);
        out.push(StoreInfo { dir, roots, bytes });
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    out
}

/// How long a store stays that no window opened: making it again takes
/// seconds, and the folder may be gone for good.
pub const UNUSED_AFTER: Duration = Duration::from_secs(60 * 24 * 60 * 60);
/// Most unused stores deleted in one go.
const MAX_DELETED: usize = 16;

/// Delete the stores that no window opened for [`UNUSED_AFTER`] before
/// `now`, except `keep`. Opening one writes its [`ROOTS_FILE`], so that
/// file's time says when; a folder without one is left alone. Returns how
/// many went.
pub fn delete_unused(cache_base: &Path, keep: &Path, now: SystemTime) -> usize {
    let unused = |dir: &Path| {
        fs::metadata(dir.join(ROOTS_FILE))
            .and_then(|m| m.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age > UNUSED_AFTER))
    };
    list_stores(cache_base)
        .iter()
        .filter(|s| s.dir != keep && unused(&s.dir))
        .take(MAX_DELETED)
        .filter(|s| delete_store(&s.dir).is_ok())
        .count()
}

/// Delete a workspace's store. Refused while any process has it open.
pub fn delete_store(dir: &Path) -> Result<(), StoreError> {
    let path = dir.join(STORE_FILE);
    if path.exists() {
        // Taking the whole file proves no other process holds it.
        match redb::Database::builder()
            .set_concurrency_mode(redb::ConcurrencyMode::ExclusiveWriter)
            .open(&path)
        {
            Ok(db) => drop(db),
            Err(redb::DatabaseError::DatabaseAlreadyOpen) => {
                return Err(StoreError::InUse);
            }
            // Damaged: nothing can be using it as a store.
            Err(_) => {}
        }
    }
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(StoreError::Io(describe(e))),
    }
}

fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(std::io::Error::other(
                "the index folder is a link or a file; refusing to use it",
            ));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => fs::create_dir_all(dir)?,
        Err(err) => return Err(err),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn set_private_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    let _ = path;
}
