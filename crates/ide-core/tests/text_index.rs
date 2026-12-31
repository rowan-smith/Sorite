//! P4-005: the trigram text index. A search with the index gives exactly
//! the hits of a search without it (Unicode, case folding, long lines,
//! ignored, binary, non-UTF-8, oversized, renamed and externally changed
//! files, unsaved buffers), while skipping files the index rules out.
//! A seeded random run checks the candidate filter the same way.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use ide_core::config::ConfigPaths;
use ide_core::indexing::text::TextIndexer;
use ide_core::indexing::{IndexLimits, Indexer, TextIndexState};
use ide_core::search::{SearchLimits, SearchQuery, SearchResults, SearchState};
use ide_core::text::EditCommand;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    base: PathBuf,
    root: PathBuf,
}

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, bytes).unwrap();
}

/// Moves every file's modification time an hour back, so the index
/// trusts what it reads (a file changed within moments of being indexed
/// is read again by every search).
fn age(root: &Path) {
    let past = SystemTime::now() - Duration::from_secs(3600);
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                stack.push(path);
            } else {
                let file = fs::OpenOptions::new().write(true).open(&path).unwrap();
                file.set_modified(past).unwrap();
            }
        }
    }
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    write(&root, ".gitignore", b"ignored/\n");
    write(
        &root,
        "src/lib.rs",
        b"pub fn needle() -> u32 {\n    42\n}\n// Needle in CAPS\n",
    );
    write(&root, "src/other.rs", b"fn haystack() {}\n");
    write(
        &root,
        "src/unicode.txt",
        "Gr\u{fc}\u{df}e an die Stra\u{df}e \u{2014} na\u{ef}ve caf\u{e9}\n\u{3053}\u{3093}\u{306b}\u{3061}\u{306f}\n"
            .as_bytes(),
    );
    let mut long = "a".repeat(200_000);
    long.push_str("longneedle");
    long.push('\n');
    write(&root, "src/long.txt", long.as_bytes());
    write(&root, "ignored/hidden.rs", b"fn needle() {}\n");
    write(&root, "data/image.bin", b"needle\0\x01\x02");
    write(&root, "data/latin1.txt", b"needle caf\xe9\n");
    let mut big = "filler line\n".repeat(200_000);
    big.push_str("bigneedle\n");
    write(&root, "data/big.txt", big.as_bytes());
    for i in 0..60 {
        write(
            &root,
            &format!("many/f{i}.txt"),
            format!("file number {i} with words alpha{} beta\n", i % 3).as_bytes(),
        );
    }
    // Ignore files apply inside a repository.
    let init = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("HOME", &root)
        .status()
        .unwrap();
    assert!(init.success());
    age(&root);
    Fixture {
        _dir: dir,
        base,
        root,
    }
}

fn ide(f: &Fixture, indexed: bool, config: &str) -> Ide {
    if !indexed {
        without_index(f, config);
    }
    let mut options = IdeOptions::new(ConfigPaths::at(f.base.join(config)));
    if indexed {
        options.indexers = vec![Arc::new(TextIndexer::default()) as Arc<dyn Indexer>];
    }
    let mut ide = Ide::new(options);
    ide.open_workspace(&f.root).unwrap();
    ide
}

fn until(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn indexed_ide(f: &Fixture) -> Ide {
    let mut ide = ide(f, true, "config-indexed");
    until(&mut ide, "indexing", Ide::indexing_idle);
    ide
}

fn search(ide: &mut Ide, query: &SearchQuery) -> SearchResults {
    ide.search_workspace(query, SearchLimits::default())
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
        if let SearchState::Done(results) = ide.search_state() {
            return results.clone();
        }
        assert!(Instant::now() < deadline, "{:?}", ide.search_state());
    }
}

fn q(pattern: &str, regex: bool, case_sensitive: bool) -> SearchQuery {
    SearchQuery {
        pattern: pattern.into(),
        regex,
        case_sensitive,
        ..SearchQuery::default()
    }
}

/// Hits as comparable tuples, in a stable order.
fn hits(r: &SearchResults) -> Vec<(PathBuf, usize, std::ops::Range<usize>)> {
    let mut v: Vec<_> = r
        .hits
        .iter()
        .map(|h| (h.path.clone(), h.line, h.columns.clone()))
        .collect();
    v.sort_by(|a, b| (&a.0, a.1, a.2.start).cmp(&(&b.0, b.1, b.2.start)));
    v
}

