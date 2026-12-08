//! Polyglot acceptance through the session host (task 009): the language
//! workflows of `apps/desktop/src/acceptance_tests.rs`, driven as the
//! WebView workbench drives them (open, sync, semantic requests, save,
//! undo), against the committed `fixtures/polyglot` workspace and the real
//! servers: rust-analyzer, csharp-ls and Pyright.
//!
//! Opt-in, because each test needs the tools installed (CI's real-toolchains
//! job installs them):
//! `cargo test --test acceptance -- --ignored --test-threads=1`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use sorite_web::diagnostics::WireSeverity;
use sorite_web::documents::{SyncReply, WireChange, WireHint, WireState, WireUpdate};
use sorite_web::languages::WireService;
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::Event;
use sorite_web::semantics::{
    SemanticReply, SemanticState, WireSemanticAction, WireSemanticRequest,
};

/// Servers index and restore packages slowly on a cold CI runner.
const SLOW: Duration = Duration::from_secs(300);

/// One language's files and the places the workflows use.
struct Lang {
    name: &'static str,
    main: &'static str,
    library: &'static str,
    /// 1-based line of the call to `classify` in `main`, and its text.
    main_call: usize,
    classify_call: &'static str,
    /// Hover over that call shows this.
    hover: &'static str,
    /// A line with a type error, inserted after 1-based line `error_after`.
    error_after: usize,
    error_text: &'static str,
    /// Typed at the same place; completion offers `complete_label`.
    complete_prefix: &'static str,
    complete_label: &'static str,
}

const RUST: Lang = Lang {
    name: "rust",
    main: "rust/app/src/main.rs",
    library: "rust/calc/src/lib.rs",
    main_call: 2,
    classify_call: "classify(9",
    hover: "Classifies two scores",
    error_after: 1,
    error_text: "let bad: i32 = true;",
    complete_prefix: "calc::with_",
    complete_label: "with_vat",
};

const CSHARP: Lang = Lang {
    name: "csharp",
    main: "dotnet/src/Shop.App/Program.cs",
    library: "dotnet/src/Shop.Core/Pricing.cs",
    main_call: 3,
    classify_call: "Classify(9",
    hover: "Classify",
    error_after: 7,
    error_text: "int bad = true;",
    complete_prefix: "Pricing.WithV",
    complete_label: "WithVat",
};

const PYTHON: Lang = Lang {
    name: "python",
    main: "python/src/shop/__main__.py",
    library: "python/src/shop/pricing.py",
    main_call: 3,
    classify_call: "classify(9",
    hover: "def classify(",
    error_after: 7,
    error_text: "bad: int = 1.5",
    complete_prefix: "pricing.with_",
    complete_label: "with_vat",
};

fn tool_version(program: &str, args: &[&str]) -> String {
    match Command::new(program).args(args).output() {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr);
            text.lines().next().unwrap_or_default().trim().to_owned()
        }
        Err(err) => format!("{program}: {err}"),
    }
}

/// Copy the committed fixture (without build output or environments).
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        if ["target", "bin", "obj", ".venv", "__pycache__"]
            .iter()
            .any(|n| name == *n)
        {
            continue;
        }
        let target = to.join(&name);
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

struct Session {
    _dir: tempfile::TempDir,
    owner: OwnerHandle,
    g: String,
    events: mpsc::Receiver<Event>,
}

