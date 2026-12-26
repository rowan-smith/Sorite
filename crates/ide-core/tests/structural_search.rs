//! P4-019: structural search over a workspace, replace through the
//! reviewed transaction engine with one undo step, unsaved text, scopes,
//! cancellation, saved queries kept in the private session file, and
//! the language-server path refused when the server does not offer it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::search_targets::SearchTarget;
use ide_core::structural_search::{
    MatchOrigin, SavedQuery, SavedQueryKind, StructuralQuery, StructuralResults, StructuralState,
    structural_languages,
};
use ide_core::transaction::ChangeKind;
use ide_core::{Ide, IdeOptions};

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    ide: Ide,
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn wait(ide: &mut Ide, what: &str, mut done: impl FnMut(&Ide) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(ide) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ide.poll(Instant::now());
        ide.wait_for_background(Duration::from_millis(20));
    }
}

fn ide_at(root: &Path, config: &Path) -> Ide {
    let mut options = IdeOptions::new(ConfigPaths::at(config));
    options.watch.native = false;
    options.watch.poll_interval = Duration::from_millis(50);
    options.watch.debounce = Duration::from_millis(10);
    let mut ide = Ide::new(options);
    ide.open_workspace(root).unwrap();
    ide
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("work");
    for (path, text) in [
        (
            "src/main.rs",
            "fn main() {\n    let a = opt.unwrap();\n    let b = load(x).unwrap();\n    // opt.unwrap() in a comment\n    let s = \"opt.unwrap()\";\n}\n",
        ),
        ("src/lib.rs", "pub fn f() -> u8 { cell.get().unwrap() }\n"),
        ("tools/gen.rs", "fn g() { other.unwrap(); }\n"),
        ("script.py", "print(x)\nopt.unwrap()\n"),
    ] {
        write(&root.join(path), text);
    }
    let config = base.join("config");
    let ide = ide_at(&root, &config);
    Fixture {
        _dir: dir,
        root,
        config,
        ide,
    }
}

fn unwraps(replacement: Option<&str>) -> StructuralQuery {
    StructuralQuery {
        language: "rust".into(),
        pattern: "$e.unwrap()".into(),
        replacement: replacement.map(str::to_owned),
    }
}

fn finished(ide: &mut Ide) -> StructuralResults {
    wait(ide, "the structural search", |ide| {
        ide.structural_results()
            .is_some_and(|r| r.state != StructuralState::Running)
    });
    ide.structural_results().unwrap().clone()
}

