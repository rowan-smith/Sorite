//! Index store evaluation for P4-003: the same index workload on three
//! engines, measured per corpus entry.
//!
//! Workload (shaped like P4-005 and P4-006): for every text file under the
//! entry, one *file* record (`f` + path -> size, modified time, a 32-byte
//! content hash) and one *posting* per identifier and file (`p` +
//! identifier + 0 + file number -> up to 64 byte offsets). Writes are
//! batched, 500 files per transaction. Queries: point lookups of file
//! records and prefix scans of an identifier's postings.
//!
//! Usage:
//!   index-store-eval build  <engine> <entry dir> <store dir>
//!   index-store-eval query  <engine> <entry dir> <store dir>
//!   index-store-eval crash  <engine> <store dir> <rounds>
//!   index-store-eval child  <engine> <store dir>        (used by crash)
//!   index-store-eval compact <store dir>                 (redb only)
//! Engines: redb, sqlite, segments. Output: one JSON object per command.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const BATCH_FILES: usize = 500;
const MAX_FILE: u64 = 1024 * 1024;
const MAX_POSITIONS: usize = 64;
const CACHE_BYTES: usize = 16 * 1024 * 1024;

type Pairs = Vec<(Vec<u8>, Vec<u8>)>;

trait Engine {
    fn write(&mut self, batch: &Pairs);
    fn get(&self, key: &[u8]) -> Option<Vec<u8>>;
    /// Number of entries under `prefix` and their total value bytes.
    fn prefix(&self, prefix: &[u8]) -> (usize, usize);
}

// --- redb -----------------------------------------------------------------

const TABLE: redb::TableDefinition<&[u8], &[u8]> = redb::TableDefinition::new("index");

struct Redb(redb::Database);

impl Redb {
    fn open(dir: &Path) -> Self {
        fs::create_dir_all(dir).unwrap();
        let db = redb::Database::builder()
            .set_cache_size(CACHE_BYTES)
            .create(dir.join("store.redb"))
            .unwrap();
        let tx = db.begin_write().unwrap();
        tx.open_table(TABLE).unwrap();
        tx.commit().unwrap();
        Redb(db)
    }
}