impl Session {
    fn call<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut sorite_web::owner::Owner) -> Result<R, sorite_web::protocol::BridgeError>
        + Send
        + 'static,
    ) -> R {
        self.owner.call_blocking(&self.g, f).unwrap()
    }

    fn snapshot(&self, doc: &str) -> (String, WireState) {
        let d = doc.to_owned();
        let s = self.call(move |o| o.document_snapshot(&d));
        (s.text, s.state)
    }

    /// Apply one edit at the confirmed revision, caret after it.
    fn edit(&self, doc: &str, at: usize, insert: &str) -> String {
        let (_, state) = self.snapshot(doc);
        let caret = at + insert.encode_utf16().count();
        let update = WireUpdate {
            changes: vec![WireChange {
                from: at,
                to: at,
                insert: insert.into(),
            }],
            hint: WireHint::Standalone,
            seal: true,
            selection: Some((caret, caret)),
            secondary: None,
        };
        let d = doc.to_owned();
        let reply = self.call(move |o| o.sync_document(&d, &state.revision, None, vec![update]));
        let SyncReply::Applied { state } = reply else {
            panic!("{reply:?}")
        };
        state.revision
    }

    fn caret(&self, doc: &str, at: usize) -> String {
        let (_, state) = self.snapshot(doc);
        let update = WireUpdate {
            changes: vec![],
            hint: WireHint::Standalone,
            seal: false,
            selection: Some((at, at)),
            secondary: None,
        };
        let d = doc.to_owned();
        let reply = self.call(move |o| o.sync_document(&d, &state.revision, None, vec![update]));
        let SyncReply::Applied { state } = reply else {
            panic!("{reply:?}")
        };
        state.revision
    }

    fn undo(&self, doc: &str) {
        let (_, state) = self.snapshot(doc);
        let d = doc.to_owned();
        self.call(move |o| o.history(&d, &state.revision, None, false));
    }

    fn undo_to(&self, doc: &str, original: &str) {
        for _ in 0..40 {
            if self.snapshot(doc).0 == original {
                return;
            }
            self.undo(doc);
        }
        assert_eq!(self.snapshot(doc).0, original, "undone");
    }

    fn save(&self, doc: &str) {
        let (_, state) = self.snapshot(doc);
        let d = doc.to_owned();
        let reply = self.call(move |o| o.save_document(&d, &state.revision, None));
        assert!(matches!(reply, SyncReply::Saving { .. }), "{reply:?}");
        self.until("the save", Duration::from_secs(60), || {
            !self.snapshot(doc).1.dirty
        });
    }

    fn request(&self, doc: &str, request: WireSemanticRequest) -> SemanticReply {
        let (_, state) = self.snapshot(doc);
        let d = doc.to_owned();
        self.call(move |o| o.semantic_request(&d, &state.revision, &request))
    }

    fn semantic(&self, doc: &str) -> SemanticState {
        let d = doc.to_owned();
        self.call(move |o| o.semantic_state(&d))
    }

    /// Poll `done` while taking events, until `limit`.
    fn until(&self, what: &str, limit: Duration, mut done: impl FnMut() -> bool) {
        let deadline = Instant::now() + limit;
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting for {what}");
            let _ = self.events.recv_timeout(Duration::from_millis(100));
        }
    }
}

/// UTF-16 offset of `needle` (plus `after` units) on the 1-based `line`.
fn offset_on(text: &str, line: usize, needle: &str, after: usize) -> usize {
    let start: usize = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum();
    let row = text[start..].lines().next().unwrap();
    let column = row
        .find(needle)
        .unwrap_or_else(|| panic!("{needle} not in {row}"));
    text[..start + column].encode_utf16().count() + after
}

/// UTF-16 offset of the end of the 1-based `line`.
fn end_of_line(text: &str, line: usize) -> usize {
    let start: usize = text
        .split_inclusive('\n')
        .take(line - 1)
        .map(str::len)
        .sum();
    let row = text[start..].lines().next().unwrap();
    text[..start + row.len()].encode_utf16().count()
}

