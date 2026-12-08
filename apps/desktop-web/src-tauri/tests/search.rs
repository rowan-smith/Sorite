//! Quick open and find in files through the host: the core's background
//! walks, answered at once and announced with `searchChanged`.

use std::fs;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::editing::WireQuery;
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::{BridgeError, Event};
use sorite_web::search::{QuickOpenReply, WireSearch};

fn start() -> (
    tempfile::TempDir,
    OwnerHandle,
    String,
    mpsc::Receiver<Event>,
) {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("src/parser")).unwrap();
    fs::create_dir_all(ws.join("node_modules/pkg")).unwrap();
    fs::write(
        ws.join("src/parser/lexer.rs"),
        "// 😀 needle\nfn lex() {}\n",
    )
    .unwrap();
    fs::write(ws.join("src/main.rs"), "fn main() { needle(); }\n").unwrap();
    fs::write(ws.join("README.md"), "no match here\n").unwrap();
    fs::write(ws.join("node_modules/pkg/index.js"), "needle\n").unwrap();
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            Ok(())
        })
        .unwrap();
    (dir, owner, g, events)
}

/// Ask until `f` answers, waiting for events between; also says whether
/// `searchChanged` arrived meanwhile.
fn until<T>(events: &mpsc::Receiver<Event>, mut f: impl FnMut() -> Option<T>) -> (T, bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut announced = false;
    loop {
        if let Some(v) = f() {
            // The event may still be on its way.
            while let Ok(e) = events.recv_timeout(Duration::from_millis(300)) {
                announced |= e == Event::SearchChanged;
            }
            return (v, announced);
        }
        assert!(Instant::now() < deadline, "timed out");
        if let Ok(e) = events.recv_timeout(Duration::from_millis(200)) {
            announced |= e == Event::SearchChanged;
        }
    }
}

fn query(pattern: &str) -> WireQuery {
    WireQuery {
        pattern: pattern.into(),
        regex: false,
        case_sensitive: false,
        whole_word: false,
        scope: None,
    }
}

#[test]
fn quick_open_lists_the_folder_once_then_matches_fuzzily() {
    let (_dir, owner, g, events) = start();
    let first = owner
        .call_blocking(&g, |o| o.quick_open("lex", 50))
        .unwrap();
    assert_eq!(
        first,
        QuickOpenReply {
            ready: false,
            paths: vec![]
        }
    );
    let (paths, announced) = until(&events, || {
        let reply = owner
            .call_blocking(&g, |o| o.quick_open("lex", 50))
            .unwrap();
        reply.ready.then_some(reply.paths)
    });
    assert!(announced, "searchChanged when the list arrives");
    assert_eq!(paths, ["src/parser/lexer.rs"]);
    let all = owner.call_blocking(&g, |o| o.quick_open("", 50)).unwrap();
    assert_eq!(
        all.paths.len(),
        3,
        "excluded folders are skipped: {:?}",
        all.paths
    );
    let err = owner
        .call_blocking(&g, |o| o.quick_open(&"x".repeat(2000), 5))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
}

#[test]
fn find_in_files_reports_hits_with_utf16_previews() {
    let (_dir, owner, g, events) = start();
    owner
        .call_blocking(&g, |o| o.search_workspace(&query("NEEDLE")))
        .unwrap();
    let ((hits, total), announced) = until(&events, || {
        match owner.call_blocking(&g, |o| Ok(o.search_results())).unwrap() {
            WireSearch::Done { hits, total, .. } => Some((hits, total)),
            WireSearch::Running { .. } => None,
            other => panic!("{other:?}"),
        }
    });
    assert!(announced);
    assert_eq!(total, 2, "{hits:?}");
    let mut paths: Vec<_> = hits.iter().map(|h| h.path.as_str()).collect();
    paths.sort();
    assert_eq!(paths, ["src/main.rs", "src/parser/lexer.rs"]);
    let lexer = hits.iter().find(|h| h.path.ends_with("lexer.rs")).unwrap();
    assert_eq!((lexer.line, lexer.column), (0, 5), "characters, not bytes");
    let units: Vec<u16> = lexer.preview.encode_utf16().collect();
    assert_eq!(
        String::from_utf16(&units[lexer.from..lexer.to]).unwrap(),
        "needle"
    );

    let mut bad = query("(");
    bad.regex = true;
    let err = owner
        .call_blocking(&g, move |o| o.search_workspace(&bad))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let err = owner
        .call_blocking(&g, |o| o.search_workspace(&query("")))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    owner
        .call_blocking(&g, |o| {
            o.cancel_search();
            Ok(())
        })
        .unwrap();
}

/// Phase 3 003: the scope travels with the query, wire paths and the
/// running state carry partial hits.
#[test]
fn find_in_files_takes_a_scope_from_the_page() {
    let (_dir, owner, g, events) = start();
    let q: WireQuery = serde_json::from_value(serde_json::json!({
        "pattern": "needle",
        "regex": false,
        "caseSensitive": false,
        "wholeWord": false,
        "scope": {"include": ["src/parser/**"], "exclude": [], "includeIgnored": false}
    }))
    .unwrap();
    owner
        .call_blocking(&g, move |o| o.search_workspace(&q))
        .unwrap();
    let (hits, _) = until(&events, || {
        match owner.call_blocking(&g, |o| Ok(o.search_results())).unwrap() {
            WireSearch::Done { hits, .. } => Some(hits),
            WireSearch::Running { hits, total, .. } => {
                assert!(hits.len() <= total);
                None
            }
            other => panic!("{other:?}"),
        }
    });
    let paths: Vec<_> = hits.iter().map(|h| h.path.as_str()).collect();
    assert_eq!(paths, ["src/parser/lexer.rs"]);
    // Unknown scope fields and bad patterns are refused.
    let unknown = serde_json::from_value::<WireQuery>(serde_json::json!({
        "pattern": "x", "regex": false, "caseSensitive": false, "wholeWord": false,
        "scope": {"include": [], "exclude": [], "includeIgnored": false, "path": "/etc"}
    }));
    assert!(unknown.is_err());
    let mut bad = query("needle");
    bad.scope = Some(sorite_web::editing::WireSearchScope {
        include: vec!["[".into()],
        ..Default::default()
    });
    let err = owner
        .call_blocking(&g, move |o| o.search_workspace(&bad))
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
}
