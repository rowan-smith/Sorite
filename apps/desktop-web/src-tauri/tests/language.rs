//! Language features over the bridge, against the core with the
//! deterministic fake language server (`ide-fake-lsp --semantic`, built
//! from the main workspace): diagnostics and problems; completion, hover
//! and signature help triggered by replica typing.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ide_core::languages::LanguageId;
use ide_core::languages::lsp::ServerConfig;
use sorite_web::diagnostics::WireSeverity;
use sorite_web::documents::{SyncReply, WireChange, WireHint, WireUpdate};
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::Event;
use sorite_web::semantics::{
    SemanticReply, SemanticState, WireSemanticAction, WireSemanticRequest,
};

/// Build the fake server in the main workspace and return its path.
fn fake_server() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let out = Command::new(env!("CARGO"))
        .current_dir(&root)
        .args([
            "build",
            "-q",
            "-p",
            "ide-languages",
            "--bin",
            "ide-fake-lsp",
            "--message-format=json",
        ])
        .output()
        .expect("cargo build");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| v["executable"].as_str().map(PathBuf::from))
        .find(|p| p.file_stem().is_some_and(|s| s == "ide-fake-lsp"))
        .expect("fake server executable")
}

struct Session {
    _dir: tempfile::TempDir,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

/// A trusted Rust folder served by the fake server.
fn session(files: &[(&str, &str)]) -> Session {
    let dir = tempfile::tempdir().unwrap();
    let ws = dir.path().join("ws");
    fs::create_dir_all(ws.join("src")).unwrap();
    for (name, text) in files {
        fs::write(ws.join(name), text).unwrap();
    }
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(ws),
        server_overrides: vec![(
            LanguageId::new("rust"),
            Some(ServerConfig {
                id: "fake".into(),
                command: fake_server(),
                args: vec!["--semantic".into()],
                settings: None,
            }),
        )],
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            // Language servers run only in a trusted folder; the native
            // confirmation is the app's, not the session's.
            o.ide.set_workspace_trust(true).unwrap();
            Ok(())
        })
        .unwrap();
    Session {
        _dir: dir,
        owner,
        g,
        events,
    }
}

/// Wait for an event (the owner polls the core when the server answers).
fn wait_for(events: &mpsc::Receiver<Event>, what: &str, mut f: impl FnMut(&Event) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        if let Ok(e) = events.recv_timeout(left)
            && f(&e)
        {
            return;
        }
    }
    panic!("timed out waiting for {what}");
}

#[test]
fn diagnostics_reach_the_editor_and_the_problems_panel() {
    let s = session(&[
        (
            "Cargo.toml",
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
        ),
        (
            "src/main.rs",
            "// 😀\nfn main() { ERROR }\n// PUBLISH_OTHER\n",
        ),
    ]);
    let (owner, g) = (&s.owner, &s.g);
    let opened = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    // Each publish is announced; ask until the error is there.
    let doc = opened.doc.clone();
    let mut reply = None;
    for _ in 0..10 {
        wait_for(&s.events, "diagnosticsChanged", |e| {
            matches!(e, Event::DiagnosticsChanged)
        });
        let d = doc.clone();
        let r = owner
            .call_blocking(g, move |o| o.document_diagnostics(&d))
            .unwrap();
        if r.items.iter().any(|d| d.severity == WireSeverity::Error) {
            reply = Some(r);
            break;
        }
    }
    let reply = reply.expect("an error diagnostic for ERROR");
    assert_eq!(reply.revision, opened.state.revision);
    let error = reply
        .items
        .iter()
        .find(|d| d.severity == WireSeverity::Error)
        .unwrap();
    // UTF-16: the emoji on the first line counts two units.
    let at = "// 😀\nfn main() { ".encode_utf16().count();
    assert_eq!((error.from, error.to), (at, at + 5), "{reply:?}");

    let problems = owner.call_blocking(g, |o| o.problems()).unwrap();
    let main = problems
        .files
        .iter()
        .find(|f| f.path == "src/main.rs")
        .expect("main.rs listed");
    assert_eq!(main.doc.as_deref(), Some(doc.as_str()));
    assert_eq!((main.problems[0].line, main.problems[0].character), (1, 12));
    let other = problems
        .files
        .iter()
        .find(|f| f.path == "src/other.rs")
        .expect("a closed file's problems are listed");
    assert_eq!(other.doc, None);
    assert!(!problems.truncated);
}

fn typed(at: usize, text: &str, caret: usize) -> WireUpdate {
    WireUpdate {
        changes: vec![WireChange {
            from: at,
            to: at,
            insert: text.into(),
        }],
        hint: WireHint::Typing,
        seal: false,
        selection: Some((caret, caret)),
        secondary: None,
    }
}

/// Apply updates at `base`; returns the new revision.
fn sync(s: &Session, doc: &str, base: &str, updates: Vec<WireUpdate>) -> String {
    let (d, b) = (doc.to_owned(), base.to_owned());
    let reply = s
        .owner
        .call_blocking(&s.g, move |o| o.sync_document(&d, &b, None, updates))
        .unwrap();
    let SyncReply::Applied { state } = reply else {
        panic!("{reply:?}")
    };
    state.revision
}

