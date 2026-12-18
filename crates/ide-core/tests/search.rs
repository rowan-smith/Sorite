//! Find/replace, workspace search, quick open and go to line.

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::search::{SearchLimits, SearchQuery, SearchState};
use ide_core::text::{Selection, TextPosition};
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("project");
    fs::create_dir_all(root.join("src/nested")).unwrap();
    fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    fs::write(
        root.join("src/a.rs"),
        "let needle = 1;\nlet other = needle;\n",
    )
    .unwrap();
    fs::write(root.join("src/nested/b.rs"), "// Needle in caps\n").unwrap();
    fs::write(root.join("node_modules/pkg/index.js"), "needle\n").unwrap();
    fs::write(root.join("image.bin"), b"needle\0\x01\x02").unwrap();
    fs::write(root.join("README.md"), "no match here\n").unwrap();
    Fixture {
        config: base.join("config"),
        root,
        _dir: dir,
    }
}

fn ide(f: &Fixture) -> Ide {
    let mut ide = Ide::new(IdeOptions::new(ConfigPaths::at(&f.config)));
    ide.open_workspace(&f.root).unwrap();
    ide
}

fn wait_done(ide: &mut Ide) -> ide_core::search::SearchResults {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(50));
        if let SearchState::Done(results) = ide.search_state() {
            return results.clone();
        }
        assert!(Instant::now() < deadline, "{:?}", ide.search_state());
    }
}

#[test]
fn find_and_replace_in_a_document() {
    let f = fixture();
    let mut ide = ide(&f);
    let a = ide.open_file(&f.root.join("src/a.rs")).unwrap();
    let q = SearchQuery {
        pattern: "needle".into(),
        whole_word: true,
        ..SearchQuery::default()
    };
    assert_eq!(ide.find_in_document(a, &q).unwrap(), vec![4..10, 28..34]);

    // Next match from the start, then wrap around.
    ide.set_selection(a, Selection::caret(0));
    assert!(ide.find_next(a, &q, false).unwrap());
    assert_eq!(ide.document(a).unwrap().selection, Selection::new(4, 10));
    ide.find_next(a, &q, false).unwrap();
    ide.find_next(a, &q, false).unwrap();
    assert_eq!(
        ide.document(a).unwrap().selection,
        Selection::new(4, 10),
        "wraps"
    );

    // Replace the selected match only, then all remaining as one undo.
    assert!(ide.replace_next(a, &q, "pin").unwrap());
    assert_eq!(
        ide.document(a).unwrap().text.text(),
        "let pin = 1;\nlet other = needle;\n"
    );
    assert_eq!(ide.replace_all(a, &q, "pin").unwrap(), 1);
    let regex = SearchQuery {
        pattern: r"let (\w+)".into(),
        regex: true,
        case_sensitive: true,
        ..SearchQuery::default()
    };
    assert_eq!(ide.replace_all(a, &regex, "const $1").unwrap(), 2);
    assert_eq!(
        ide.document(a).unwrap().text.text(),
        "const pin = 1;\nconst other = pin;\n"
    );
    ide.undo(a);
    assert_eq!(
        ide.document(a).unwrap().text.text(),
        "let pin = 1;\nlet other = pin;\n",
        "replace all is one undo step"
    );
}

#[test]
fn replace_match_replaces_only_a_current_match_and_keeps_the_selection() {
    let f = fixture();
    let mut ide = ide(&f);
    let a = ide.open_file(&f.root.join("src/a.rs")).unwrap();
    let q = SearchQuery {
        pattern: r"(n)eedle".into(),
        regex: true,
        ..SearchQuery::default()
    };
    ide.set_selection(a, Selection::caret(1));
    assert!(
        !ide.replace_match(a, &q, 5..10, "x").unwrap(),
        "not a match"
    );
    assert!(ide.replace_match(a, &q, 28..34, "${1}ail").unwrap());
    assert_eq!(
        ide.document(a).unwrap().text.text(),
        "let needle = 1;\nlet other = nail;\n"
    );
    assert_eq!(ide.document(a).unwrap().selection, Selection::caret(1));
    ide.undo(a);
    assert_eq!(
        ide.document(a).unwrap().text.text(),
        "let needle = 1;\nlet other = needle;\n"
    );
}

#[test]
fn workspace_search_respects_exclusions_binaries_and_limits() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.search_workspace(&SearchQuery::literal("needle"), SearchLimits::default())
        .unwrap();
    let results = wait_done(&mut ide);
    let mut found: Vec<_> = results
        .hits
        .iter()
        .map(|h| {
            (
                h.path.strip_prefix(&f.root).unwrap().to_owned(),
                h.line,
                (h.columns.start, h.columns.end),
            )
        })
        .collect();
    found.sort();
    assert_eq!(
        found,
        vec![
            (PathBuf::from("src/a.rs"), 0, (4, 10)),
            (PathBuf::from("src/a.rs"), 1, (12, 18)),
            (PathBuf::from("src/nested/b.rs"), 0, (3, 9)),
        ],
        "node_modules and the binary file are skipped"
    );
    assert!(results.truncated.is_none());

    ide.search_workspace(
        &SearchQuery::literal("needle"),
        SearchLimits {
            max_matches: 1,
            ..SearchLimits::default()
        },
    )
    .unwrap();
    let results = wait_done(&mut ide);
    assert_eq!(results.hits.len(), 1);
    assert!(results.truncated.is_some());
}