fn same(indexed: &mut Ide, scan: &mut Ide, query: &SearchQuery) -> SearchResults {
    let with = search(indexed, query);
    let without = search(scan, query);
    assert!(!without.index_used, "the scan has no index");
    assert_eq!(
        hits(&with),
        hits(&without),
        "indexed search differs from the scan for {query:?}"
    );
    assert_eq!(with.files_searched, without.files_searched, "{query:?}");
    with
}

#[test]
fn indexed_search_equals_the_scan_and_skips_what_cannot_match() {
    let f = fixture();
    let mut indexed = indexed_ide(&f);
    let mut scan = ide(&f, false, "config-scan");

    let cases = [
        q("needle", false, false),
        q("needle", false, true),
        q("Needle", false, true),
        q("NEEDLE", false, false),
        q("longneedle", false, false),
        q("bigneedle", false, false),
        q("caf\u{e9}", false, false),
        q("CAF\u{c9}", false, false),
        q("stra\u{df}e", false, false),
        q("\u{3093}\u{306b}\u{3061}", false, true),
        q("alpha1 beta", false, false),
        q(r"fn\s+(needle|haystack)", true, false),
        q(r"alpha[12]", true, true),
        q(r"num.er \d+", true, false),
        q("x", false, false),
        q("ab", false, false),
        q("nothing matches this", false, false),
    ];
    let mut skipped = 0;
    for case in &cases {
        let r = same(&mut indexed, &mut scan, case);
        skipped += r.files_skipped;
    }
    assert!(skipped > 0, "selective queries skip files");

    // Ignored files are not in the index, so they are read when asked for.
    let mut ignored = q("needle", false, false);
    ignored.scope.include_ignored = true;
    let r = same(&mut indexed, &mut scan, &ignored);
    assert!(r.hits.iter().any(|h| h.path.ends_with("ignored/hidden.rs")));
    let mut whole = q("needle", false, false);
    whole.whole_word = true;
    same(&mut indexed, &mut scan, &whole);

    let r = search(&mut indexed, &q("alpha1 beta", false, false));
    assert!(r.index_used);
    assert!(
        r.files_skipped >= 40,
        "most of the 60 similar files cannot match: {r:?}"
    );
    // A pattern without three required characters reads every file.
    let r = search(&mut indexed, &q("ab", false, false));
    assert!(!r.index_used);
    assert_eq!(r.files_skipped, 0);
}

#[test]
fn changed_renamed_and_edited_files_are_searched_before_the_index_catches_up() {
    let f = fixture();
    let mut indexed = indexed_ide(&f);
    let mut scan = ide(&f, false, "config-scan");

    // An external change the index has not seen: different size and
    // time, so the stamp no longer matches.
    write(&f.root, "many/f7.txt", b"now with freshneedle inside\n");
    // A rename: the new path has no stamp.
    fs::rename(f.root.join("many/f8.txt"), f.root.join("many/moved.txt")).unwrap();
    write(&f.root, "many/moved.txt", b"moved and freshneedle too\n");
    // Same size, same second: the index has a stamp for the old bytes,
    // but the time moved, so the file is read again.
    let p = f.root.join("many/f9.txt");
    let old = fs::read(&p).unwrap();
    let mut new = old.clone();
    let at = new.len() - 5;
    new[at..at + 4].copy_from_slice(b"FRSH");
    fs::write(&p, &new).unwrap();

    for case in [
        q("freshneedle", false, false),
        q("frsh", false, false),
        q("FRSH", false, true),
    ] {
        same(&mut indexed, &mut scan, &case);
    }

    // An unsaved edit is searched as edited, never skipped.
    let id = indexed.open_file(&f.root.join("src/other.rs")).unwrap();
    indexed.edit(id, EditCommand::Type("// unsavedneedle\n".into()));
    let r = search(&mut indexed, &q("unsavedneedle", false, false));
    assert_eq!(r.hits.len(), 1, "{r:?}");

    // After the coordinator catches up, the results still match.
    until(&mut indexed, "re-indexing", Ide::indexing_idle);
    same(&mut indexed, &mut scan, &q("freshneedle", false, false));
}