/// Pull the popups after each `semanticChanged` for `doc` until `ok`.
fn state_until(
    s: &Session,
    doc: &str,
    what: &str,
    ok: impl Fn(&SemanticState) -> bool,
) -> SemanticState {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let d = doc.to_owned();
        let state = s
            .owner
            .call_blocking(&s.g, move |o| o.semantic_state(&d))
            .unwrap();
        if ok(&state) {
            return state;
        }
        let left = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or_else(|| panic!("timed out waiting for {what}: {state:?}"));
        let _ = s.events.recv_timeout(left.min(Duration::from_millis(500)));
    }
}

#[test]
fn typing_triggers_completion_signature_help_and_hover_answers() {
    let text = "fn alpha_one(a: i32, b: i32) {}\n// 😀\nfn main() {\n    \n}\n";
    let s = session(&[
        (
            "Cargo.toml",
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
        ),
        ("src/main.rs", text),
    ]);
    let (owner, g) = (&s.owner, &s.g);
    let opened = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    let doc = opened.doc.clone();
    let caret = text.find("    \n}").unwrap() + 4;
    let caret = text[..caret].encode_utf16().count();

    // Wait until the server is up (its capabilities decide the triggers).
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let (d, r) = (doc.clone(), opened.state.revision.clone());
        let reply = owner
            .call_blocking(g, move |o| {
                o.semantic_request(&d, &r, &WireSemanticRequest::SignatureHelp)
            })
            .unwrap();
        if reply == SemanticReply::Requested {
            break;
        }
        assert!(Instant::now() < deadline, "server not ready: {reply:?}");
        std::thread::sleep(Duration::from_millis(50));
    }

    // Typing an identifier asks for completion after the core's delay;
    // the editor hears `semanticChanged` and pulls the list.
    let revision = sync(
        &s,
        &doc,
        &opened.state.revision,
        vec![
            typed(caret, "a", caret + 1),
            typed(caret + 1, "l", caret + 2),
        ],
    );
    let state = state_until(&s, &doc, "completion", |st| {
        st.completion
            .as_ref()
            .is_some_and(|c| !c.loading && c.entries.iter().any(|e| e.label == "alpha_one"))
    });
    let completion = state.completion.unwrap();
    assert_eq!(completion.anchor, caret, "anchor in UTF-16");
    assert_eq!(state.revision, revision);
    let index = completion
        .entries
        .iter()
        .position(|e| e.label == "alpha_one")
        .unwrap();
    let d = doc.clone();
    let delta = index as isize - completion.selected as isize;
    owner
        .call_blocking(g, move |o| {
            o.semantic_action(&d, &WireSemanticAction::Select { delta })
        })
        .unwrap();
    let d = doc.clone();
    owner
        .call_blocking(g, move |o| {
            o.semantic_action(&d, &WireSemanticAction::Accept)
        })
        .unwrap();
    // The accepted item (after resolve) is a core edit: a backend change.
    wait_for(
        &s.events,
        "documentChanged",
        |e| matches!(e, Event::DocumentChanged { doc: d, .. } if *d == doc),
    );
    let d = doc.clone();
    let snapshot = owner
        .call_blocking(g, move |o| o.document_snapshot(&d))
        .unwrap();
    assert!(
        snapshot.text.contains("\n    alpha_one\n}"),
        "{}",
        snapshot.text
    );
    let after = caret + "alpha_one".len();
    assert_eq!(snapshot.state.selection, (after, after));

    // `(` is a signature-help trigger; the active parameter is UTF-16
    // within the label.
    let revision = sync(
        &s,
        &doc,
        &snapshot.state.revision,
        vec![typed(after, "(", after + 1)],
    );
    let state = state_until(&s, &doc, "signature help", |st| st.signature.is_some());
    let signature = state.signature.unwrap();
    assert_eq!(signature.label, "fn alpha_one(a: i32, b: i32)");
    assert_eq!(signature.active, Some((13, 19)));

    // Hover at a confirmed revision; a stale revision is refused.
    let d = doc.clone();
    let stale = owner
        .call_blocking(g, move |o| {
            o.semantic_request(&d, "1", &WireSemanticRequest::Hover { at: 4 })
        })
        .unwrap();
    assert_eq!(stale, SemanticReply::Stale);
    let (d, r) = (doc.clone(), revision.clone());
    let reply = owner
        .call_blocking(g, move |o| {
            o.semantic_request(&d, &r, &WireSemanticRequest::Hover { at: 4 })
        })
        .unwrap();
    assert_eq!(reply, SemanticReply::Requested);
    let state = state_until(&s, &doc, "hover", |st| st.hover.is_some());
    let hover = state.hover.unwrap();
    assert_eq!(hover.at, 4);
    assert!(
        hover.text.contains("fn alpha_one(a: i32, b: i32)"),
        "{}",
        hover.text
    );
    let d = doc.clone();
    owner
        .call_blocking(g, move |o| {
            o.semantic_action(&d, &WireSemanticAction::CloseHover)
        })
        .unwrap();
    let state = state_until(&s, &doc, "hover closed", |st| st.hover.is_none());
    assert!(state.signature.is_some(), "other popups stay");

    // Moving the caret away (a selection-only update) closes signature help.
    sync(
        &s,
        &doc,
        &revision,
        vec![WireUpdate {
            changes: vec![],
            hint: WireHint::Standalone,
            seal: false,
            selection: Some((0, 0)),
            secondary: None,
        }],
    );
    state_until(&s, &doc, "signature closed", |st| st.signature.is_none());
}
