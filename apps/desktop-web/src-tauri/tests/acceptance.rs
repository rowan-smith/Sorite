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

use sorite_web::debug::{
    ChildrenReply, DebugStateReply, WireDebugAction, WireDebugTarget, WirePrediction,
    WireSessionState, WireVariable, WireWatchResult,
};
use sorite_web::diagnostics::WireSeverity;
use sorite_web::documents::{SyncReply, WireChange, WireHint, WireState, WireUpdate};
use sorite_web::languages::WireService;
use sorite_web::owner::{OwnerHandle, OwnerOptions};
use sorite_web::protocol::Event;
use sorite_web::semantics::{
    SemanticReply, SemanticState, WireSemanticAction, WireSemanticRequest,
};
use sorite_web::tasks::{
    WireResultKind, WireRunState, WireStream, WireTaskAction, WireTestOutcome,
};

/// Servers index and restore packages slowly on a cold CI runner.
const SLOW: Duration = Duration::from_secs(300);
/// One debugger step or request.
const STEP: Duration = Duration::from_secs(60);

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
    /// Lines of `classify` in the library: first statement, condition,
    /// early return, the line not run; and the line dividing in `divide`.
    classify: u32,
    condition: u32,
    ret: u32,
    not_run: u32,
    divide: u32,
    /// Build first (Rust and .NET); the executable's target name.
    builds: bool,
    artifact: &'static str,
    /// Text of the failure the last `divide` raises.
    failure: &'static str,
    /// Tests file, the expectation changed to make one test fail, and that
    /// test's name as the runner reports it.
    tests: &'static str,
    test_expectation: (&'static str, &'static str),
    failing_test: &'static str,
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
    classify: 8,
    condition: 9,
    ret: 10,
    not_run: 12,
    divide: 18,
    builds: true,
    artifact: "app",
    failure: "attempt to divide by zero",
    tests: "rust/calc/tests/math.rs",
    test_expectation: ("classify(9, 2), 5", "classify(9, 2), 6"),
    failing_test: "classifies",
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
    classify: 10,
    condition: 11,
    ret: 12,
    not_run: 13,
    divide: 19,
    builds: true,
    artifact: "Shop.App",
    failure: "DivideByZeroException",
    tests: "dotnet/tests/Shop.Tests/PricingTests.cs",
    test_expectation: ("Equal(5", "Equal(6"),
    failing_test: "Classifies",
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
    classify: 7,
    condition: 8,
    ret: 9,
    not_run: 10,
    divide: 15,
    builds: false,
    artifact: "",
    failure: "ZeroDivisionError",
    tests: "python/tests/test_pricing.py",
    test_expectation: ("classify(9, 2), 5", "classify(9, 2), 6"),
    failing_test: "test_classifies",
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
        self.replace(doc, at, at, insert)
    }

    /// Replace UTF-16 `from..to` at the confirmed revision, caret after it.
    fn replace(&self, doc: &str, from: usize, to: usize, insert: &str) -> String {
        let (_, state) = self.snapshot(doc);
        let caret = from + insert.encode_utf16().count();
        let update = WireUpdate {
            changes: vec![WireChange {
                from,
                to,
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
    tests_and_debugging(&s, lang, &doc, &library_doc);
}

fn open(s: &Session, path: &str) -> String {
    let path = path.to_owned();
    s.owner
        .call_deferred_blocking(&s.g, move |o, r| o.open_document(&path, None, r))
        .unwrap()
        .doc
}

/// Run the project task for `doc` and wait for it to end.
fn run_and_wait(s: &Session, action: WireTaskAction, doc: &str) -> (String, bool) {
    let d = doc.to_owned();
    // Discovery may still be running: the first request starts it.
    let deadline = Instant::now() + SLOW;
    let run = loop {
        let d = d.clone();
        match s
            .owner
            .call_blocking(&s.g, move |o| o.run_task_action(action, Some(&d)))
        {
            Ok(run) => break run,
            Err(e) => {
                assert!(Instant::now() < deadline, "{action:?}: {e:?}");
                let _ = s.events.recv_timeout(Duration::from_millis(250));
            }
        }
    };
    let mut state = None;
    s.until("the task", SLOW, || {
        let r = run.clone();
        state = s
            .call(|o| o.task_list())
            .runs
            .into_iter()
            .find(|x| x.run == r)
            .map(|x| x.state);
        matches!(
            state,
            Some(
                WireRunState::Exited { .. } | WireRunState::Cancelled | WireRunState::Failed { .. }
            )
        )
    });
    let ok = matches!(state, Some(WireRunState::Exited { success: true, .. }));
    (run, ok)
}

fn output(s: &Session, run: &str) -> String {
    let mut text = String::new();
    for stream in [WireStream::Stdout, WireStream::Stderr] {
        let mut offset = "0".to_owned();
        loop {
            let (r, o) = (run.to_owned(), offset.clone());
            let chunk = s.call(move |owner| owner.task_output(&r, stream, &o));
            text.push_str(&chunk.text);
            offset = chunk.end;
            if !chunk.more {
                break;
            }
        }
    }
    text
}

fn debug(s: &Session) -> DebugStateReply {
    s.call(|o| Ok(o.debug_state()))
}

fn act(s: &Session, action: WireDebugAction) {
    s.call(move |o| o.debug_action(action));
}

fn paused_at(state: &DebugStateReply, path: &str, line: u32) -> bool {
    state.session.as_ref().is_some_and(|x| {
        x.state == WireSessionState::Stopped
            && x.position
                .as_ref()
                .is_some_and(|p| p.path == path && p.line == line)
    })
}

fn wait_paused(s: &Session, path: &str, line: u32) -> DebugStateReply {
    let mut last = None;
    s.until(&format!("a stop at {path}:{line}"), SLOW, || {
        let state = debug(s);
        if let Some(WireSessionState::Failed { message }) =
            state.session.as_ref().map(|x| x.state.clone())
        {
            panic!("debugging failed: {message}");
        }
        let done = paused_at(&state, path, line);
        last = Some(state);
        done
    });
    last.unwrap()
}

/// Open the first scope (Locals) as the panel does, and wait for its
/// values; the prediction then settles.
fn open_locals(s: &Session) -> Vec<WireVariable> {
    let mut scope = String::new();
    s.until("the scopes", STEP, || {
        let state = debug(s);
        match state.session.unwrap().scopes.first() {
            Some(first) => {
                scope = first.reference.clone();
                true
            }
            None => false,
        }
    });
    let r = scope.clone();
    s.call(move |o| o.debug_expand(&r));
    let mut items = Vec::new();
    s.until("Locals", STEP, || {
        let r = scope.clone();
        match s.call(move |o| o.debug_children(&r)) {
            ChildrenReply::Loaded { items: i, .. } => {
                items = i;
                true
            }
            ChildrenReply::Failed { message } => panic!("Locals: {message}"),
            _ => false,
        }
    });
    items
}

fn settled(s: &Session) -> WirePrediction {
    let mut prediction = WirePrediction::Waiting;
    s.until("the prediction", STEP, || {
        prediction = debug(s).prediction;
        !matches!(prediction, WirePrediction::Waiting | WirePrediction::Hidden)
    });
    prediction
}

/// Tests (a real failure, then passing), the build, and debugging with
/// predictions: what the task and debug panels drive.
fn tests_and_debugging(s: &Session, lang: &Lang, main_doc: &str, library_doc: &str) {
    // ---- Tests: one real failure, reported and navigable, then passing ---
    let tests = open(s, lang.tests);
    let (tests_text, _) = s.snapshot(&tests);
    let (old, new) = lang.test_expectation;
    let line = tests_text.lines().position(|l| l.contains(old)).unwrap() + 1;
    let end = offset_on(&tests_text, line, old, old.encode_utf16().count());
    s.replace(&tests, end - 1, end, &new[new.len() - 1..]);
    assert!(s.snapshot(&tests).0.contains(new));
    s.save(&tests);
    let (run, ok) = run_and_wait(s, WireTaskAction::Test, &tests);
    assert!(!ok, "{}", output(s, &run));
    let r = run.clone();
    let results = s.call(move |o| o.run_results(&r));
    let failed: Vec<_> = results
        .tests
        .iter()
        .enumerate()
        .filter(|(_, t)| t.outcome == WireTestOutcome::Failed)
        .collect();
    assert_eq!(failed.len(), 1, "{:?}\n{}", results.tests, output(s, &run));
    let (index, failure) = failed[0];
    assert!(failure.name.contains(lang.failing_test), "{failure:?}");
    if failure.navigable {
        let r = run.clone();
        s.call(move |o| o.open_task_result(&r, WireResultKind::Test, index));
        let deadline = Instant::now() + STEP;
        loop {
            let left = deadline
                .checked_duration_since(Instant::now())
                .expect("timed out waiting for the failing test");
            if let Ok(Event::Navigate { doc, .. }) = s.events.recv_timeout(left)
                && doc == tests
            {
                break;
            }
        }
    } else {
        eprintln!(
            "{}: the runner reported no location for the failure",
            lang.name
        );
    }
    s.undo_to(&tests, &tests_text);
    s.save(&tests);
    let (run, ok) = run_and_wait(s, WireTaskAction::Test, &tests);
    assert!(ok, "{}", output(s, &run));

    // ---- Build (compiled languages), so the executable can be debugged ---
    let build = if lang.builds {
        let (run, ok) = run_and_wait(s, WireTaskAction::Build, main_doc);
        assert!(ok, "{}", output(s, &run));
        Some(run)
    } else {
        None
    };

    // ---- Breakpoints, then start from the targets the panel offers -------
    for (doc, line) in [
        (main_doc, lang.main_call as u32),
        (library_doc, lang.classify),
        (library_doc, lang.divide),
    ] {
        let d = doc.to_owned();
        assert!(
            s.call(move |o| o.toggle_breakpoint(&d, line)),
            "set at {line}"
        );
    }
    let d = main_doc.to_owned();
    let targets = s.call(move |o| o.debug_targets(Some(&d)));
    let target = targets
        .iter()
        .find(|t| match (&t.target, &build) {
            (WireDebugTarget::Artifact { run, target }, Some(b)) => {
                run == b && target == lang.artifact
            }
            (WireDebugTarget::Program { path, .. }, None) => path == lang.main,
            _ => false,
        })
        .unwrap_or_else(|| panic!("{targets:?}"))
        .target
        .clone();
    s.call(move |o| o.debug_start(&target));
    let main_line = lang.main_call as u32;
    let state = wait_paused(s, lang.main, main_line);
    let position = state.session.as_ref().unwrap().position.clone().unwrap();
    assert_eq!(position.doc.as_deref(), Some(main_doc));
    assert_eq!(position.source_changed, None);

    // 1. At the call: the prediction stops there and says why.
    open_locals(s);
    let WirePrediction::Ready { status, .. } = settled(s) else {
        panic!("{:?}", debug(s).prediction)
    };
    assert!(
        status.contains(&format!("prediction stops at line {main_line}"))
            && status.contains("call"),
        "{status}"
    );

    // 2. In classify: assignment, branch and return, predicted.
    act(s, WireDebugAction::Continue);
    assert!(
        !matches!(debug(s).prediction, WirePrediction::Ready { .. }),
        "hidden on resume"
    );
    let state = wait_paused(s, lang.library, lang.classify);
    assert!(state.session.as_ref().unwrap().frames.len() >= 2);
    let locals = open_locals(s);
    assert!(
        locals.iter().any(|v| v.name == "a" && v.value == "9"),
        "{locals:?}"
    );
    let WirePrediction::Ready {
        status, notes, doc, ..
    } = settled(s)
    else {
        panic!("{:?}", debug(s).prediction)
    };
    assert_eq!(doc.as_deref(), Some(library_doc));
    assert!(
        status.contains(&format!("predicted return 5 at line {}", lang.ret)),
        "{status}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.line == lang.classify && n.text == "predicted: c = 16"),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.line == lang.condition && n.text == "predicted: condition true"),
        "{notes:?}"
    );
    // Nothing is predicted past the early return.
    assert!(notes.iter().all(|n| n.line <= lang.ret), "{notes:?}");
    // Off for this language, then back to the global setting.
    let language = debug(s).settings.language.unwrap();
    assert!(language.enabled && !language.overridden);
    let id = language.id.clone();
    s.call(move |o| o.set_prediction(true, Some((id, Some(false)))));
    assert_eq!(debug(s).prediction, WirePrediction::Off);
    let id = language.id.clone();
    s.call(move |o| o.set_prediction(true, Some((id, None))));
    settled(s);

    // A watch, evaluated on request (it may run code).
    let watch = s.call(|o| o.debug_add_watch("a"));
    let w = watch.clone();
    s.call(move |o| o.debug_evaluate_watch(&w));
    s.until("the watch", STEP, || {
        debug(s).session.unwrap().watches.iter().any(|w| {
            w.id == watch
                && matches!(&w.result, WireWatchResult::Value { value, .. } if value == "9")
        })
    });
    let w = watch.clone();
    s.call(move |o| o.debug_remove_watch(&w));

    // The caller's frame, then back: predicting and selecting moved nothing.
    let session = debug(s).session.unwrap();
    let suspend = session.suspend.clone();
    let caller = session.frames[1].id.clone();
    let top = session.frames[0].id.clone();
    s.call(move |o| o.debug_select_frame(&caller));
    s.until("the caller", STEP, || {
        debug(s)
            .session
            .unwrap()
            .position
            .is_some_and(|p| p.path == lang.main && p.line == main_line)
    });
    s.call(move |o| o.debug_select_frame(&top));
    let state = wait_paused(s, lang.library, lang.classify);
    assert_eq!(state.session.unwrap().suspend, suspend);

    // Step over for real: the line predicted not to run does not.
    let mut visited = vec![lang.classify];
    for _ in 0..8 {
        let before: u64 = debug(s).session.unwrap().suspend.parse().unwrap();
        act(s, WireDebugAction::StepOver);
        let mut at = None;
        s.until("a step", STEP, || {
            let state = debug(s);
            let session = state.session.unwrap();
            at = session.position.clone();
            session.state == WireSessionState::Stopped
                && session.suspend.parse::<u64>().unwrap() > before
                && at.is_some()
        });
        let at = at.unwrap();
        if at.path != lang.library || !(lang.classify..=lang.not_run + 1).contains(&at.line) {
            break;
        }
        visited.push(at.line);
    }
    assert!(visited.contains(&lang.ret), "ran {visited:?}");
    assert!(!visited.contains(&lang.not_run), "ran {visited:?}");

    // 3. A certain failure, predicted, then observed.
    act(s, WireDebugAction::Continue);
    wait_paused(s, lang.library, lang.divide);
    open_locals(s);
    let WirePrediction::Ready {
        status,
        failure_line,
        ..
    } = settled(s)
    else {
        panic!("{:?}", debug(s).prediction)
    };
    assert_eq!(failure_line, Some(lang.divide), "{status}");
    assert!(status.contains(lang.failure), "{status}");
    for (doc, line) in [
        (main_doc, lang.main_call as u32),
        (library_doc, lang.classify),
        (library_doc, lang.divide),
    ] {
        let d = doc.to_owned();
        assert!(
            !s.call(move |o| o.toggle_breakpoint(&d, line)),
            "cleared {line}"
        );
    }
    act(s, WireDebugAction::Continue);
    let mut text = String::new();
    s.until("the failure", SLOW, || {
        let session = debug(s).session.unwrap();
        let failed = !session.live
            || (session.state == WireSessionState::Stopped
                && session
                    .stop
                    .as_deref()
                    .is_some_and(|t| t.starts_with("exception")));
        text = session
            .console
            .iter()
            .map(|l| l.text.as_str())
            .chain(session.exception.as_deref())
            .chain(session.stop.as_deref())
            .collect::<Vec<_>>()
            .join("\n");
        failed && text.contains(lang.failure)
    });
    assert!(text.contains("r=5"), "{text}");
    assert!(text.contains("n=5"), "label ran: {text}");
    assert!(!text.contains("s="), "{text}");
    act(s, WireDebugAction::Stop);
    s.until("the end", STEP, || {
        let state = debug(s);
        !state.session.unwrap().live && state.prediction == WirePrediction::Hidden
    });
    eprintln!(
        "{}: tests, build, breakpoints, stepping, variables, watches and predictions pass",
        lang.name
    );
}

#[test]
#[ignore = "needs rust-analyzer, Cargo and lldb-dap"]
fn rust_acceptance() {
    acceptance(&RUST);
}

#[test]
#[ignore = "needs the .NET SDK, csharp-ls and netcoredbg"]
fn csharp_acceptance() {
    acceptance(&CSHARP);
}

#[test]
#[ignore = "needs Pyright, pytest and debugpy"]
fn python_acceptance() {
    acceptance(&PYTHON);
}