impl Engine for Redb {
    fn write(&mut self, batch: &Pairs) {
        let tx = self.0.begin_write().unwrap();
        {
            let mut t = tx.open_table(TABLE).unwrap();
            for (k, v) in batch {
                t.insert(k.as_slice(), v.as_slice()).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        use redb::{ReadableDatabase, ReadableTable};
        let tx = self.0.begin_read().unwrap();
        let t = tx.open_table(TABLE).unwrap();
        t.get(key).unwrap().map(|v| v.value().to_vec())
    }
    fn prefix(&self, prefix: &[u8]) -> (usize, usize) {
        use redb::{ReadableDatabase, ReadableTable};
        let tx = self.0.begin_read().unwrap();
        let t = tx.open_table(TABLE).unwrap();
        let (mut n, mut bytes) = (0, 0);
        for item in t.range(prefix..).unwrap() {
            let (k, v) = item.unwrap();
            if !k.value().starts_with(prefix) {
                break;
            }
            n += 1;
            bytes += v.value().len();
        }
        (n, bytes)
    }
}

// --- SQLite ----------------------------------------------------------------

struct Sqlite(rusqlite::Connection);

impl Sqlite {
    fn open(dir: &Path) -> Self {
        fs::create_dir_all(dir).unwrap();
        let c = rusqlite::Connection::open(dir.join("store.sqlite")).unwrap();
        c.execute_batch(&format!(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-{};
             CREATE TABLE IF NOT EXISTS idx (k BLOB PRIMARY KEY, v BLOB NOT NULL) WITHOUT ROWID;",
            CACHE_BYTES / 1024
        ))
        .unwrap();
        Sqlite(c)
    }
}

impl Engine for Sqlite {
    fn write(&mut self, batch: &Pairs) {
        let tx = self.0.transaction().unwrap();
        {
            let mut st = tx
                .prepare_cached("INSERT OR REPLACE INTO idx (k, v) VALUES (?1, ?2)")
                .unwrap();
            for (k, v) in batch {
                st.execute((k, v)).unwrap();
            }
        }
        tx.commit().unwrap();
    }
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        let mut st = self.0.prepare_cached("SELECT v FROM idx WHERE k = ?1").unwrap();
        let mut rows = st.query([key]).unwrap();
        rows.next().unwrap().map(|r| r.get(0).unwrap())
    }
    fn prefix(&self, prefix: &[u8]) -> (usize, usize) {
        let mut end = prefix.to_vec();
        // The smallest key above every key with this prefix (prefixes here
        // never end in 0xff).
        *end.last_mut().unwrap() += 1;
        let mut st = self
            .0
            .prepare_cached("SELECT length(v) FROM idx WHERE k >= ?1 AND k < ?2")
            .unwrap();
        let mut rows = st.query((prefix, &end)).unwrap();
        let (mut n, mut bytes) = (0, 0);
        while let Some(r) = rows.next().unwrap() {
            n += 1;
            bytes += r.get::<_, i64>(0).unwrap() as usize;
        }
        (n, bytes)
    }
}

// --- Purpose-built segments --------------------------------------------------
//
// One append-only log: records `[len u32][crc32 u32][kind u8][klen u32][key]
// [value]`, kind 1 = put, 2 = commit. A batch is durable once its commit
// record is synced. Opening scans the log, keeps puts up to the last valid
// commit and truncates the rest. The key index is in memory.

struct Segments {
    file: File,
    end: u64,
    index: BTreeMap<Vec<u8>, (u64, u32)>,
}

impl Segments {
    fn open(dir: &Path) -> Self {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join("store.log");
        let file = OpenOptions::new()
            .read(true)
            .append(true)
            .create(true)
            .open(&path)
            .unwrap();
        let mut index = BTreeMap::new();
        let mut pending = Vec::new();
        let mut good = 0u64;
        let mut at = 0u64;
        let mut reader = BufReader::with_capacity(1 << 20, &file);
        reader.seek(SeekFrom::Start(0)).unwrap();
        loop {
            let mut head = [0u8; 8];
            if reader.read_exact(&mut head).is_err() {
                break;
            }
            let len = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
            let crc = u32::from_le_bytes(head[4..].try_into().unwrap());
            if len < 5 || len > 64 << 20 {
                break;
            }
            let mut body = vec![0u8; len];
            if reader.read_exact(&mut body).is_err() || crc32fast::hash(&body) != crc {
                break;
            }
            let start = at;
            at += 8 + len as u64;
            match body[0] {
                1 => {
                    let klen = u32::from_le_bytes(body[1..5].try_into().unwrap()) as usize;
                    let key = body[5..5 + klen].to_vec();
                    let value_at = start + 8 + 5 + klen as u64;
                    pending.push((key, (value_at, (len - 5 - klen) as u32)));
                }
                2 => {
                    index.extend(pending.drain(..));
                    good = at;
                }
                _ => break,
            }
        }
        drop(reader);
        file.set_len(good).unwrap();
        file.sync_all().unwrap();
        Segments {
            file,
            end: good,
            index,
        }
    }

    fn record(out: &mut Vec<u8>, kind: u8, key: &[u8], value: &[u8]) -> u64 {
        let mut body = Vec::with_capacity(5 + key.len() + value.len());
        body.push(kind);
        body.extend_from_slice(&(key.len() as u32).to_le_bytes());
        body.extend_from_slice(key);
        body.extend_from_slice(value);
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&crc32fast::hash(&body).to_le_bytes());
        out.extend_from_slice(&body);
        8 + body.len() as u64
    }
}