fn found(r: &StructuralResults, root: &Path) -> Vec<(String, usize, String)> {
    let mut out: Vec<_> = r
        .hits
        .iter()
        .map(|h| {
            (
                h.path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
                h.line,
                h.text.clone(),
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn the_supported_languages_are_the_code_grammars() {
    let languages = structural_languages();
    for name in [
        "rust",
        "python",
        "java",
        "c_sharp",
        "c",
        "cpp",
        "javascript",
        "typescript",
    ] {
        assert!(
            languages.contains(&name),
            "{name} missing from {languages:?}"
        );
    }
    assert!(!languages.contains(&"json"));
}

#[test]
fn syntax_matches_skip_comments_strings_and_other_languages() {
    let mut f = fixture();
    f.ide
        .start_structural_search(&unwraps(None), &SearchTarget::Workspace)
        .unwrap();
    let r = finished(&mut f.ide);
    assert_eq!(r.origin, MatchOrigin::Syntactic);
    assert_eq!(
        found(&r, &f.root),
        vec![
            ("src/lib.rs".into(), 0, "cell.get().unwrap()".into()),
            ("src/main.rs".into(), 1, "opt.unwrap()".into()),
            ("src/main.rs".into(), 2, "load(x).unwrap()".into()),
            ("tools/gen.rs".into(), 0, "other.unwrap()".into()),
        ]
    );
    assert_eq!(r.files_searched, 3, "only Rust files are parsed");
    let hit = r.hits.iter().find(|h| h.text == "opt.unwrap()").unwrap();
    assert_eq!(hit.captures, vec![("e".to_owned(), "opt".to_owned())]);
}

#[test]
fn scopes_and_unsaved_text_are_honoured() {
    let mut f = fixture();
    let main = f.root.join("src/main.rs");
    let doc = f.ide.open_file(&main).unwrap();
    let len = f.ide.document(doc).unwrap().text.len_chars();
    f.ide
        .set_selection(doc, ide_core::text::Selection::new(0, len));
    f.ide.edit(
        doc,
        ide_core::text::EditCommand::Type("fn main() { fresh.unwrap(); }\n".into()),
    );
    f.ide
        .start_structural_search(&unwraps(None), &SearchTarget::File { path: main.clone() })
        .unwrap();
    let r = finished(&mut f.ide);
    assert_eq!(
        found(&r, &f.root),
        vec![("src/main.rs".into(), 0, "fresh.unwrap()".into())],
        "the unsaved text is searched, and only the file"
    );
}

#[test]
fn replace_is_reviewed_labelled_and_undone_in_one_step() {
    let mut f = fixture();
    f.ide
        .start_structural_search(
            &unwraps(Some("$e.expect(\"checked\")")),
            &SearchTarget::Workspace,
        )
        .unwrap();
    let r = finished(&mut f.ide);
    assert_eq!(r.hits.len(), 4);
    assert_eq!(
        r.hits
            .iter()
            .find(|h| h.text == "load(x).unwrap()")
            .unwrap()
            .replacement
            .as_deref(),
        Some("load(x).expect(\"checked\")")
    );
    let proposal = f.ide.structural_replace_proposal().unwrap();
    assert_eq!(proposal.kind, ChangeKind::Syntactic);
    assert!(proposal.explanation.contains("not by meaning"));
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    let id = f
        .ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    assert!(f.ide.save_all().is_empty());
    let main = f.root.join("src/main.rs");
    wait(&mut f.ide, "saving", |_| {
        fs::read_to_string(&main).is_ok_and(|t| t.contains("expect"))
    });
    assert_eq!(
        fs::read_to_string(&main).unwrap(),
        "fn main() {\n    let a = opt.expect(\"checked\");\n    let b = load(x).expect(\"checked\");\n    // opt.unwrap() in a comment\n    let s = \"opt.unwrap()\";\n}\n",
        "comments and strings are left alone"
    );
    f.ide.undo_transaction(id).unwrap();
    for id in f.ide.documents().map(|d| d.id).collect::<Vec<_>>() {
        let text = f.ide.document(id).unwrap().text.text();
        assert!(!text.contains("checked"), "{text}");
    }
}

#[test]
fn a_replace_in_a_closed_file_with_windows_line_endings_is_applied() {
    let mut f = fixture();
    let lib = f.root.join("src/lib.rs");
    fs::write(
        &lib,
        "\u{feff}// one\r\n// two\r\nfn f() { cell.unwrap(); }\r\n",
    )
    .unwrap();
    f.ide
        .start_structural_search(&unwraps(Some("$e.expect(\"x\")")), &SearchTarget::Workspace)
        .unwrap();
    finished(&mut f.ide);
    let proposal = f.ide.structural_replace_proposal().unwrap();
    let reviewed = f.ide.preview_proposal(&proposal).unwrap();
    f.ide
        .apply_reviewed(&proposal, &|_, _| true, &reviewed)
        .unwrap();
    assert!(f.ide.save_all().is_empty());
    wait(&mut f.ide, "saving", |_| {
        fs::read_to_string(&lib).is_ok_and(|t| t.contains("expect"))
    });
    assert_eq!(
        fs::read_to_string(&lib).unwrap(),
        "\u{feff}// one\r\n// two\r\nfn f() { cell.expect(\"x\"); }\r\n"
    );
}

#[test]
fn a_replace_after_an_external_change_is_refused() {
    let mut f = fixture();
    f.ide
        .start_structural_search(&unwraps(Some("$e.expect(\"x\")")), &SearchTarget::Workspace)
        .unwrap();
    finished(&mut f.ide);
    let lib = f.root.join("src/lib.rs");
    fs::write(&lib, "pub fn f() -> u8 { 0 }\n").unwrap();
    let proposal = f.ide.structural_replace_proposal().unwrap();
    assert!(
        f.ide.preview_proposal(&proposal).is_err(),
        "the expected text no longer matches"
    );
}

#[test]
fn bad_patterns_and_templates_are_refused_before_searching() {
    let mut f = fixture();
    let bad = StructuralQuery {
        language: "rust".into(),
        pattern: "fn (".into(),
        replacement: None,
    };
    assert!(
        f.ide
            .start_structural_search(&bad, &SearchTarget::Workspace)
            .is_err()
    );
    let unknown = StructuralQuery {
        replacement: Some("$missing".into()),
        ..unwraps(None)
    };
    let e = f
        .ide
        .start_structural_search(&unknown, &SearchTarget::Workspace)
        .unwrap_err();
    assert!(e.contains("missing"), "{e}");
    let json = StructuralQuery {
        language: "json".into(),
        ..unwraps(None)
    };
    assert!(
        f.ide
            .start_structural_search(&json, &SearchTarget::Workspace)
            .is_err()
    );
    assert!(f.ide.structural_results().is_none());
}

#[test]
fn cancelling_drops_the_running_search() {
    let mut f = fixture();
    f.ide
        .start_structural_search(&unwraps(None), &SearchTarget::Workspace)
        .unwrap();
    f.ide.cancel_structural_search();
    assert!(f.ide.structural_results().is_none());
    // Nothing arrives later.
    for _ in 0..10 {
        f.ide.poll(Instant::now());
        f.ide.wait_for_background(Duration::from_millis(20));
    }
    assert!(f.ide.structural_results().is_none());
}

#[test]
fn saved_queries_and_history_live_in_the_session_file() {
    let mut f = fixture();
    let query = SavedQuery {
        name: "Unwraps".into(),
        kind: SavedQueryKind::Structural {
            query: unwraps(None),
        },
    };
    f.ide.save_query(query.clone()).unwrap();
    let symbols = SavedQuery {
        name: "Interfaces".into(),
        kind: SavedQueryKind::Symbols {
            query: "Repo".into(),
            kinds: vec!["interface".into()],
        },
    };
    f.ide.save_query(symbols.clone()).unwrap();
    f.ide.run_saved_query(&query).unwrap();
    finished(&mut f.ide);
    f.ide.shutdown();
    let mut again = ide_at(&f.root, &f.config);
    assert_eq!(again.saved_queries(), vec![query.clone(), symbols]);
    assert_eq!(again.structural_history(), vec![unwraps(None)]);
    again.delete_saved_query("Interfaces");
    assert_eq!(again.saved_queries(), vec![query]);
    again.clear_search_history();
    assert!(again.structural_history().is_empty());
}

#[test]
fn the_server_path_is_unavailable_without_a_server_that_offers_it() {
    let mut f = fixture();
    let doc = f.ide.open_file(&f.root.join("src/main.rs")).unwrap();
    assert!(!f.ide.semantic_structural_available(doc));
    assert!(f.ide.semantic_structural(doc, &unwraps(None)).is_err());
}

#[test]
fn a_saved_symbol_query_keeps_only_its_kinds() {
    let mut f = fixture();
    write(
        &f.root.join("src/repo.rs"),
        "pub trait Repo {}\npub struct RepoImpl;\npub fn repo_count() -> usize { 0 }\n",
    );
    // Reopen so the symbol index starts with the file.
    f.ide.shutdown();
    f.ide = ide_at(&f.root, &f.config);
    wait(&mut f.ide, "the symbol index", |ide| {
        ide.indexing_status().is_some() && ide.indexing_idle()
    });
    let query = SavedQuery {
        name: "Repositories".into(),
        kind: SavedQueryKind::Symbols {
            query: "Repo".into(),
            kinds: vec!["interface".into()],
        },
    };
    f.ide.run_saved_query(&query).unwrap();
    wait(&mut f.ide, "the symbol query", |ide| {
        ide.workspace_symbols()
            .is_some_and(|s| s.pending == 0 && !s.index_pending)
    });
    let s = f.ide.workspace_symbols().unwrap();
    assert_eq!(s.kinds, vec!["interface".to_owned()]);
    let names: Vec<_> = s.items.iter().map(|i| (i.kind, i.name.clone())).collect();
    assert_eq!(names, vec![("interface", "Repo".to_owned())]);
}

/// Advisory measurement on a corpus entry (P4-019 ledger):
/// `SORITE_CORPUS=~/.cache/sorite-corpus cargo test -p ide-core
/// --features testing --release --test structural_search -- --ignored
/// --nocapture`.
#[test]
#[ignore = "needs SORITE_CORPUS"]
fn measure_structural_search_on_a_corpus_entry() {
    let Some(corpus) = std::env::var_os("SORITE_CORPUS") else {
        return;
    };
    let corpus = PathBuf::from(corpus);
    for (entry, language, pattern) in [
        ("sorite", "rust", "$e.unwrap()"),
        ("js-small", "typescript", "console.log($a)"),
        ("python-medium", "python", "print($a)"),
        ("java-medium", "java", "$l.size() == 0"),
        ("dotnet-medium", "c_sharp", "Console.WriteLine($a)"),
        ("polyglot-monorepo", "cpp", "delete $p"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut ide = ide_at(&corpus.join(entry), &dir.path().join("config"));
        let query = StructuralQuery {
            language: language.into(),
            pattern: pattern.into(),
            replacement: None,
        };
        let started = Instant::now();
        ide.start_structural_search(&query, &SearchTarget::Workspace)
            .unwrap();
        let start_ms = started.elapsed().as_secs_f64() * 1000.0;
        let r = finished(&mut ide);
        println!(
            "{entry} {language} `{pattern}`: {} matches, {} files parsed, {} skipped, start {start_ms:.1} ms, total {} ms",
            r.hits.len(),
            r.files_searched,
            r.files_skipped,
            started.elapsed().as_millis()
        );
        assert_eq!(r.state, StructuralState::Done);
    }
}
