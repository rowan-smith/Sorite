//! P4-018 acceptance measurement: replace across 1,000 files of the
//! largest corpus entry previews, applies and undoes as one step, timed.
//!
//! Ignored: needs the corpus checkouts (`tools/perf/corpus.py fetch`).
//! The entry is copied to a temporary folder first, so the cache is never
//! edited. Run:
//!
//! ```text
//! SORITE_CORPUS=~/.cache/sorite-corpus \
//!   cargo test -p ide-core --features testing --release \
//!   --test search_replace_corpus -- --ignored --nocapture
//! ```

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::search::{ReplaceOptions, SearchLimits, SearchQuery, SearchState};
use ide_core::search_targets::SearchTarget;
use ide_core::{Ide, IdeOptions};

const ENTRY: &str = "polyglot-monorepo";
const PHRASE: &str = "Licensed to the Apache Software Foundation (ASF)";
const FILES: usize = 1000;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let kind = entry.file_type().unwrap();
        let target = to.join(entry.file_name());
        if kind.is_dir() {
            copy(&entry.path(), &target);
        } else if kind.is_file() {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn ms(d: Duration) -> String {
    format!("{:.0} ms", d.as_secs_f64() * 1000.0)
}

#[test]
#[ignore = "needs SORITE_CORPUS (the corpus checkouts)"]
fn replace_across_a_thousand_files_is_one_step() {
    let corpus = PathBuf::from(std::env::var("SORITE_CORPUS").expect("SORITE_CORPUS"));
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join(ENTRY);
    copy(&corpus.join(ENTRY), &root);
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(base.join("config"))));
    ide.open_workspace(&root).unwrap();

    let query = SearchQuery {
        case_sensitive: true,
        ..SearchQuery::literal(PHRASE)
    };
    let limits = SearchLimits {
        max_matches: 20_000,
        ..SearchLimits::default()
    };
    let t = Instant::now();
    ide.search_in(&query, &SearchTarget::Workspace, limits)
        .unwrap();
    let results = loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
        if let SearchState::Done(r) = ide.search_state() {
            break r.clone();
        }
    };
    let search = t.elapsed();
    let files: BTreeSet<&PathBuf> = results.hits.iter().map(|h| &h.path).collect();
    assert!(files.len() >= FILES, "only {} files match", files.len());
    // The first 1,000 files take part; the rest are left out (per-match
    // inclusion at scale).
    let chosen: HashSet<&PathBuf> = files.iter().copied().take(FILES).collect();
    let excluded = results
        .hits
        .iter()
        .filter(|h| !chosen.contains(&h.path))
        .map(|h| (h.path.clone(), h.line, h.columns.start))
        .collect();
    let options = ReplaceOptions {
        preserve_case: false,
        excluded,
    };

    let t = Instant::now();
    let proposal = ide
        .proposal_from_search_with(&query, "Licensed to the ASF", &options)
        .unwrap();
    let propose = t.elapsed();
    assert_eq!(proposal.changes.len(), FILES);
    let t = Instant::now();
    let reviewed = ide.preview_proposal(&proposal).unwrap();
    let preview = t.elapsed();
    let t = Instant::now();
    let id = ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    let apply = t.elapsed();
    let changed = ide
        .documents()
        .filter(|d| d.text.text().contains("Licensed to the ASF"))
        .count();
    assert_eq!(changed, FILES, "every chosen file changed in its buffer");
    assert_eq!(
        ide.transactions().last().map(|r| r.id),
        Some(id),
        "one transaction"
    );
    let t = Instant::now();
    ide.undo_transaction(id).unwrap();
    let undo = t.elapsed();
    assert!(
        ide.documents()
            .all(|d| !d.text.text().contains("Licensed to the ASF")),
        "one undo restores every file"
    );
    println!(
        "{ENTRY}: {} matching files ({} hits); replace in {FILES} files: search {}, proposal {}, preview {}, apply {}, undo {}",
        files.len(),
        results.hits.len(),
        ms(search),
        ms(propose),
        ms(preview),
        ms(apply),
        ms(undo)
    );
}
