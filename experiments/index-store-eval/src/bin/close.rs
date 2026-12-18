//! Is a workspace's store memory released on close (P4-003)? Without
//! `unsafe` (no counting allocator), by comparison: open, query and close
//! N stores one after another, then open and query N stores and keep them
//! all open. If closing releases the store's memory, the first resident
//! size stays flat (the freed memory is reused); the second grows by about
//! one cache budget per store.
//!
//! Usage: close <scratch dir> <keys per store> <stores>
use std::path::Path;

use ide_index_store::{Batch, FamilySpec, IndexStore, Options};

fn rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.trim().trim_end_matches(" kB").trim().parse().ok())
        .unwrap()
}

const FAMILY: FamilySpec = FamilySpec {
    name: "eval.postings",
    schema: 1,
};

fn key(i: u64) -> Vec<u8> {
    format!("p{:016x}/{:08}", i.wrapping_mul(0x9e37_79b9_7f4a_7c15), i % 5000).into_bytes()
}

fn build(dir: &Path, keys: u64) {
    let store = IndexStore::open(dir, &Options::default());
    for start in (0..keys).step_by(50_000) {
        let mut batch = Batch::new();
        for i in start..(start + 50_000).min(keys) {
            batch.put(&key(i), &[(i % 251) as u8; 32]).unwrap();
        }
        store.write(&FAMILY, &batch).unwrap();
    }
}

/// Open and query; the store is returned so the caller decides when it
/// closes.
fn use_store(dir: &Path, keys: u64) -> IndexStore {
    let store = IndexStore::open(dir, &Options::default());
    let snap = store.read(&FAMILY).unwrap();
    let mut found = 0u64;
    for i in (0..keys).step_by(3) {
        found += snap.get(&key(i)).unwrap().is_some() as u64;
    }
    for i in 0..2000u64 {
        let k = key(i * 13 % keys);
        found += snap.prefix(&k[..9], 64).unwrap().0.len() as u64;
    }
    assert!(found > 0);
    drop(snap);
    store
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let base = std::path::PathBuf::from(&args[1]);
    let keys: u64 = args[2].parse().unwrap();
    let stores: usize = args[3].parse().unwrap();
    let dirs: Vec<_> = (0..stores).map(|i| base.join(format!("s{i}"))).collect();
    if !dirs.iter().all(|d| d.join("index.redb").is_file()) {
        let _ = std::fs::remove_dir_all(&base);
        for d in &dirs {
            build(d, keys);
        }
        println!("{{\"phase\":\"close-built\",\"keys\":{keys},\"stores\":{stores}}}");
        return;
    }
    let start = rss_kib();
    let mut closed = Vec::new();
    for d in &dirs {
        drop(use_store(d, keys));
        closed.push(rss_kib());
    }
    let mut held_stores = Vec::new();
    let mut held = Vec::new();
    for d in &dirs {
        held_stores.push(use_store(d, keys));
        held.push(rss_kib());
    }
    drop(held_stores);
    let file = std::fs::metadata(dirs[0].join("index.redb")).unwrap().len();
    let list = |v: &[u64]| v.iter().map(u64::to_string).collect::<Vec<_>>().join(",");
    println!(
        "{{\"phase\":\"close\",\"keys\":{keys},\"file_bytes\":{file},\"stores\":{stores},\"rss_kib_start\":{start},\
\"rss_kib_after_each_closed\":[{}],\"rss_kib_after_each_held\":[{}]}}",
        list(&closed),
        list(&held)
    );
}