/// Settings that turn the text index off everywhere.
fn without_index(f: &Fixture, config: &str) {
    let settings = f.base.join(config).join("settings.toml");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    if !settings.exists() {
        fs::write(settings, "[search]\ntext_index = false\n").unwrap();
    }
}

/// xorshift64*: deterministic, no dependency.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        items[(self.next() % items.len() as u64) as usize]
    }
}

#[test]
fn random_files_and_queries_give_the_scan_s_results() {
    const WORDS: &[&str] = &[
        "Foo",
        "foo",
        "BAR",
        "baz",
        "qux",
        "\u{e9}t\u{e9}",
        "\u{c9}T\u{c9}",
        "\u{df}",
        "ss",
        "K",
        "\u{212a}",
        "k",
        "_",
        "-",
        " ",
        "\n",
        "x1",
        "\t",
        "\u{1f600}",
        "abc",
        "ABC",
        "bca",
    ];
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    let mut rng = Rng(0x5eed_1234_abcd_ef01);
    for i in 0..120 {
        let n = 1 + rng.next() % 30;
        let text: String = (0..n).map(|_| rng.pick(WORDS)).collect();
        write(&root, &format!("r{}/f{i}.txt", i % 5), text.as_bytes());
    }
    age(&root);
    let f = Fixture {
        _dir: dir,
        base,
        root,
    };
    let mut indexed = indexed_ide(&f);
    let mut scan = ide(&f, false, "config-scan");
    let mut skipped = 0;
    for _ in 0..80 {
        let n = 1 + rng.next() % 3;
        let pattern: String = (0..n).map(|_| rng.pick(WORDS)).collect();
        let case_sensitive = rng.next().is_multiple_of(2);
        skipped += same(&mut indexed, &mut scan, &q(&pattern, false, case_sensitive)).files_skipped;
        let regex = format!(
            "{}(x1|abc)?{}",
            regex_escape(&pattern),
            rng.pick(&["", "+", "*"])
        );
        skipped += same(&mut indexed, &mut scan, &q(&regex, true, case_sensitive)).files_skipped;
    }
    assert!(skipped > 0, "the random queries used the index");
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if "\\.+*?()|[]{}^$#&-~ \t\n".contains(c) {
            out.push('\\');
        }
        match c {
            '\n' => out.push('n'),
            '\t' => out.push('t'),
            _ => out.push(c),
        }
    }
    out
}

fn listed(ide: &mut Ide) -> Vec<PathBuf> {
    // Take in what the watcher saw first.
    ide.poll(Instant::now());
    ide.wait_for_background(Duration::from_millis(20));
    ide.request_file_list().unwrap();
    until(ide, "the file list", |ide| {
        ide.file_list_ready() && !ide.file_list_stale()
    });
    let mut files = ide.quick_open("", usize::MAX);
    files.sort();
    files
}

#[test]
fn quick_open_answers_from_complete_listings_and_follows_ignore_changes() {
    let f = fixture();
    let mut scan = ide(&f, false, "config-scan");
    let walked = listed(&mut scan);
    assert!(!scan.file_list_from_index());

    let mut indexed = indexed_ide(&f);
    let from_index = listed(&mut indexed);
    assert!(indexed.file_list_from_index(), "complete listings answer");
    assert_eq!(from_index, walked);
    assert_eq!(
        indexed.quick_open("unicode", 5),
        scan.quick_open("unicode", 5)
    );

    // Ignoring a folder: the index forgets it and the list follows.
    write(&f.root, ".gitignore", b"ignored/\nmany/\n");
    let many = f.root.join("many");
    let deadline = Instant::now() + Duration::from_secs(30);
    let after = loop {
        until(&mut indexed, "re-indexing", Ide::indexing_idle);
        let files = listed(&mut indexed);
        if !files.iter().any(|p| p.starts_with(&many)) {
            break files;
        }
        assert!(Instant::now() < deadline, "the ignore change never arrived");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(indexed.file_list_from_index());
    // The coordinator forgot the newly ignored files.
    until(
        &mut indexed,
        "the ignored files to leave the index",
        |ide| ide.indexing_status().is_some_and(|s| s.forgotten >= 60),
    );
    let mut rescan = ide(&f, false, "config-scan-2");
    assert_eq!(after, listed(&mut rescan));
}

#[test]
fn freshly_written_files_are_trusted_once_their_bytes_are_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    for i in 0..20 {
        write(
            &root,
            &format!("f{i}.txt"),
            format!("word{i} common\n").as_bytes(),
        );
    }
    // Not aged: every file changed moments before it was indexed.
    let f = Fixture {
        _dir: dir,
        base,
        root,
    };
    let mut indexed = indexed_ide(&f);
    let indexed_files = indexed.indexing_status().unwrap().indexed;
    let r = search(&mut indexed, &q("word7 common", false, false));
    assert_eq!(r.files_skipped, 0, "racy stamps are not trusted: {r:?}");
    assert_eq!(r.hits.len(), 1);
    // After the window the coordinator confirms the bytes by hash and
    // trusts the stamps again, without indexing anything a second time.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        until(&mut indexed, "idle", Ide::indexing_idle);
        let r = search(&mut indexed, &q("word7 common", false, false));
        assert_eq!(r.hits.len(), 1);
        if r.files_skipped == 19 {
            break;
        }
        assert!(Instant::now() < deadline, "never confirmed: {r:?}");
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(indexed.indexing_status().unwrap().indexed, indexed_files);
}