#[cfg(unix)]
#[test]
fn workspace_search_never_follows_links() {
    let f = fixture();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.rs"), "needle\n").unwrap();
    std::os::unix::fs::symlink(outside.path(), f.root.join("linked")).unwrap();
    std::os::unix::fs::symlink(f.root.join("src"), f.root.join("src/nested/loop")).unwrap();
    let mut ide = ide(&f);
    ide.search_workspace(&SearchQuery::literal("needle"), SearchLimits::default())
        .unwrap();
    let results = wait_done(&mut ide);
    assert!(
        results
            .hits
            .iter()
            .all(|h| h.path.starts_with(f.root.join("src")))
    );
    assert_eq!(results.hits.len(), 3);
}

#[test]
fn a_cancelled_or_superseded_search_reports_nothing() {
    let f = fixture();
    let mut ide = ide(&f);
    ide.occupy_background_for_test(Duration::from_millis(200));
    ide.occupy_background_for_test(Duration::from_millis(200));
    ide.search_workspace(&SearchQuery::literal("needle"), SearchLimits::default())
        .unwrap();
    assert_eq!(ide.search_state(), &SearchState::Running);
    ide.cancel_search();
    assert_eq!(ide.search_state(), &SearchState::Idle);
    ide.wait_for_background(Duration::from_secs(10));
    ide.poll(Instant::now());
    assert_eq!(
        ide.search_state(),
        &SearchState::Idle,
        "late results dropped"
    );

    // A second search replaces the first.
    ide.search_workspace(&SearchQuery::literal("needle"), SearchLimits::default())
        .unwrap();
    ide.search_workspace(&SearchQuery::literal("caps"), SearchLimits::default())
        .unwrap();
    let results = wait_done(&mut ide);
    assert_eq!(results.hits.len(), 1);
    assert!(results.hits[0].preview.contains("caps"));
}

#[test]
fn replace_in_files_is_a_reviewable_checked_proposal() {
    let f = fixture();
    let mut ide = ide(&f);
    // One file open with unsaved edits elsewhere in it.
    let a = ide.open_file(&f.root.join("src/a.rs")).unwrap();
    ide.set_selection(a, Selection::caret(0));
    ide.edit(a, ide_core::text::EditCommand::Type("// top\n".into()));
    let q = SearchQuery::literal("needle");
    ide.search_workspace(&q, SearchLimits::default()).unwrap();
    wait_done(&mut ide);
    let p = ide.proposal_from_search(&q, "pin").unwrap();
    assert_eq!(p.changes.len(), 2);

    // Phase 3 003: the open file is searched as edited, so its hits line
    // up with the buffer (one line lower) and the proposal previews.
    let preview = ide.preview_proposal(&p).unwrap();
    let a_edits = &preview
        .iter()
        .find(|f| f.path.ends_with("a.rs"))
        .unwrap()
        .edits;
    assert!(!a_edits.is_empty());
    let a_hit = match ide.search_state() {
        SearchState::Done(r) => {
            r.hits
                .iter()
                .find(|h| h.path.ends_with("a.rs"))
                .unwrap()
                .line
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(a_hit, 1, "the typed line moved the match down");

    // Saved, the same search finds the same lines on disk.
    ide.save(a).unwrap();
    ide.search_workspace(&q, SearchLimits::default()).unwrap();
    wait_done(&mut ide);
    let p = ide.proposal_from_search(&q, "pin").unwrap();
    let preview = ide.preview_proposal(&p).unwrap();
    let b = preview.iter().find(|f| f.path.ends_with("b.rs")).unwrap();
    assert_eq!(b.edits[0].before, "// Needle in caps");
    assert_eq!(b.edits[0].after, "// pin in caps");

    // Accept everything except the file that is not open.
    let skip = preview
        .iter()
        .find(|f| f.path.ends_with("b.rs"))
        .unwrap()
        .change;
    ide.apply_proposal(&p, &|change, _| change != skip).unwrap();
    assert_eq!(
        ide.document(a).unwrap().text.text(),
        "// top\nlet pin = 1;\nlet other = pin;\n"
    );
    assert_eq!(
        fs::read_to_string(f.root.join("src/nested/b.rs")).unwrap(),
        "// Needle in caps\n"
    );
}

#[test]
fn quick_open_and_go_to_line() {
    let f = fixture();
    let mut ide = ide(&f);
    assert!(
        ide.quick_open("a", 10).is_empty(),
        "nothing before the list"
    );
    ide.request_file_list().unwrap();
    ide.wait_for_background(Duration::from_secs(10));
    ide.poll(Instant::now());
    let hits = ide.quick_open("ars", 10);
    assert_eq!(hits.first(), Some(&f.root.join("src/a.rs")));
    assert!(
        !ide.quick_open("index", 10)
            .iter()
            .any(|p| p.starts_with(f.root.join("node_modules")))
    );

    // A path typed with '/' finds a nested file on every platform (the
    // platform separator is not part of the scored text); on Windows a
    // typed '\\' counts as '/'.
    let nested = f.root.join("src").join("nested").join("b.rs");
    assert_eq!(ide.quick_open("src/nested/b.rs", 10).first(), Some(&nested));
    if cfg!(windows) {
        assert_eq!(
            ide.quick_open("src\\nested\\b.rs", 10).first(),
            Some(&nested)
        );
    }

    let a = ide.open_file(&f.root.join("src/a.rs")).unwrap();
    ide.go_to_line(a, 2, Some(5));
    let doc = ide.document(a).unwrap();
    assert_eq!(
        doc.text.char_to_position(doc.selection.head),
        TextPosition::new(1, 4)
    );
    ide.go_to_line(a, 999, None);
    let doc = ide.document(a).unwrap();
    assert_eq!(doc.text.char_to_position(doc.selection.head).line, 2);
}
