//! Language results of the native editor (NF-014) against the
//! deterministic fake language server: semantic colours, inlay hints,
//! code lenses, occurrences and the outline arrive for the current
//! revision, follow edits until the server answers again, and are asked
//! for only after a pause (the WebView's semantics.test.ts cases).

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use ide_core::config::ConfigPaths;
use ide_core::documents::DocumentId;
use ide_core::languages::HighlightClass;
use ide_core::languages::lsp::{ServerConfig, ServiceState};
use ide_core::text::{EditCommand, Selection};
use ide_core::{Ide, IdeOptions, SemanticStatus};
use ide_workbench::model::semantics::{
    ASK_AFTER, Frame, HINTS_AFTER, OCCURRENCES_AFTER, Semantic, Wants, symbols_at,
};

fn fake_server() -> PathBuf {
    let exe = std::env::current_exe().unwrap();
    let dir = exe.parent().unwrap().parent().unwrap();
    let path = dir.join(format!("ide-fake-lsp{}", std::env::consts::EXE_SUFFIX));
    // Built when missing; `cargo build -p ide-languages` refreshes an
    // older one (`cargo test` holds the build lock while tests run).
    if !path.exists() {
        let status = Command::new(env!("CARGO"))
            .args(["build", "-p", "ide-languages", "--bin", "ide-fake-lsp"])
            .status()
            .unwrap();
        assert!(status.success());
    }
    path
}

const TEXT: &str = "fn helper(a: i32) -> i32 {\n    a\n}\nfn main() {\n    let x = helper(1);\n    let y = x;\n}\n";

struct Rig {
    ide: Ide,
    id: DocumentId,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    rig_with(&[])
}