#[test]
fn the_setting_turns_the_index_on_and_off_without_wrong_results() {
    let f = fixture();
    let mut toggled = ide(&f, false, "config-toggle");
    let mut scan = ide(&f, false, "config-scan");
    let query = q("alpha1 beta", false, false);
    assert!(!toggled.text_index_enabled());
    assert!(!search(&mut toggled, &query).index_used);

    toggled.set_text_index(true).unwrap();
    assert!(toggled.text_index_enabled());
    until(&mut toggled, "indexing", Ide::indexing_idle);
    let r = same(&mut toggled, &mut scan, &query);
    assert!(r.index_used && r.files_skipped > 0, "{r:?}");

    toggled.set_text_index(false).unwrap();
    assert!(!toggled.text_index_enabled());
    let r = same(&mut toggled, &mut scan, &query);
    assert!(!r.index_used);

    // Back on: the discarded index is rebuilt before any file is skipped.
    toggled.set_text_index(true).unwrap();
    for _ in 0..20 {
        same(&mut toggled, &mut scan, &query);
        toggled.poll(Instant::now());
    }
    until(&mut toggled, "indexing", Ide::indexing_idle);
    let r = same(&mut toggled, &mut scan, &query);
    assert!(r.files_skipped > 0);

    // Saved: a new session starts with it on.
    drop(toggled);
    let mut again = ide_reopen(&f, "config-toggle");
    assert!(again.text_index_enabled());
    until(&mut again, "indexing", Ide::indexing_idle);
    assert!(search(&mut again, &query).files_skipped > 0);
}

fn ide_reopen(f: &Fixture, config: &str) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(f.base.join(config))));
    ide.open_workspace(&f.root).unwrap();
    ide
}

