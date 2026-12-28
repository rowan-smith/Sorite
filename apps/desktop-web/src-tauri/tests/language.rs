//! Language features over the bridge, against the core with the
//! deterministic fake language server (`ide-fake-lsp --semantic`, built
//! from the main workspace): diagnostics and problems; completion, hover
//! and signature help triggered by replica typing; definition, references
//! and reviewed code actions.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ide_core::languages::LanguageId;
use ide_core::languages::lsp::ServerConfig;
use sorite_web::diagnostics::WireSeverity;
use sorite_web::documents::{SyncReply, WireChange, WireHint, WireUpdate};
use sorite_web::languages::WireService;
use sorite_web::navigation::{ReviewOutcome, WireLocationAction};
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
    session_with(files, |_| {})
}

/// As [`session`], after `setup` has written into the config folder.
fn session_with(files: &[(&str, &str)], setup: impl FnOnce(&Path)) -> Session {
    let dir = tempfile::tempdir().unwrap();
    setup(&dir.path().join("config"));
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
                inherit_env: Vec::new(),
                runtimes: Vec::new(),
                runtime_gap: None,
                env: Vec::new(),
                initialization_options: None,
                approved: None,
                client_commands: Vec::new(),
                startup: None,
                save_check: None,
                readiness: ide_core::languages::lsp::ServerReadiness::Running,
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

fn caret_at(s: &Session, doc: &str, base: &str, at: usize) -> String {
    sync(
        s,
        doc,
        base,
        vec![WireUpdate {
            changes: vec![],
            hint: WireHint::Standalone,
            seal: false,
            selection: Some((at, at)),
            secondary: None,
        }],
    )
}

fn request(s: &Session, doc: &str, revision: &str, request: WireSemanticRequest) -> SemanticReply {
    let (d, r) = (doc.to_owned(), revision.to_owned());
    s.owner
        .call_blocking(&s.g, move |o| o.semantic_request(&d, &r, &request))
        .unwrap()
}

#[test]
fn definition_references_and_reviewed_code_actions() {
    let main = "fn main() { helper(); ERROR }\n";
    let s = session(&[
        (
            "Cargo.toml",
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
        ),
        ("src/main.rs", main),
        ("src/lib.rs", "// 😀\nfn helper() {}\n"),
    ]);
    let (owner, g) = (&s.owner, &s.g);
    let lib = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/lib.rs", None, r))
        .unwrap();
    let opened = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    let doc = opened.doc.clone();
    // The ERROR diagnostic also shows the server is up.
    for _ in 0..10 {
        wait_for(&s.events, "diagnosticsChanged", |e| {
            matches!(e, Event::DiagnosticsChanged)
        });
        let d = doc.clone();
        let r = owner
            .call_blocking(g, move |o| o.document_diagnostics(&d))
            .unwrap();
        if !r.items.is_empty() {
            break;
        }
    }

    // One definition navigates: to lib.rs, caret at `helper` (UTF-16 column
    // on the line after the emoji).
    let at_helper = main.find("helper").unwrap() + 2;
    let revision = caret_at(&s, &doc, &opened.state.revision, at_helper);
    assert_eq!(
        request(&s, &doc, &revision, WireSemanticRequest::Definition),
        SemanticReply::Requested
    );
    let mut target = None;
    wait_for(&s.events, "navigate", |e| match e {
        Event::Navigate {
            doc,
            line,
            character,
        } => {
            target = Some((doc.clone(), *line, *character));
            true
        }
        _ => false,
    });
    assert_eq!(target, Some((lib.doc.clone(), 1, 3)));
    // Another view of it attaches to the same core document.
    let l = lib.doc.clone();
    let attached = owner
        .call_blocking(g, move |o| o.attach_document(&l))
        .unwrap();
    assert_eq!(
        (attached.doc.as_str(), attached.path.as_str()),
        (lib.doc.as_str(), "src/lib.rs")
    );

    // References become a location list.
    assert_eq!(
        request(&s, &doc, &revision, WireSemanticRequest::References),
        SemanticReply::Requested
    );
    wait_for(&s.events, "locationsChanged", |e| {
        matches!(e, Event::LocationsChanged)
    });
    let list = owner
        .call_blocking(g, |o| Ok(o.locations()))
        .unwrap()
        .expect("a location list");
    assert!(list.references);
    let found: Vec<(&str, u32, u32, bool)> = list
        .items
        .iter()
        .map(|i| (i.path.as_str(), i.line, i.character, i.outside))
        .collect();
    assert_eq!(
        found,
        [("src/lib.rs", 1, 3, false), ("src/main.rs", 0, 12, false)]
    );
    owner
        .call_blocking(g, |o| {
            o.location_action(&WireLocationAction::Open { index: 1 })
        })
        .unwrap();
    wait_for(
        &s.events,
        "navigate to main.rs",
        |e| matches!(e, Event::Navigate { doc: d, line: 0, character: 12 } if *d == doc),
    );
    assert!(
        owner
            .call_blocking(g, |o| o
                .location_action(&WireLocationAction::Open { index: 9 }))
            .is_err()
    );

    // Code actions at ERROR: the menu, then a reviewed edit.
    let at_error = main.find("ERROR").unwrap() + 1;
    let revision = caret_at(&s, &doc, &revision, at_error);
    assert_eq!(
        request(&s, &doc, &revision, WireSemanticRequest::CodeActions),
        SemanticReply::Requested
    );
    let state = state_until(&s, &doc, "code actions", |st| st.code_actions.is_some());
    let actions = state.code_actions.unwrap();
    let titles: Vec<&str> = actions.iter().map(|a| a.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Replace ERROR with OK",
            "Replace ERROR with FIXED (resolved)",
            "Run server fix",
            "Unavailable fix"
        ]
    );
    assert!(actions[0].preferred);
    assert!(actions[2].disabled.is_some() && actions[3].disabled.is_some());
    let d = doc.clone();
    owner
        .call_blocking(g, move |o| {
            o.semantic_action(&d, &WireSemanticAction::ChooseCodeAction { index: 0 })
        })
        .unwrap();
    wait_for(&s.events, "reviewRequested", |e| {
        matches!(e, Event::ReviewRequested)
    });
    let review = owner
        .call_blocking(g, |o| Ok(o.review_state()))
        .unwrap()
        .expect("a review");
    assert_eq!(review.title, "Replace ERROR with OK");
    assert_eq!(review.files.len(), 1);
    assert_eq!(review.files[0].path, "src/main.rs");
    // The whole lines touched, without their line break.
    assert_eq!(review.files[0].edits[0].before, main.trim_end());
    assert_eq!(review.files[0].edits[0].after, "fn main() { helper(); OK }");
    // Nothing changed before the answer.
    let d = doc.clone();
    let before = owner
        .call_blocking(g, move |o| o.document_snapshot(&d))
        .unwrap();
    assert_eq!(before.text, main);
    let outcome = owner
        .call_blocking(g, |o| o.review_answer(true, &[]))
        .unwrap();
    assert_eq!(outcome, ReviewOutcome::Applied);
    wait_for(
        &s.events,
        "documentChanged",
        |e| matches!(e, Event::DocumentChanged { doc: d, .. } if *d == doc),
    );
    let d = doc.clone();
    let after = owner
        .call_blocking(g, move |o| o.document_snapshot(&d))
        .unwrap();
    assert_eq!(after.text, "fn main() { helper(); OK }\n");
    // The review is gone once answered.
    assert!(
        owner
            .call_blocking(g, |o| o.review_answer(true, &[]))
            .is_err()
    );
}