impl Engine for Segments {
    fn write(&mut self, batch: &Pairs) {
        let mut out = Vec::new();
        let mut placed = Vec::with_capacity(batch.len());
        let mut at = self.end;
        for (k, v) in batch {
            let n = Self::record(&mut out, 1, k, v);
            placed.push((k.clone(), (at + 8 + 5 + k.len() as u64, v.len() as u32)));
            at += n;
        }
        at += Self::record(&mut out, 2, b"", b"");
        self.file.write_all(&out).unwrap();
        self.file.sync_data().unwrap();
        self.end = at;
        self.index.extend(placed);
    }
    fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        use std::os::unix::fs::FileExt;
        let (at, len) = *self.index.get(key)?;
        let mut v = vec![0u8; len as usize];
        self.file.read_exact_at(&mut v, at).unwrap();
        Some(v)
    }
    fn prefix(&self, prefix: &[u8]) -> (usize, usize) {
        use std::os::unix::fs::FileExt;
        let (mut n, mut bytes) = (0, 0);
        for (k, (at, len)) in self.index.range(prefix.to_vec()..) {
            if !k.starts_with(prefix) {
                break;
            }
            let mut v = vec![0u8; *len as usize];
            self.file.read_exact_at(&mut v, *at).unwrap();
            n += 1;
            bytes += v.len();
        }
        (n, bytes)
    }
}

fn open(engine: &str, dir: &Path) -> Box<dyn Engine> {
    match engine {
        "redb" => Box::new(Redb::open(dir)),
        "sqlite" => Box::new(Sqlite::open(dir)),
        "segments" => Box::new(Segments::open(dir)),
        other => panic!("unknown engine {other}"),
    }
}

// --- Workload ----------------------------------------------------------------

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name();
        if name == ".git" || name == "node_modules" || name == "target" {
            continue;
        }
        let Ok(t) = e.file_type() else { continue };
        if t.is_dir() {
            walk(&e.path(), out);
        } else if t.is_file() {
            out.push(e.path());
        }
    }
}

struct Workload {
    batches: Vec<Pairs>,
    file_keys: Vec<Vec<u8>>,
    idents: Vec<Vec<u8>>,
    logical_bytes: usize,
}

fn hash32(bytes: &[u8]) -> [u8; 32] {
    // Not a cryptographic hash: stands in for one of the same size.
    let mut out = [0u8; 32];
    for (i, chunk) in out.chunks_mut(4).enumerate() {
        let mut h = crc32fast::Hasher::new_with_initial(i as u32);
        h.update(bytes);
        chunk.copy_from_slice(&h.finalize().to_le_bytes());
    }
    out
}

fn workload(root: &Path) -> Workload {
    let mut files = Vec::new();
    walk(root, &mut files);
    let mut batches = Vec::new();
    let mut batch = Pairs::new();
    let mut file_keys = Vec::new();
    let mut idents = BTreeMap::<Vec<u8>, usize>::new();
    let mut logical = 0;
    let mut in_batch = 0;
    for (number, path) in files.iter().enumerate() {
        let Ok(meta) = fs::metadata(path) else { continue };
        if meta.len() > MAX_FILE {
            continue;
        }
        let Ok(bytes) = fs::read(path) else { continue };
        if std::str::from_utf8(&bytes).is_err() {
            continue;
        }
        let rel = path.strip_prefix(root).unwrap().to_string_lossy();
        let mut key = b"f".to_vec();
        key.extend_from_slice(rel.as_bytes());
        let mut value = meta.len().to_le_bytes().to_vec();
        let modified = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_nanos() as u64);
        value.extend_from_slice(&modified.to_le_bytes());
        value.extend_from_slice(&hash32(&bytes));
        logical += key.len() + value.len();
        file_keys.push(key.clone());
        batch.push((key, value));
        // Identifiers of 3 to 64 ASCII letters, digits and underscores.
        let mut positions = BTreeMap::<&[u8], Vec<u32>>::new();
        let mut i = 0;
        while i < bytes.len() {
            let b = bytes[i];
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                if (3..=64).contains(&(i - start)) {
                    let p = positions.entry(&bytes[start..i]).or_default();
                    if p.len() < MAX_POSITIONS {
                        p.push(start as u32);
                    }
                }
            } else {
                i += 1;
            }
        }
        for (ident, ps) in positions {
            let mut key = b"p".to_vec();
            key.extend_from_slice(ident);
            key.push(0);
            key.extend_from_slice(&(number as u32).to_be_bytes());
            let value: Vec<u8> = ps.iter().flat_map(|p| p.to_le_bytes()).collect();
            logical += key.len() + value.len();
            *idents.entry(ident.to_vec()).or_default() += 1;
            batch.push((key, value));
        }
        in_batch += 1;
        if in_batch == BATCH_FILES {
            batches.push(std::mem::take(&mut batch));
            in_batch = 0;
        }
    }
    if !batch.is_empty() {
        batches.push(batch);
    }
    Workload {
        batches,
        file_keys,
        idents: idents.into_keys().collect(),
        logical_bytes: logical,
    }
}