fn dir_bytes(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file() {
                total += e.metadata().map_or(0, |m| m.len());
            }
        }
    }
    total
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Advisory measurement on a corpus entry (P4-005): index build time and
/// size against the source, Quick Open from the index against a walk,
/// and indexed search against the scan. Run with
/// `SORITE_INDEX_CORPUS=<folder> [SORITE_INDEX_QUERIES='a;b'] cargo test
/// -p ide-core --features testing --release --test text_index measure
/// -- --ignored --nocapture`.
#[test]
#[ignore = "advisory measurement on a corpus entry"]
fn measure_text_index_on_a_corpus_entry() {
    let Some(corpus) = std::env::var_os("SORITE_INDEX_CORPUS") else {
        eprintln!("set SORITE_INDEX_CORPUS");
        return;
    };
    let root = ide_core::workspace::canonicalize(Path::new(&corpus)).unwrap();
    let queries: Vec<String> = std::env::var("SORITE_INDEX_QUERIES")
        .unwrap_or_else(|_| "fn main;TODO;unwrap_or_else;zzqqxx_absent".into())
        .split(';')
        .map(str::to_owned)
        .collect();
    let config = std::env::temp_dir().join("sorite-text-index-measure");
    let _ = fs::remove_dir_all(&config);
    fs::create_dir_all(config.join("scan")).unwrap();
    let off = "[search]\ntext_index = false\n";
    fs::write(config.join("scan/settings.toml"), off).unwrap();
    let open = |indexed: bool, name: &str| {
        let mut options = IdeOptions::new(ConfigPaths::at(config.join(name)));
        if indexed {
            options.indexers = vec![Arc::new(TextIndexer::default()) as Arc<dyn Indexer>];
        }
        let mut ide = Ide::new(options);
        ide.open_workspace(&root).unwrap();
        ide
    };

    // Scan side: Quick Open by walking, and the source size it covers.
    let mut scan = open(false, "scan");
    let t = Instant::now();
    let files = listed(&mut scan);
    let walk_ms = t.elapsed().as_secs_f64() * 1000.0;
    let source: u64 = files
        .iter()
        .filter_map(|p| fs::symlink_metadata(p).ok())
        .map(|m| m.len())
        .sum();

    // Index build.
    let t = Instant::now();
    let mut indexed = open(true, "indexed");
    until(&mut indexed, "indexing", Ide::indexing_idle);
    let build = t.elapsed();
    let status = indexed.indexing_status().cloned().unwrap();
    let store = dir_bytes(&config.join("indexed"));

    // Quick Open from the index (a fresh session reads the listings).
    let mut warm = open(true, "indexed");
    let t = Instant::now();
    let from = listed(&mut warm);
    let list_ms = t.elapsed().as_secs_f64() * 1000.0;
    let from_index = warm.file_list_from_index();
    drop(warm);

    eprintln!(
        "P4-005 {}: {} files, source {:.1} MiB; index {:.1} MiB ({:.0}% of source); build {:.2} s ({} indexed, {} limits)",
        root.display(),
        files.len(),
        source as f64 / 1048576.0,
        store as f64 / 1048576.0,
        store as f64 * 100.0 / source.max(1) as f64,
        build.as_secs_f64(),
        status.indexed,
        status.limits.len(),
    );
    eprintln!(
        "P4-005 quick open: walk {walk_ms:.0} ms; index {list_ms:.0} ms (from index: {from_index}, {} files)",
        from.len()
    );
    for query in &queries {
        let query = q(query, false, false);
        let mut with = Vec::new();
        let mut without = Vec::new();
        let mut last = None;
        for _ in 0..3 {
            let t = Instant::now();
            let r = search(&mut indexed, &query);
            with.push(t.elapsed().as_secs_f64() * 1000.0);
            let t = Instant::now();
            let s = search(&mut scan, &query);
            without.push(t.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(hits(&r), hits(&s), "{query:?}");
            last = Some(r);
        }
        let r = last.unwrap();
        eprintln!(
            "P4-005 search {:?}: scan {:.0} ms; indexed {:.0} ms; {} hits; {} of {} files skipped",
            query.pattern,
            median(without),
            median(with),
            r.hits.len(),
            r.files_skipped,
            r.files_searched,
        );
    }

    // What stays on disk, and after the next session, which gives free
    // pages back.
    let mib = |config: &Path| dir_bytes(&config.join("indexed")) as f64 / 1048576.0;
    drop(scan);
    indexed.shutdown();
    drop(indexed);
    let first = mib(&config);
    let mut next = open(true, "indexed");
    until(&mut next, "indexing", Ide::indexing_idle);
    next.shutdown();
    drop(next);
    eprintln!(
        "P4H-009 on disk: {first:.1} MiB, after the next session {:.1} MiB",
        mib(&config)
    );
}

/// Titles and texts of what the index told.
fn told(ide: &Ide) -> Vec<(String, String)> {
    let all = ide.notifications_since(0).changed;
    all.into_iter().map(|n| (n.title, n.text)).collect()
}

fn settled(ide: &mut Ide, what: &str) {
    until(ide, what, |ide| {
        ide.indexing_idle() && ide.index_store().is_some()
    });
}

fn usage(ide: &mut Ide) -> ide_core::index_store::IndexUsage {
    ide.request_index_usage();
    until(ide, "the sizes", |ide| ide.index_usage().is_some());
    // The first answer can be from before the last change.
    ide.request_index_usage();
    for _ in 0..20 {
        ide.poll(Instant::now());
        std::thread::sleep(Duration::from_millis(10));
    }
    ide.index_usage().unwrap().clone()
}

/// On without being asked for. Off for one workspace stops the work, takes
/// the text index away and nothing else, and holds in the next session and
/// for that workspace alone.
#[test]
fn it_is_on_by_default_and_off_for_one_workspace_removes_only_it() {
    let f = fixture();
    let query = q("alpha1 beta", false, false);
    let mut first = ide_reopen(&f, "config");
    settled(&mut first, "indexing");
    assert_eq!(first.text_index_state(), TextIndexState::On);
    assert!(search(&mut first, &query).files_skipped > 0);
    let before = usage(&mut first);
    assert!(before.text > 0 && before.others > 0, "{before:?}");

    first.set_text_index_here(false).unwrap();
    settled(&mut first, "the index to go");
    assert_eq!(first.text_index_state(), TextIndexState::OffHere);
    let after = usage(&mut first);
    assert_eq!(after.text, 0, "{after:?}");
    assert!(after.others > 0 && after.here < before.here, "{after:?}");
    // Nothing had to be read again for the other indexes.
    assert_eq!(first.indexing_status().unwrap().indexed, 0);
    let r = search(&mut first, &query);
    assert!(!r.index_used && r.hits.len() == 20, "{r:?}");
    drop(first);

    let mut again = ide_reopen(&f, "config");
    settled(&mut again, "the next session");
    assert_eq!(again.text_index_state(), TextIndexState::OffHere);
    assert_eq!(usage(&mut again).text, 0);
    drop(again);

    // Another workspace of the same person still has one.
    let other = f.base.join("other");
    write(&other, "a.txt", b"some words\n");
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(f.base.join("config"))));
    ide.open_workspace(&other).unwrap();
    settled(&mut ide, "the other workspace");
    assert_eq!(ide.text_index_state(), TextIndexState::On);
    assert!(usage(&mut ide).text > 0);
}