#[test]
fn servers_start_lazily_and_stop_when_idle_without_requests() {
    // A profile whose services stop one second after their last document.
    let s = session_with(
        &[("src/main.rs", "fn main() {}\n"), ("notes.txt", "notes\n")],
        |config| {
            fs::create_dir_all(config.join("profiles")).unwrap();
            fs::write(
                config.join("profiles/quick.toml"),
                "id = \"quick\"\nname = \"Quick\"\ntheme = \"builtin.dark\"\n\n[languages]\nservers = [\"*\"]\n\n[resources]\nidle_grace_seconds = 1\n",
            )
            .unwrap();
            fs::write(config.join("settings.toml"), "profile = \"quick\"\n").unwrap();
        },
    );
    let spawned = |s: &Session| {
        s.owner
            .call_blocking(&s.g, |o| Ok(o.ide.services_spawned()))
            .unwrap()
    };
    let running = |s: &Session| {
        s.owner
            .call_blocking(&s.g, |o| Ok(o.ide.service_pids().len()))
            .unwrap()
    };
    // Opening the folder and a plain-text file starts nothing.
    let notes = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("notes.txt", None, r))
        .unwrap();
    assert_eq!(spawned(&s), 0, "nothing starts eagerly");
    // The first Rust document starts the server.
    let main = s
        .owner
        .call_deferred_blocking(&s.g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    // The status bar hears `languageChanged` until the server runs.
    let status = |doc: &str| {
        let d = doc.to_owned();
        s.owner
            .call_blocking(&s.g, move |o| o.language_status(&d))
            .unwrap()
    };
    assert_eq!(status(&notes.doc).service, WireService::NoServer);
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let now = status(&main.doc);
        assert_eq!(now.language, "Rust");
        if let WireService::Running { server } = &now.service {
            assert_eq!(server, "fake");
            break;
        }
        let left = deadline
            .checked_duration_since(Instant::now())
            .unwrap_or_else(|| panic!("the server never started: {now:?}"));
        if let Ok(Event::LanguageChanged { doc }) = s.events.recv_timeout(left) {
            assert!(doc == main.doc, "only the Rust document's status moves");
        }
    }
    assert_eq!(running(&s), 1);
    assert_eq!(spawned(&s), 1);
    // Closing it leaves the server idle; it stops after the grace period
    // with no further request: the owner wakes itself for the core's timer.
    let pid = s
        .owner
        .call_blocking(&s.g, |o| Ok(o.ide.service_pids()[0]))
        .unwrap();
    let doc = main.doc.clone();
    s.owner
        .call_blocking(&s.g, move |o| o.close_document(&doc, false))
        .unwrap();
    // No request reaches the owner meanwhile: the process must go away on
    // the owner's own timer (checked from outside on Linux).
    #[cfg(target_os = "linux")]
    {
        let alive = || {
            fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
                stat.rsplit(')')
                    .next()
                    .is_some_and(|r| !r.trim_start().starts_with('Z'))
            })
        };
        let deadline = Instant::now() + Duration::from_secs(15);
        while alive() {
            assert!(Instant::now() < deadline, "server {pid} still running");
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let _ = pid;
    let deadline = Instant::now() + Duration::from_secs(15);
    while running(&s) > 0 {
        if Instant::now() > deadline {
            let state = s
                .owner
                .call_blocking(&s.g, |o| {
                    Ok(format!(
                        "profile {} grace {} {:?} docs {}",
                        o.ide.profile().id,
                        o.ide.profile().resources.idle_grace_seconds,
                        o.ide.service_statuses(),
                        o.ide.documents().count()
                    ))
                })
                .unwrap();
            panic!("the idle server was never stopped: {state}");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(spawned(&s), 1, "stopped, not restarted");
    let _ = notes;
}

#[test]
fn workspace_symbols_stream_to_the_page_and_open_where_they_are() {
    let s = session(&[
        ("src/main.rs", "fn main() {}\n"),
        ("src/lib.rs", "// 😀\nfn helper() {}\nfn helper_two() {}\n"),
    ]);
    let (owner, g) = (&s.owner, &s.g);
    // Nothing is running: the page is told, nothing starts. If the symbol
    // index is ready already it is asked first, and the page is told when it
    // has answered.
    owner
        .call_blocking(g, |o| o.symbol_search("absent").map(|_| ()))
        .unwrap();
    let results = || {
        owner
            .call_blocking(g, |o| Ok(o.symbol_results()))
            .unwrap()
            .unwrap()
    };
    let mut reply = results();
    while reply.errors.is_empty() {
        wait_for(&s.events, "searchChanged", |e| {
            matches!(e, Event::SearchChanged)
        });
        reply = results();
    }
    assert_eq!(reply.servers, 0);
    assert!(reply.errors[0].contains("No running language server"));

    let lib = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/lib.rs", None, r))
        .unwrap();
    let main = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    // Wait for the server: a query that reaches it.
    // Each query runs to completion before the next is sent: a new query
    // cancels the previous one, so re-sending on a timer never finishes
    // when the server answers slowly (as under a loaded test run).
    let mut reply = None;
    for _ in 0..200 {
        let generation = owner.call_blocking(g, |o| o.symbol_search("help")).unwrap();
        let r = loop {
            wait_for(&s.events, "searchChanged", |e| {
                matches!(e, Event::SearchChanged)
            });
            let r = owner
                .call_blocking(g, |o| Ok(o.symbol_results()))
                .unwrap()
                .unwrap();
            if r.query_generation != generation || r.pending == 0 {
                break r;
            }
        };
        if r.query_generation == generation && !r.symbols.is_empty() {
            reply = Some(r);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let reply = reply.expect("symbols arrived");
    let names: Vec<_> = reply.symbols.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["helper", "helper_two"]);
    assert_eq!(reply.symbols[0].path, "src/lib.rs");
    assert_eq!(reply.symbols[0].line, Some(1));
    assert_eq!(reply.symbols[0].kind, "function");

    // Opening goes to the symbol in the already open document.
    let q = reply.query_generation;
    owner
        .call_blocking(g, move |o| o.open_symbol(q, 1))
        .unwrap();
    let mut target = None;
    wait_for(&s.events, "navigate", |e| match e {
        Event::Navigate {
            doc,
            line,
            character,
        } => {
            target = Some((doc.clone(), *line, *character));
            true
        }
        _ => false,
    });
    assert_eq!(target, Some((lib.doc.clone(), 2, 3)));
    let _ = main;

    // A stale list or index is refused; cancelling forgets the query.
    assert!(
        owner
            .call_blocking(g, move |o| o.open_symbol(q + 1, 0))
            .is_err()
    );
    assert!(
        owner
            .call_blocking(g, move |o| o.open_symbol(q, 9999))
            .is_err()
    );
    owner
        .call_blocking(g, |o| {
            o.cancel_symbol_search();
            Ok(())
        })
        .unwrap();
    assert!(
        owner
            .call_blocking(g, |o| Ok(o.symbol_results()))
            .unwrap()
            .is_none()
    );
}

#[test]
fn outline_and_occurrences_reach_the_page_in_utf16() {
    let main = "// 😀\nmod tools {\n    fn helper() {}\n}\nfn main() {\n    let x = 1;\n    x = x + 2;\n}\n";
    let s = session(&[
        (
            "Cargo.toml",
            "[package]\nname = \"p\"\nversion = \"0.1.0\"\n",
        ),
        ("src/main.rs", main),
    ]);
    let (owner, g) = (&s.owner, &s.g);
    let opened = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    let (doc, revision) = (opened.doc.clone(), opened.state.revision.clone());
    // Wait until the server answers (it starts lazily).
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if request(&s, &doc, &revision, WireSemanticRequest::Outline) == SemanticReply::Requested {
            let st = state_until(&s, &doc, "outline", |st| st.outline_revision.is_some());
            assert_eq!(st.outline_revision.as_deref(), Some(revision.as_str()));
            break;
        }
        assert!(Instant::now() < deadline, "server never answered");
        std::thread::sleep(Duration::from_millis(100));
    }
    let d = doc.clone();
    let outline = owner
        .call_blocking(g, move |o| o.semantic_outline(&d))
        .unwrap()
        .expect("outline");
    let utf16 = |byte: usize| main[..byte].encode_utf16().count();
    let names: Vec<(&str, usize, usize)> = outline
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.depth, e.name_at))
        .collect();
    assert_eq!(
        names,
        [
            ("tools", 0, utf16(main.find("tools").unwrap())),
            ("helper", 1, utf16(main.find("helper").unwrap())),
            ("main", 0, utf16(main.find("main").unwrap())),
        ]
    );

    let at_x = utf16(main.find("x = x").unwrap());
    assert_eq!(
        request(
            &s,
            &doc,
            &revision,
            WireSemanticRequest::Occurrences { at: at_x }
        ),
        SemanticReply::Requested
    );
    let st = state_until(&s, &doc, "occurrences", |st| !st.occurrences.is_empty());
    let found: Vec<(usize, bool)> = st.occurrences.iter().map(|o| (o.from, o.write)).collect();
    let x1 = utf16(main.find("x = 1").unwrap());
    assert_eq!(found, [(x1, true), (at_x, true), (at_x + 4, false)]);

    // Folding ranges and inlay hints (UTF-16 after the emoji line).
    assert_eq!(
        request(&s, &doc, &revision, WireSemanticRequest::Folds),
        SemanticReply::Requested
    );
    let len = main.encode_utf16().count();
    assert_eq!(
        request(
            &s,
            &doc,
            &revision,
            WireSemanticRequest::InlayHints { from: 0, to: len }
        ),
        SemanticReply::Requested
    );
    let st = state_until(&s, &doc, "folds and hints", |st| {
        st.folds.is_some() && !st.hints.is_empty()
    });
    let folds: Vec<(u32, u32)> = st
        .folds
        .unwrap()
        .iter()
        .map(|f| (f.start_line, f.end_line))
        .collect();
    assert_eq!(folds, [(1, 3), (4, 7)]);
    assert_eq!(st.hints_range, Some((0, len)));
    assert_eq!(st.hints.len(), 1);
    assert_eq!(st.hints[0].at, utf16(main.find("x = 1").unwrap() + 1));
    assert_eq!(st.hints[0].label, ": i32");
    let (d, r) = (doc.clone(), revision.clone());
    let backwards = owner.call_blocking(g, move |o| {
        o.semantic_request(&d, &r, &WireSemanticRequest::InlayHints { from: 9, to: 2 })
    });
    assert!(backwards.is_err(), "a reversed range is refused");

    // Semantic tokens, as UTF-16 document offsets for the asked lines.
    assert_eq!(
        request(&s, &doc, &revision, WireSemanticRequest::SemanticTokens),
        SemanticReply::Requested
    );
    state_until(&s, &doc, "tokens", |st| st.tokens_revision.is_some());
    let d = doc.clone();
    let tokens = owner
        .call_blocking(g, move |o| o.semantic_tokens(&d, 4, 6))
        .unwrap()
        .expect("tokens");
    let named: Vec<(usize, u32, &str)> = tokens
        .data
        .chunks(4)
        .map(|t| (t[0] as usize, t[1], tokens.types[t[2] as usize].as_str()))
        .collect();
    assert_eq!(
        named,
        [
            (utf16(main.find("fn main").unwrap()), 2, "keyword"),
            (utf16(main.find("main").unwrap()), 4, "function"),
            (utf16(main.find("let").unwrap()), 3, "keyword"),
            (utf16(main.find("x = 1").unwrap()), 1, "variable"),
        ]
    );
    let d = doc.clone();
    assert!(
        owner
            .call_blocking(g, move |o| o.semantic_tokens(&d, 5, 4))
            .is_err()
    );

    // Code lenses: resolved titles reach the page; a server command is refused.
    assert_eq!(
        request(&s, &doc, &revision, WireSemanticRequest::CodeLenses),
        SemanticReply::Requested
    );
    let st = state_until(&s, &doc, "lenses", |st| {
        st.lenses.as_ref().is_some_and(|l| l.len() == 3)
    });
    let lenses = st.lenses.unwrap();
    let run = lenses.iter().find(|l| l.title == "Run").expect("run lens");
    assert!(!run.runnable);
    assert_eq!(run.at, utf16(main.find("fn main").unwrap()));
    assert!(
        lenses
            .iter()
            .any(|l| l.title == "0 references" && l.runnable)
    );
    let (d, index) = (doc.clone(), run.index);
    let refused = owner.call_blocking(g, move |o| {
        o.semantic_action(&d, &WireSemanticAction::RunLens { index })
    });
    assert!(
        matches!(
            refused,
            Err(sorite_session_host::protocol::BridgeError::Refused(_))
        ),
        "{refused:?}"
    );

    // Typing makes all of it out of date.
    let revision = sync(&s, &doc, &revision, vec![typed(0, " ", 1)]);
    let st = state_until(&s, &doc, "cleared", |st| {
        st.outline_revision.is_none()
            && st.occurrences.is_empty()
            && st.folds.is_none()
            && st.hints.is_empty()
            && st.tokens_revision.is_none()
    });
    assert_eq!(st.revision, revision);
    let d = doc.clone();
    assert!(
        owner
            .call_blocking(g, move |o| o.semantic_outline(&d))
            .unwrap()
            .is_none()
    );
}

