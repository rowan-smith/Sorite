//! Language features over the bridge, against the core with the
//! deterministic fake language server (`ide-fake-lsp --semantic`, built
//! from the main workspace): diagnostics and problems.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ide_core::languages::LanguageId;
use ide_core::languages::lsp::ServerConfig;
use sorite_web::diagnostics::WireSeverity;
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::Event;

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