/// Turned off while the workspace was closed: opening it takes the text
/// index away. On request the others lose theirs as well.
#[test]
fn an_index_turned_off_elsewhere_goes_when_its_workspace_opens_or_on_request() {
    let f = fixture();
    let open = |root: &Path| {
        let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(f.base.join("config"))));
        ide.open_workspace(root).unwrap();
        settled(&mut ide, "indexing");
        ide
    };
    let (second, third) = (f.base.join("second"), f.base.join("third"));
    for root in [&second, &third] {
        write(root, "a.rs", b"fn declared_here() {}\n");
    }
    drop(open(&second));
    drop(open(&third));
    let mut first = open(&f.root);
    first.set_text_index(false).unwrap();
    settled(&mut first, "the index to go");
    assert_eq!(first.text_index_state(), TextIndexState::OffEverywhere);

    drop(first);
    let mut ide = open(&second);
    let left = usage(&mut ide);
    assert!(left.text == 0 && left.others > 0, "{left:?}");
    assert_eq!(left.elsewhere_stores, 2);

    ide.remove_text_indexes_elsewhere().unwrap();
    let removed = |ide: &Ide| {
        let mut all = told(ide).into_iter();
        all.any(|(_, text)| text.starts_with("Removed 1 text index"))
    };
    until(&mut ide, "the third to go", removed);
}

/// The disk fills up while the index is built: the text index makes room,
/// the person is told, and editing, saving and searching go on.
#[test]
fn a_full_disk_costs_the_text_index_and_nothing_else() {
    let f = fixture();
    let mut rng = Rng(7);
    for i in 0..40 {
        let text: String = (0..4000)
            .map(|_| char::from(b'a' + (rng.next() % 26) as u8))
            .collect();
        write(&f.root, &format!("big/f{i}.txt"), text.as_bytes());
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(f.base.join("config"))));
    ide.open_workspace(&f.root).unwrap();
    let store = ide_index_store::IndexStore::with_room(3 << 20, &Default::default());
    ide.set_index_store_for_test(Arc::new(store));
    until(&mut ide, "the disk to be full", |ide| {
        ide.text_index_state() == TextIndexState::NoRoom
    });
    settled(&mut ide, "the other indexes");
    let status = ide.indexing_status().unwrap();
    assert!(status.error.is_none(), "{status:?}");
    let said = told(&ide);
    assert_eq!(
        said.iter().filter(|(t, _)| t == "The disk is full").count(),
        1,
        "{said:?}"
    );
    let sizes = usage(&mut ide);
    assert!(sizes.text == 0 && sizes.others > 0, "{sizes:?}");

    let id = ide.open_file(&f.root.join("src/other.rs")).unwrap();
    ide.edit(id, EditCommand::Type("// typed\n".into()));
    ide.save(id).unwrap();
    let r = search(&mut ide, &q("typed", false, false));
    assert!(!r.index_used && r.hits.len() == 1, "{r:?}");

    // Asked for again, it is built.
    ide.set_text_index(true).unwrap();
    settled(&mut ide, "the index again");
    assert_eq!(ide.text_index_state(), TextIndexState::On);
    assert!(search(&mut ide, &q("alpha1 beta", false, false)).files_skipped > 0);
}