#[test]
fn templates_expand_in_utf16_with_linked_stops_and_refuse_stale_text() {
    let main = "// é😀\nfn main() {\n    fori\n}\n";
    let s = session_with(&[("src/main.rs", main)], |config| {
        fs::create_dir_all(config).unwrap();
        fs::write(
            config.join("settings.toml"),
            "[[template]]\nprefix = \"fori\"\nbody = \"for ${1:i} in 0..${2:n} { $1 }$0\"\n",
        )
        .unwrap();
    });
    let (owner, g) = (&s.owner, &s.g);
    let opened = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    let (doc, revision) = (opened.doc.clone(), opened.state.revision.clone());
    let d = doc.clone();
    let templates = owner
        .call_blocking(g, move |o| o.semantic_templates(&d))
        .unwrap();
    assert_eq!(templates[0].prefix, "fori");
    assert!(!templates[0].surround);
    assert!(templates.iter().any(|t| t.surround), "built-in surrounds");

    let utf16 = |text: &str, byte: usize| text[..byte].encode_utf16().count();
    let from = utf16(main, main.find("fori").unwrap());
    let expand = |revision: String| {
        let d = doc.clone();
        owner.call_blocking(g, move |o| {
            o.semantic_action(
                &d,
                &WireSemanticAction::ExpandTemplate {
                    index: 0,
                    revision,
                    from,
                    to: from + 4,
                },
            )
        })
    };
    assert!(expand("999".into()).is_err(), "a stale revision is refused");
    expand(revision).unwrap();
    // The page learns of the core's edit at once.
    wait_for(
        &s.events,
        "documentChanged",
        |e| matches!(e, Event::DocumentChanged { doc: d, .. } if *d == doc),
    );
    let d = doc.clone();
    let snapshot = owner
        .call_blocking(g, move |o| o.document_snapshot(&d))
        .unwrap();
    let after = snapshot.text.clone();
    assert!(after.contains("    for i in 0..n { i }\n"), "{after}");
    let d = doc.clone();
    let st = owner
        .call_blocking(g, move |o| o.semantic_state(&d))
        .unwrap();
    let i = utf16(&after, after.find("for i").unwrap() + 4);
    let linked = utf16(&after, after.find("{ i }").unwrap() + 2);
    let n = utf16(&after, after.find("..n").unwrap() + 2);
    let end = utf16(&after, after.find("{ i }").unwrap() + 5);
    assert_eq!(
        st.snippet,
        Some(vec![
            vec![(i, i + 1), (linked, linked + 1)],
            vec![(n, n + 1)],
            vec![(end, end)],
        ])
    );
    let d = doc.clone();
    let state = owner
        .call_blocking(g, move |o| o.document_state(&d))
        .unwrap();
    assert_eq!(state.selection, (i, i + 1));
    assert_eq!(state.secondary, vec![(linked, linked + 1)]);
}