fn rig_with(extra: &[&str]) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let base = ide_core::workspace::canonicalize(dir.path()).unwrap();
    let root = base.join("ws");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/main.rs"), TEXT).unwrap();
    let mut options = IdeOptions::new(ConfigPaths::at(base.join("config")));
    options.global_excludes = ide_core::exclusions::GlobalExcludes::None;
    options.server_overrides = vec![(
        ide_core::languages::LanguageId::new("rust"),
        Some(ServerConfig {
            id: "fake-lsp".into(),
            command: fake_server(),
            args: std::iter::once("--semantic")
                .chain(extra.iter().copied())
                .map(String::from)
                .collect(),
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
    )];
    let mut ide = Ide::new(options);
    ide.open_workspace(&root).unwrap();
    ide.set_workspace_trust(true).unwrap();
    let id = ide.open_file(&root.join("src/main.rs")).unwrap();
    Rig { ide, id, _dir: dir }
}

/// Run the core and the model until `done`; the model's clock runs ahead
/// of the wall clock so its pauses are over at once.
fn settle(
    rig: &mut Rig,
    sem: &mut Semantic,
    frame: &Frame,
    what: &str,
    done: impl FnMut(&Semantic, &Ide) -> bool,
) {
    let clock = || Instant::now() + Duration::from_secs(60);
    settle_by(rig, sem, frame, what, clock, done);
}

/// As [`settle`], with the model's own clock.
fn settle_by(
    rig: &mut Rig,
    sem: &mut Semantic,
    frame: &Frame,
    what: &str,
    clock: impl Fn() -> Instant,
    mut done: impl FnMut(&Semantic, &Ide) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let now = clock();
        rig.ide.poll(Instant::now());
        rig.ide.wait_for_background(Duration::from_millis(5));
        for inv in rig.ide.take_invalidations() {
            if matches!(inv, ide_core::contracts::Invalidation::Semantics { .. }) {
                sem.invalidate();
            }
        }
        sem.update(&mut rig.ide, rig.id, now, Wants::ALL, frame);
        if done(sem, &rig.ide) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn line(
    sem: &Semantic,
    ide: &Ide,
    id: DocumentId,
    n: usize,
) -> ide_workbench::model::semantics::LineSemantics {
    (*sem.line(&ide.document(id).unwrap().text, n)).clone()
}

#[test]
fn results_arrive_for_the_revision_and_follow_typing_until_asked_again() {
    let mut rig = rig();
    let id = rig.id;
    let mut sem = Semantic::default();
    // The caret on `x` in `let y = x;` (line 5).
    let caret = TEXT.find("= x;").unwrap() + 2;
    let frame = Frame {
        visible: 0..8,
        caret: Some(caret),
    };
    settle(&mut rig, &mut sem, &frame, "every result", |sem, ide| {
        let l0 = line(sem, ide, id, 0);
        let l4 = line(sem, ide, id, 4);
        sem.outline(ide, id).is_some_and(|o| o.current)
            && !l0.tokens.is_empty()
            && l0.lenses.iter().any(|l| l.title.contains("references"))
            && !l4.hints.is_empty()
            && !line(sem, ide, id, 5).occurrences.is_empty()
    });
    let ide = &rig.ide;
    // Colours: `fn` a keyword, `helper` a function; `let` and `x` on
    // line 4.
    let l0 = line(&sem, ide, id, 0);
    let classes: Vec<_> = l0
        .tokens
        .iter()
        .map(|(r, s)| (r.clone(), s.class))
        .collect();
    assert_eq!(
        classes,
        vec![
            (0..2, Some(HighlightClass::Keyword)),
            (3..9, Some(HighlightClass::Function))
        ]
    );
    // The type hint after `x`, in bytes of its line.
    let l4 = line(&sem, ide, id, 4);
    assert_eq!(l4.hints.len(), 1);
    assert_eq!(l4.hints[0].0, "    let x".len());
    assert_eq!(l4.hints[0].1.label, ": i32");
    // The lens of `fn helper`: one call.
    assert!(
        l0.lenses.iter().any(|l| l.title == "1 references"),
        "{:?}",
        l0.lenses
    );
    // Occurrences of `x`: written on line 4, read on line 5.
    assert_eq!(line(&sem, ide, id, 4).occurrences, vec![(8..9, true)]);
    assert_eq!(line(&sem, ide, id, 5).occurrences, vec![(12..13, false)]);
    // The outline: helper and main; the caret is in main.
    let outline = sem.outline(ide, id).unwrap();
    let names: Vec<_> = outline.symbols.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["helper", "main"]);
    let path: Vec<_> = symbols_at(&outline, caret)
        .iter()
        .map(|s| s.name.clone())
        .collect();
    assert_eq!(path, ["main"]);

    // A line typed at the top: everything moves down at once, nothing is
    // asked during the pause, and the outline says it is carried.
    let sent = sem.sent();
    rig.ide.set_selection(id, Selection::caret(0));
    rig.ide.edit(id, EditCommand::Type("// x\n".into()));
    let now = Instant::now();
    let moved = Frame {
        visible: 0..9,
        caret: Some(caret + 5),
    };
    let wake = sem.update(&mut rig.ide, id, now, Wants::ALL, &moved);
    let ide = &rig.ide;
    let l1 = line(&sem, ide, id, 1);
    assert_eq!(l1.tokens.len(), 2, "the colours of `fn helper` moved down");
    assert_eq!(line(&sem, ide, id, 5).hints[0].1.label, ": i32");
    assert!(line(&sem, ide, id, 0).tokens.is_empty());
    let outline = sem.outline(ide, id).unwrap();
    assert!(!outline.current);
    assert_eq!(outline.symbols[0].name_range.start, 5 + 3);
    assert_eq!(sem.sent(), sent, "nothing is asked while typing");
    let wake = wake.expect("a wake-up at the end of the pause");
    assert!(wake > now && wake <= now + ASK_AFTER.max(HINTS_AFTER).max(OCCURRENCES_AFTER));

    // After the pause the new revision is asked for, once.
    settle(
        &mut rig,
        &mut sem,
        &moved,
        "the new revision",
        |sem, ide| sem.outline(ide, id).is_some_and(|o| o.current),
    );
    let after = sem.sent();
    assert_eq!(after.tokens, sent.tokens + 1);
    assert_eq!(after.outline, sent.outline + 1);
    assert_eq!(after.lenses, sent.lenses + 1);
    for _ in 0..3 {
        let now = Instant::now() + Duration::from_secs(60);
        sem.update(&mut rig.ide, id, now, Wants::ALL, &moved);
    }
    assert_eq!(sem.sent(), after, "an answered revision is not asked again");
}

#[test]
fn nothing_is_asked_for_what_is_not_shown() {
    let mut rig = rig();
    let mut sem = Semantic::default();
    let frame = Frame::default();
    for _ in 0..5 {
        let now = Instant::now() + Duration::from_secs(60);
        rig.ide.poll(Instant::now());
        sem.update(&mut rig.ide, rig.id, now, Wants::default(), &frame);
    }
    assert_eq!(sem.sent(), Default::default());
}

#[test]
fn a_slow_server_never_holds_the_editor_and_old_results_stay_marked() {
    // Every answer the editor asks for takes 1.5 s.
    let slow: Vec<String> = [
        "textDocument/semanticTokens/full",
        "textDocument/documentSymbol",
        "textDocument/inlayHint",
        "textDocument/codeLens",
    ]
    .iter()
    .map(|m| format!("{m}=1500"))
    .collect();
    let args: Vec<&str> = slow.iter().flat_map(|d| ["--delay", d.as_str()]).collect();
    let mut rig = rig_with(&args);
    let id = rig.id;
    let mut sem = Semantic::default();
    let frame = Frame {
        visible: 0..8,
        caret: Some(0),
    };
    // Pending: asked, nothing yet; every update returns at once.
    let started = Instant::now();
    let mut slowest = Duration::ZERO;
    while started.elapsed() < Duration::from_millis(600) {
        rig.ide.poll(Instant::now());
        let t = Instant::now();
        sem.update(
            &mut rig.ide,
            id,
            Instant::now() + Duration::from_secs(60),
            Wants::ALL,
            &frame,
        );
        slowest = slowest.max(t.elapsed());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(sem.outline(&rig.ide, id).is_none(), "nothing shown yet");
    assert!(
        line(&sem, &rig.ide, id, 0).tokens.is_empty(),
        "no colours yet"
    );
    assert!(
        slowest < Duration::from_millis(100),
        "an update waited {slowest:?}"
    );
    // The answers come; typing then keeps them, marked as not current,
    // until the next slow answer.
    settle(
        &mut rig,
        &mut sem,
        &frame,
        "the slow answers",
        |sem, ide| {
            sem.outline(ide, id).is_some_and(|o| o.current)
                && !line(sem, ide, id, 0).tokens.is_empty()
        },
    );
    rig.ide.set_selection(id, Selection::caret(0));
    rig.ide.edit(id, EditCommand::Type("\n".into()));
    sem.update(&mut rig.ide, id, Instant::now(), Wants::ALL, &frame);
    let outline = sem.outline(&rig.ide, id).unwrap();
    assert!(!outline.current, "stale while the server works");
    assert_eq!(line(&sem, &rig.ide, id, 1).tokens.len(), 2, "carried down");
    settle(&mut rig, &mut sem, &frame, "the next answer", |sem, ide| {
        sem.outline(ide, id).is_some_and(|o| o.current)
    });
}

#[test]
fn results_asked_while_the_server_indexed_are_asked_again_when_it_refreshes() {
    // The server answers colours, hints and lenses with nothing until it
    // has seen each request, then asks the client to refresh (NF-R14).
    // Each refresh comes while what the earlier ones made the model ask
    // again is still unanswered.
    let mut rig = rig_with(&["--indexing", "--refresh-gap", "150"]);
    let id = rig.id;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !matches!(
        rig.ide.language_status(id).semantic,
        SemanticStatus::Service {
            state: ServiceState::Running,
            ..
        }
    ) {
        assert!(Instant::now() < deadline, "the server never ran");
        rig.ide.poll(Instant::now());
        rig.ide.wait_for_background(Duration::from_millis(5));
    }
    let mut sem = Semantic::default();
    let frame = Frame {
        visible: 0..8,
        caret: None,
    };
    // The model's clock passes its pauses once and then stands still:
    // every request counted below is one a refresh caused, never the
    // model's own second try at an answer a slow machine delayed.
    let start = Instant::now();
    sem.update(&mut rig.ide, id, start, Wants::ALL, &frame);
    let paused = start + ASK_AFTER.max(HINTS_AFTER);
    settle_by(
        &mut rig,
        &mut sem,
        &frame,
        "results after the refresh",
        || paused,
        |sem, ide| {
            let seen = ide.semantic_refreshes(id);
            seen.hints + seen.lenses + seen.tokens == 3
                && !line(sem, ide, id, 0).tokens.is_empty()
                && !line(sem, ide, id, 4).hints.is_empty()
                && !line(sem, ide, id, 0).lenses.is_empty()
        },
    );
    // Asked once at first and once more for the refresh of its own kind;
    // the outline has no refresh.
    let sent = sem.sent();
    assert_eq!(
        (sent.tokens, sent.hints, sent.lenses, sent.outline),
        (2, 2, 2, 1),
        "{sent:?}"
    );
    let mut rounds = 0;
    settle_by(
        &mut rig,
        &mut sem,
        &frame,
        "quiet",
        || paused,
        |_, _| {
            rounds += 1;
            rounds > 30
        },
    );
    assert_eq!(sem.sent(), sent, "nothing more is asked");
}