/// The same on a real file system, which another program fills while the
/// index is built: indexing waits or gives way, whichever comes first, and
/// goes on once there is room.
#[cfg(unix)]
#[test]
#[ignore = "fills the file system named by SORITE_SMALL_DISK (1.2 GiB)"]
fn a_file_system_that_fills_up_impairs_nothing() {
    use std::io::Write;
    let small = PathBuf::from(std::env::var_os("SORITE_SMALL_DISK").unwrap());
    let cache = tempfile::tempdir_in(small).unwrap();
    let f = fixture();
    let mut rng = Rng(9);
    for i in 0..4000 {
        let text: String = (0..4000)
            .map(|_| char::from(b'a' + (rng.next() % 26) as u8))
            .collect();
        write(&f.root, &format!("big/f{i}.txt"), text.as_bytes());
    }
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(cache.path())));
    ide.open_workspace(&f.root).unwrap();
    until(&mut ide, "a part of the index", |ide| {
        ide.indexing_status().is_some_and(|s| s.indexed > 200)
    });
    let filler = cache.path().join("filler");
    let mut file = fs::File::create(&filler).unwrap();
    for size in [1 << 22, 1 << 12, 1] {
        while file.write_all(&vec![0; size]).is_ok() {}
    }
    until(&mut ide, "the index to stop", |ide| {
        ide.text_index_state() == TextIndexState::NoRoom
            || ide
                .indexing_status()
                .is_some_and(|s| s.reason == ide_core::indexing::Reason::DiskLow)
    });
    println!("{:?}", ide.text_index_state());
    let r = search(&mut ide, &q("alpha1 beta", false, false));
    assert_eq!(r.hits.len(), 20);
    let id = ide.open_file(&f.root.join("src/other.rs")).unwrap();
    ide.edit(id, EditCommand::Type("// typed\n".into()));
    ide.save(id).unwrap();
    assert_eq!(search(&mut ide, &q("// typed", false, false)).hits.len(), 1);

    drop(file);
    fs::remove_file(&filler).unwrap();
    ide.set_text_index(true).unwrap();
    settled(&mut ide, "the index with room again");
    assert_eq!(ide.text_index_state(), TextIndexState::On);
    let r = search(&mut ide, &q("alpha1 beta", false, false));
    assert!(r.files_skipped > 0 && r.hits.len() == 20, "{r:?}");
}

/// Past its size limit the index notes further files only; they are found.
#[test]
fn an_index_at_its_size_limit_still_finds_everything() {
    let f = fixture();
    let mut scan = ide(&f, false, "config-scan");
    let mut full = Ide::new(IdeOptions::new(ConfigPaths::at(f.base.join("config"))));
    full.set_index_limits_for_test(IndexLimits {
        max_store_bytes: 0,
        ..IndexLimits::default()
    });
    full.open_workspace(&f.root).unwrap();
    settled(&mut full, "indexing");
    let status = full.indexing_status().unwrap();
    assert!(!status.incomplete(), "{:?}", status.limits);
    assert!(status.limit_lines()[0].contains("size limit"));
    for query in ["alpha1 beta", "needle", "nowhere at all"] {
        let r = same(&mut full, &mut scan, &q(query, false, false));
        assert_eq!(r.files_skipped, 0);
    }
}