fn acceptance(lang: &Lang) {
    eprintln!(
        "tools: {} | {} | {} | {}",
        tool_version("rust-analyzer", &["--version"]),
        tool_version("dotnet", &["--version"]),
        tool_version("csharp-ls", &["--version"]),
        tool_version("pyright", &["--version"]),
    );
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    copy_tree(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../fixtures/polyglot"),
        &root,
    );
    let owner = OwnerHandle::start(OwnerOptions {
        config: Some(dir.path().join("config")),
        workspace: Some(PathBuf::from(&root)),
        ..Default::default()
    });
    let g = owner.generation().to_owned();
    let (tx, events) = mpsc::channel();
    owner
        .call_blocking(&g, move |o| {
            o.set_sink(Box::new(move |e| {
                let _ = tx.send(e);
            }));
            // The page asks with the native confirmation; trusted here.
            o.ide.set_workspace_trust(true).unwrap();
            Ok(())
        })
        .unwrap();
    let s = Session {
        _dir: dir,
        owner,
        g,
        events,
    };
    assert_eq!(
        s.call(|o| Ok(o.ide.services_spawned())),
        0,
        "nothing starts eagerly"
    );

    // ---- Lazy start: opening the entry file starts its server ----------
    let main = lang.main.to_owned();
    let doc = s
        .owner
        .call_deferred_blocking(&s.g, move |o, r| o.open_document(&main, None, r))
        .unwrap()
        .doc;
    s.until("the language server", SLOW, || {
        let d = doc.clone();
        match s.call(move |o| o.language_status(&d)).service {
            WireService::Running { .. } => true,
            WireService::Failed { server, message } => panic!("{server} failed: {message}"),
            _ => false,
        }
    });
    assert!(s.call(|o| Ok(o.ide.services_spawned())) >= 1);
    let (original, _) = s.snapshot(&doc);

    // ---- Hover over the call to `classify` -----------------------------
    let at = offset_on(&original, lang.main_call, lang.classify_call, 1);
    s.caret(&doc, at);
    let deadline = Instant::now() + SLOW;
    loop {
        if let SemanticReply::Requested = s.request(&doc, WireSemanticRequest::Hover { at }) {
            let until = Instant::now() + Duration::from_secs(5);
            while Instant::now() < until && s.semantic(&doc).hover.is_none() {
                let _ = s.events.recv_timeout(Duration::from_millis(100));
            }
            if let Some(hover) = s.semantic(&doc).hover
                && hover.text.contains(lang.hover)
            {
                break;
            }
        }
        assert!(
            Instant::now() < deadline,
            "hover: {:?}",
            s.semantic(&doc).hover
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    let d = doc.clone();
    s.call(move |o| o.semantic_action(&d, &WireSemanticAction::CloseHover));

    // ---- Definition: navigates to `classify` in the library -------------
    let library_text = fs::read_to_string(s._dir.path().join("project").join(lang.library))
        .unwrap()
        .replace("\r\n", "\n");
    let def_line = library_text
        .lines()
        .position(|l| l.contains("classify(") || l.contains("Classify("))
        .unwrap() as u32;
    let deadline = Instant::now() + SLOW;
    let library_doc = 'found: loop {
        s.caret(&doc, at);
        if let SemanticReply::Requested = s.request(&doc, WireSemanticRequest::Definition) {
            let until = Instant::now() + Duration::from_secs(10);
            while let Some(left) = until.checked_duration_since(Instant::now()) {
                match s.events.recv_timeout(left) {
                    Ok(Event::Navigate {
                        doc: target, line, ..
                    }) if target != doc => {
                        assert_eq!(line, def_line, "definition of classify");
                        break 'found target;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
        assert!(Instant::now() < deadline, "definition");
        std::thread::sleep(Duration::from_millis(500));
    };
    let target = library_doc.clone();
    let attached = s.call(move |o| o.attach_document(&target));
    assert_eq!(attached.path, lang.library);

    // ---- Diagnostics: a type error, saved, reported on its line ---------
    let at = end_of_line(&original, lang.error_after);
    s.edit(&doc, at, &format!("\n{}", lang.error_text));
    // Saved, as rust-analyzer reports compiler errors from `cargo check`.
    s.save(&doc);
    let error_line = lang.error_after as u32;
    s.until("the type error", SLOW, || {
        s.call(|o| o.problems()).files.iter().any(|f| {
            f.path == lang.main
                && f.problems
                    .iter()
                    .any(|p| p.line == error_line && p.severity == WireSeverity::Error)
        })
    });
    s.undo_to(&doc, &original);
    s.save(&doc);

    // ---- Completion: insert, then undo as one step ----------------------
    s.edit(&doc, at, &format!("\n{}", lang.complete_prefix));
    let (typed, _) = s.snapshot(&doc);
    let deadline = Instant::now() + SLOW;
    let index = loop {
        let _ = s.request(&doc, WireSemanticRequest::Completion);
        let until = Instant::now() + Duration::from_secs(10);
        while Instant::now() < until && !s.semantic(&doc).completion.is_some_and(|c| !c.loading) {
            let _ = s.events.recv_timeout(Duration::from_millis(100));
        }
        if let Some(c) = s.semantic(&doc).completion
            && let Some(index) = c
                .entries
                .iter()
                .position(|e| e.label.starts_with(lang.complete_label))
        {
            break index as isize - c.selected as isize;
        }
        assert!(
            Instant::now() < deadline,
            "completion: {:?}",
            s.semantic(&doc).completion
        );
        std::thread::sleep(Duration::from_millis(500));
    };
    let d = doc.clone();
    s.call(move |o| o.semantic_action(&d, &WireSemanticAction::Select { delta: index }));
    let d = doc.clone();
    s.call(move |o| o.semantic_action(&d, &WireSemanticAction::Accept));
    let completed = format!(
        "{}{}",
        &lang.complete_prefix[..lang.complete_prefix.rfind(['.', ':']).unwrap() + 1],
        lang.complete_label
    );
    s.until("the completion", Duration::from_secs(60), || {
        s.snapshot(&doc).0.contains(&completed)
    });
    s.undo(&doc);
    assert_eq!(s.snapshot(&doc).0, typed, "one undo step");
    s.undo_to(&doc, &original);
    assert!(!s.snapshot(&doc).1.dirty, "back to the saved text");
    eprintln!(
        "{}: hover, definition, diagnostics, completion and undo pass",
        lang.name
    );
}

#[test]
#[ignore = "needs rust-analyzer and Cargo"]
fn rust_acceptance() {
    acceptance(&RUST);
}

#[test]
#[ignore = "needs the .NET SDK and csharp-ls"]
fn csharp_acceptance() {
    acceptance(&CSHARP);
}

#[test]
#[ignore = "needs Pyright"]
fn python_acceptance() {
    acceptance(&PYTHON);
}