// --- Measurement -------------------------------------------------------------

fn status(field: &str) -> u64 {
    let text = fs::read_to_string("/proc/self/status").unwrap();
    text.lines()
        .find(|l| l.starts_with(field))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn dir_size(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.metadata().map_or(0, |m| m.len()))
        .sum()
}

fn percentile(mut v: Vec<Duration>, p: f64) -> f64 {
    v.sort();
    let i = ((v.len() as f64 - 1.0) * p).round() as usize;
    v[i].as_secs_f64() * 1e6
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn build(engine: &str, entry: &Path, store: &Path) {
    let _ = fs::remove_dir_all(store);
    let w = workload(entry);
    let rss_before = status("VmRSS:");
    let keys: usize = w.batches.iter().map(Vec::len).sum();
    let t = Instant::now();
    let mut e = open(engine, store);
    for b in &w.batches {
        e.write(b);
    }
    drop(e);
    let build = t.elapsed();
    println!(
        "{{\"cmd\":\"build\",\"engine\":\"{engine}\",\"entry\":\"{}\",\"files\":{},\"keys\":{keys},\"batches\":{},\"logical_mib\":{:.2},\"build_ms\":{},\"keys_per_s\":{:.0},\"store_mib\":{:.2},\"rss_workload_mib\":{:.1},\"hwm_mib\":{:.1}}}",
        entry.file_name().unwrap().to_string_lossy(),
        w.file_keys.len(),
        w.batches.len(),
        w.logical_bytes as f64 / 1048576.0,
        build.as_millis(),
        keys as f64 / build.as_secs_f64(),
        dir_size(store) as f64 / 1048576.0,
        rss_before as f64 / 1024.0,
        status("VmHWM:") as f64 / 1024.0,
    );
}

fn query(engine: &str, entry: &Path, store: &Path) {
    // The key lists come from the same walk, without the postings data.
    let w = workload(entry);
    let (file_keys, idents) = (w.file_keys, w.idents);
    drop(w.batches);
    let rss_base = status("VmRSS:");
    let t = Instant::now();
    let e = open(engine, store);
    let open_ms = t.elapsed().as_secs_f64() * 1e3;
    let rss_open = status("VmRSS:");
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let mut gets = Vec::new();
    for _ in 0..10_000 {
        let k = &file_keys[rng.below(file_keys.len())];
        let t = Instant::now();
        assert!(e.get(k).is_some());
        gets.push(t.elapsed());
    }
    let mut scans = Vec::new();
    let mut found = 0;
    for _ in 0..2_000 {
        let mut p = b"p".to_vec();
        p.extend_from_slice(&idents[rng.below(idents.len())]);
        p.push(0);
        let t = Instant::now();
        let (n, _) = e.prefix(&p);
        scans.push(t.elapsed());
        assert!(n > 0);
        found += n;
    }
    let rss_queried = status("VmRSS:");
    drop(e);
    let rss_closed = status("VmRSS:");
    println!(
        "{{\"cmd\":\"query\",\"engine\":\"{engine}\",\"entry\":\"{}\",\"open_ms\":{open_ms:.2},\"get_p50_us\":{:.1},\"get_p95_us\":{:.1},\"prefix_p50_us\":{:.1},\"prefix_p95_us\":{:.1},\"prefix_mean_hits\":{:.1},\"rss_open_delta_mib\":{:.1},\"rss_queried_delta_mib\":{:.1},\"rss_closed_delta_mib\":{:.1}}}",
        entry.file_name().unwrap().to_string_lossy(),
        percentile(gets.clone(), 0.5),
        percentile(gets, 0.95),
        percentile(scans.clone(), 0.5),
        percentile(scans, 0.95),
        found as f64 / 2000.0,
        (rss_open as f64 - rss_base as f64) / 1024.0,
        (rss_queried as f64 - rss_base as f64) / 1024.0,
        (rss_closed as f64 - rss_base as f64) / 1024.0,
    );
}

/// Write batches forever: batch `i` writes 200 keys `c{i}{j}` and the
/// marker `m` = `i`, in one transaction.
fn child(engine: &str, store: &Path) {
    let mut e = open(engine, store);
    let start = e
        .get(b"m")
        .map_or(0, |v| u64::from_le_bytes(v.try_into().unwrap()));
    println!("ready {start}");
    std::io::stdout().flush().unwrap();
    for i in start + 1.. {
        let mut batch: Pairs = (0..200u32)
            .map(|j| {
                (
                    format!("c{i:010}{j:04}").into_bytes(),
                    vec![(i % 251) as u8; 64 + (j as usize % 512)],
                )
            })
            .collect();
        batch.push((b"m".to_vec(), i.to_le_bytes().to_vec()));
        e.write(&batch);
    }
}

fn crash(engine: &str, store: &Path, rounds: u32) {
    let _ = fs::remove_dir_all(store);
    let exe = std::env::current_exe().unwrap();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (mut ok, mut last) = (0, 0u64);
    for _ in 0..rounds {
        let mut child = std::process::Command::new(&exe)
            .args(["child", engine])
            .arg(store)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = [0u8; 64];
        let _ = child.stdout.as_mut().unwrap().read(&mut line);
        std::thread::sleep(Duration::from_millis(20 + rng.below(300) as u64));
        child.kill().unwrap();
        child.wait().unwrap();
        // Reopen and check: every batch up to the marker complete, the next
        // one absent.
        let e = open(engine, store);
        let m = e
            .get(b"m")
            .map_or(0, |v| u64::from_le_bytes(v.try_into().unwrap()));
        let mut good = m >= last;
        for i in [m.saturating_sub(1), m] {
            if i == 0 {
                continue;
            }
            let (n, _) = e.prefix(format!("c{i:010}").as_bytes());
            good &= n == 200;
        }
        let (n, _) = e.prefix(format!("c{:010}", m + 1).as_bytes());
        good &= n == 0;
        if good {
            ok += 1;
        }
        last = m;
    }
    println!(
        "{{\"cmd\":\"crash\",\"engine\":\"{engine}\",\"rounds\":{rounds},\"consistent\":{ok},\"batches_committed\":{last}}}"
    );
}

/// redb only: compact a built store and report the size change.
fn compact(store: &Path) {
    let before = dir_size(store);
    let t = Instant::now();
    let mut db = redb::Database::open(store.join("store.redb")).unwrap();
    while db.compact(redb::CompactionMode::Maximum).unwrap() {}
    drop(db);
    println!(
        "{{\"cmd\":\"compact\",\"engine\":\"redb\",\"before_mib\":{:.2},\"after_mib\":{:.2},\"compact_ms\":{}}}",
        before as f64 / 1048576.0,
        dir_size(store) as f64 / 1048576.0,
        t.elapsed().as_millis()
    );
}

/// redb only: time an open that checks every page's checksum.
fn check(store: &Path) {
    let t = Instant::now();
    let db = redb::Database::builder()
        .set_check_integrity_on_open(true)
        .open(store.join("store.redb"))
        .unwrap();
    let ms = t.elapsed().as_secs_f64() * 1e3;
    drop(db);
    println!(
        "{{\"cmd\":\"check\",\"engine\":\"redb\",\"store_mib\":{:.2},\"check_open_ms\":{ms:.1}}}",
        dir_size(store) as f64 / 1048576.0
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("build") => build(&args[2], Path::new(&args[3]), Path::new(&args[4])),
        Some("query") => query(&args[2], Path::new(&args[3]), Path::new(&args[4])),
        Some("check") => check(Path::new(&args[2])),
        Some("compact") => compact(Path::new(&args[2])),
        Some("child") => child(&args[2], Path::new(&args[3])),
        Some("crash") => crash(&args[2], Path::new(&args[3]), args[4].parse().unwrap()),
        _ => eprintln!("see the module documentation for usage"),
    }
}