/// Without a cache folder the other indexes are kept in memory; one of all
/// text would be too large for that.
#[cfg(unix)]
#[test]
fn no_text_index_is_kept_in_memory() {
    let f = fixture();
    let config = f.base.join("config");
    fs::create_dir_all(config.join("cache")).unwrap();
    // A file where the folder of the stores should be.
    fs::write(config.join("cache/index"), "").unwrap();
    let mut ide = ide_reopen(&f, "config");
    settled(&mut ide, "indexing");
    assert_eq!(ide.text_index_state(), TextIndexState::NotOnDisk);
    let r = search(&mut ide, &q("alpha1 beta", false, false));
    assert!(!r.index_used && r.hits.len() == 20);
    assert!(ide.symbol_index_enabled());
}

/// Unused space goes back on request, with every index kept.
#[test]
fn unused_space_is_given_back_on_request() {
    let f = fixture();
    let mut ide = ide_reopen(&f, "config");
    settled(&mut ide, "indexing");
    ide.reclaim_index_space().unwrap();
    until(&mut ide, "the space", |ide| {
        let mut all = told(ide).into_iter();
        all.any(|(_, t)| t.starts_with("Gave ") || t.starts_with("There was no"))
    });
    settled(&mut ide, "indexing again");
    let status = ide.indexing_status().unwrap();
    assert_eq!(status.indexed, 0, "nothing is read again");
    let r = search(&mut ide, &q("alpha1 beta", false, false));
    assert!(r.files_skipped > 0 && r.hits.len() == 20, "{r:?}");
}

/// Processor time of this process so far, in seconds.
#[cfg(target_os = "linux")]
fn processor_seconds() -> f64 {
    let stat = fs::read_to_string("/proc/self/stat").unwrap();
    let fields: Vec<&str> = stat
        .rsplit_once(')')
        .unwrap()
        .1
        .split_whitespace()
        .collect();
    (fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap()) / 100.0
}

/// What the default costs a session on a corpus entry: opening the folder,
/// each turn of the main thread and each typed letter while the index is
/// built, processor time and disk. Run like the measurement above, with
/// `measure_the_default`.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "advisory measurement on a corpus entry"]
fn measure_the_default_on_a_corpus_entry() {
    let Some(corpus) = std::env::var_os("SORITE_INDEX_CORPUS") else {
        eprintln!("set SORITE_INDEX_CORPUS");
        return;
    };
    let root = ide_core::workspace::canonicalize(Path::new(&corpus)).unwrap();
    for typing in [false, true] {
        for on in [false, true, true, false] {
            let dir = tempfile::tempdir().unwrap();
            let own = tempfile::tempdir().unwrap();
            let scratch = own.path().join("typed.txt");
            fs::write(&scratch, "\n").unwrap();
            if !on {
                fs::write(
                    dir.path().join("settings.toml"),
                    "[search]\ntext_index = false\ndefaults = 2\n",
                )
                .unwrap();
            }
            let cpu = processor_seconds();
            let t = Instant::now();
            let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(dir.path())));
            ide.open_workspace(&root).unwrap();
            let id = ide.open_file(&scratch).unwrap();
            let open = t.elapsed();
            let (mut turns, mut keys) = (Vec::new(), Vec::new());
            let limit = Duration::from_secs(if typing { 5 } else { 120 });
            while t.elapsed() < limit && (typing || !ide.indexing_idle()) {
                let turn = Instant::now();
                ide.poll(Instant::now());
                turns.push(turn.elapsed().as_secs_f64() * 1000.0);
                if typing && turns.len() % 6 == 0 {
                    let key = Instant::now();
                    ide.edit(id, EditCommand::Type("x".into()));
                    keys.push(key.elapsed().as_secs_f64() * 1000.0);
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            let end = |mut v: Vec<f64>| {
                v.sort_by(f64::total_cmp);
                let at = |q: f64| v.get((v.len() as f64 * q) as usize).copied();
                format!(
                    "p95 {:.2} max {:.2} ms",
                    at(0.95).unwrap_or(0.0),
                    v.last().copied().unwrap_or(0.0)
                )
            };
            eprintln!(
                "text index {on}, typing {typing}: open {:.1} ms; idle after {:.1} s; turns {}; keys {}; processor {:.1} s; {:.1} MiB on disk",
                open.as_secs_f64() * 1000.0,
                t.elapsed().as_secs_f64(),
                end(turns),
                end(keys),
                processor_seconds() - cpu,
                dir_bytes(dir.path()) as f64 / 1048576.0
            );
            ide.shutdown();
        }
    }
}