#[test]
fn markdown_preview_is_inert_and_links_open_inside_the_workspace() {
    let s = session(&[
        (
            "README.md",
            "# Top\n\nSee [guide](guide.md#usage) and [web](https://example.com).\n\n<script>x()</script>\n",
        ),
        ("guide.md", "# Guide\n\n## Usage\n"),
        ("src/main.rs", "fn main() {}\n"),
    ]);
    let (owner, g) = (&s.owner, &s.g);
    let readme = owner
        .call_deferred_blocking(g, |o, r| o.open_document("README.md", None, r))
        .unwrap();
    let doc = readme.doc.clone();
    let d = doc.clone();
    let preview = owner
        .call_blocking(g, move |o| o.markdown_preview(&d))
        .unwrap()
        .expect("markdown");
    assert_eq!(preview.revision, readme.state.revision);
    assert!(
        preview
            .html
            .contains("<h1 data-src=\"0\" id=\"top\">Top</h1>"),
        "{}",
        preview.html
    );
    assert!(preview.html.contains("data-href=\"guide.md#usage\""));
    assert!(!preview.html.contains("<script"));
    // Not Markdown: no preview.
    let rust = owner
        .call_deferred_blocking(g, |o, r| o.open_document("src/main.rs", None, r))
        .unwrap();
    let r = rust.doc.clone();
    assert!(
        owner
            .call_blocking(g, move |o| o.markdown_preview(&r))
            .unwrap()
            .is_none()
    );
    // Web links and paths leaving the workspace are refused.
    for dest in ["https://example.com", "../../outside.md"] {
        let d = doc.clone();
        let err = owner
            .call_blocking(g, move |o| o.markdown_follow_link(&d, dest))
            .unwrap_err();
        assert!(
            matches!(err, sorite_web::protocol::BridgeError::Refused(_)),
            "{dest}: {err:?}"
        );
    }
    // A local link opens the file at the heading.
    let d = doc.clone();
    owner
        .call_blocking(g, move |o| o.markdown_follow_link(&d, "guide.md#usage"))
        .unwrap();
    let mut target = None;
    wait_for(&s.events, "navigate", |e| match e {
        Event::Navigate { doc, line, .. } if *doc != readme.doc => {
            target = Some(*line);
            true
        }
        _ => false,
    });
    assert_eq!(target, Some(2));
}
